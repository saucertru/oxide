//! JSON as plugins see it: a value that is part of a shared document until it is changed, so
//! looking into a large event copies nothing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::Value;

#[derive(Clone, Debug)]
pub enum Step {
    Key(String),
    Index(usize),
}

pub fn walk<'a>(mut value: &'a Value, path: &[Step]) -> Option<&'a Value> {
    for step in path {
        value = match step {
            Step::Key(key) => value.get(key)?,
            Step::Index(index) => value.get(index)?,
        };
    }
    Some(value)
}

fn walk_mut<'a>(mut value: &'a mut Value, path: &[Step]) -> Option<&'a mut Value> {
    for step in path {
        value = match step {
            Step::Key(key) => value.get_mut(key)?,
            Step::Index(index) => value.get_mut(index)?,
        };
    }
    Some(value)
}

/// A value a plugin holds. Changing it changes only this one.
#[derive(Clone, Debug)]
pub struct Json {
    root: Arc<Value>,
    path: Vec<Step>,
}

const NOTHING: &Value = &Value::Null;

impl Json {
    pub fn new(value: Value) -> Self {
        Self { root: Arc::new(value), path: Vec::new() }
    }

    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok().map(Self::new)
    }

    pub fn value(&self) -> &Value {
        walk(&self.root, &self.path).unwrap_or(NOTHING)
    }

    fn child(&self, step: Step) -> Self {
        let mut path = self.path.clone();
        path.push(step);
        Self { root: self.root.clone(), path }
    }

    pub fn get(&self, key: &str) -> Option<Self> {
        self.value().get(key)?;
        Some(self.child(Step::Key(key.to_owned())))
    }

    pub fn items(&self) -> Vec<Self> {
        (0..self.value().as_array().map_or(0, Vec::len)).map(|index| self.child(Step::Index(index))).collect()
    }

    pub fn entries(&self) -> Vec<(String, Self)> {
        let keys = self.value().as_object().map(|fields| fields.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
        keys.into_iter().map(|key| (key.clone(), self.child(Step::Key(key)))).collect()
    }

    /// This value on its own, to be changed.
    fn own(&mut self) -> &mut Value {
        if !self.path.is_empty() {
            self.root = Arc::new(self.value().clone());
            self.path.clear();
        }
        Arc::make_mut(&mut self.root)
    }

    /// Whether `json` is JSON and this is an object to put it in.
    pub fn set(&mut self, key: &str, json: &str) -> bool {
        let (true, Ok(value)) = (self.value().is_object(), serde_json::from_str(json)) else { return false };
        self.own()[key] = value;
        true
    }

    pub fn remove(&mut self, key: &str) -> bool {
        self.value().get(key).is_some() && self.own().as_object_mut().is_some_and(|fields| fields.shift_remove(key).is_some())
    }

    /// Takes `keys` out everywhere, except from what belongs to the user `keep`.
    pub fn remove_deep(&mut self, keys: &[String], keep: Option<u64>) -> bool {
        fn holds(value: &Value, keys: &[String]) -> bool {
            match value {
                Value::Object(fields) => fields.iter().any(|(key, value)| keys.contains(key) || holds(value, keys)),
                Value::Array(items) => items.iter().any(|item| holds(item, keys)),
                _ => false,
            }
        }
        fn remove(value: &mut Value, keys: &[String], keep: Option<u64>) -> bool {
            match value {
                Value::Object(fields) => {
                    let whose = fields.get("id").or(fields.get("user_id")).or(fields.get("user").and_then(|user| user.get("id"))).and_then(id);
                    if keep.is_some() && whose == keep {
                        return false;
                    }
                    let before = fields.len();
                    fields.retain(|key, _| !keys.contains(key));
                    let mut changed = fields.len() != before;
                    for value in fields.values_mut() {
                        changed |= remove(value, keys, keep);
                    }
                    changed
                }
                Value::Array(items) => items.iter_mut().fold(false, |changed, item| remove(item, keys, keep) | changed),
                _ => false,
            }
        }
        holds(self.value(), keys) && remove(self.own(), keys, keep)
    }
}

/// An ID, which Discord writes as text and some places as a number.
pub fn id(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

/// Why something in a document can't be changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// It was only ever for looking at.
    ReadOnly,
    /// Discord has moved on with it.
    TooLate,
}

struct Inside {
    value: Arc<Value>,
    state: Result<(), Closed>,
    changed: bool,
}

/// A document several objects look at together, such as an event with the messages and users in it.
/// While it is open, a change to one of them changes the document.
#[derive(Clone)]
pub struct Doc(Arc<Mutex<Inside>>);

impl Doc {
    pub fn new(value: Value, state: Result<(), Closed>) -> Self {
        Self(Arc::new(Mutex::new(Inside { value: Arc::new(value), state, changed: false })))
    }

    fn lock(&self) -> MutexGuard<'_, Inside> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// All of it, as it is now.
    pub fn json(&self) -> Json {
        Json { root: self.lock().value.clone(), path: Vec::new() }
    }

    pub fn at(&self, path: &[Step]) -> Json {
        Json { root: self.lock().value.clone(), path: path.to_vec() }
    }

    /// Changes what is at `path`, if the document is still open.
    pub fn change<T>(&self, path: &[Step], change: impl FnOnce(&mut Value) -> T) -> Result<T, Closed> {
        let mut inside = self.lock();
        inside.state?;
        let done = walk_mut(Arc::make_mut(&mut inside.value), path).map(change).ok_or(Closed::TooLate)?;
        inside.changed = true;
        Ok(done)
    }

    pub fn close(&self) {
        let mut inside = self.lock();
        if inside.state.is_ok() {
            inside.state = Err(Closed::TooLate);
        }
    }

    pub fn changed(&self) -> bool {
        self.lock().changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_changes_on_its_own() {
        let whole = Json::parse(r#"{"b":1,"author":{"id":"5","flags":3},"a":[1,2]}"#).unwrap();
        let mut author = whole.get("author").unwrap();
        assert!(author.set("flags", "0"));
        assert_eq!(author.value().to_string(), r#"{"id":"5","flags":0}"#);
        assert_eq!(whole.value().to_string(), r#"{"b":1,"author":{"id":"5","flags":3},"a":[1,2]}"#);
        assert_eq!(whole.items().len(), 0);
        assert_eq!(whole.get("a").unwrap().items()[1].value(), 2);
        assert!(!author.set("x", "{"));
    }

    #[test]
    fn removes_everywhere_but_from_one_person() {
        let mut users = Json::parse(r#"{"users":[{"id":"1","banner":"x"},{"id":"2","banner":"y"}]}"#).unwrap();
        assert!(users.remove_deep(&["banner".into()], Some(2)));
        assert_eq!(users.value().to_string(), r#"{"users":[{"id":"1"},{"id":"2","banner":"y"}]}"#);
        assert!(!users.remove_deep(&["nope".into()], None));
    }

    #[test]
    fn a_closed_document_stays_as_it_is() {
        let doc = Doc::new(serde_json::json!({"content": "a"}), Ok(()));
        doc.change(&[], |value| value["content"] = "b".into()).unwrap();
        doc.close();
        assert_eq!(doc.change(&[], |_| ()), Err(Closed::TooLate));
        assert_eq!((doc.changed(), doc.json().value()["content"].as_str()), (true, Some("b")));
    }
}
