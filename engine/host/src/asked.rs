//! What a plugin asked for and still holds: events, commands, menu rows, tweaks. Letting go of the
//! object that stands for one takes it back.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use wasmtime::component::Val;

/// One thing asked for: the interface's function, such as `gateway.subscribe`, and what the plugin
/// passed it.
#[derive(Clone, Debug)]
pub struct Ask {
    pub part: String,
    pub args: Vec<Val>,
    /// For something drawn: what is inside it, by number, in order.
    pub children: Vec<u64>,
    /// What was set on it since, by the name of the function, such as `set-input`.
    pub set: BTreeMap<String, Vec<Val>>,
}

impl Ask {
    /// Does what a function called on the object says. `args` are without the object itself.
    pub fn change(&mut self, func: &str, args: Vec<Val>) {
        let number = |value: Option<&Val>| match value {
            Some(Val::U64(number)) => Some(*number),
            Some(Val::Option(Some(value))) => if let Val::U64(number) = **value { Some(number) } else { None },
            _ => None,
        };
        match func {
            "insert" => {
                let Some(child) = number(args.first()) else { return };
                self.children.retain(|own| *own != child);
                let before = number(args.get(1)).and_then(|before| self.children.iter().position(|own| *own == before));
                self.children.insert(before.unwrap_or(self.children.len()), child);
            }
            "remove" => {
                let child = number(args.first());
                self.children.retain(|own| Some(*own) != child);
            }
            // The new one takes the place of what it was asked for with.
            "update" => {
                if let (Some(new), Some(last)) = (args.into_iter().last(), self.args.last_mut()) {
                    *last = new;
                }
            }
            "invalidate" => {}
            _ => drop(self.set.insert(func.to_owned(), args)),
        }
    }
}

#[derive(Default)]
pub struct All {
    next: u64,
    held: BTreeMap<u64, Ask>,
    /// Tweaks held by settings switches.
    switches: Vec<(&'static str, String)>,
}

/// Shared between a plugin's thread and the threads that look for who wants something.
#[derive(Clone, Default)]
pub struct Asked(Arc<Mutex<All>>);

impl Asked {
    pub fn lock(&self) -> MutexGuard<'_, All> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Everything asked for through `part`, oldest first.
    pub fn of(&self, part: &str) -> Vec<(u64, Vec<Val>)> {
        let all = self.lock();
        let switches = all.switches.iter().filter(|(way, _)| *way == part).map(|(_, name)| (0, vec![Val::String(name.clone())]));
        all.held.iter().filter(|(_, ask)| ask.part == part).map(|(number, ask)| (*number, ask.args.clone())).chain(switches).collect()
    }
}

impl All {
    pub fn add(&mut self, part: &str, args: Vec<Val>) -> u64 {
        self.next += 1;
        self.held.insert(self.next, Ask { part: part.to_owned(), args, children: Vec::new(), set: BTreeMap::new() });
        self.next
    }

    pub fn remove(&mut self, number: u64) -> Option<Ask> {
        self.held.remove(&number)
    }

    pub fn get_mut(&mut self, number: u64) -> Option<&mut Ask> {
        self.held.get_mut(&number)
    }

    pub fn set_switches(&mut self, switches: Vec<(&'static str, String)>) {
        self.switches = switches;
    }

    pub fn clear(&mut self) {
        self.held.clear();
        self.switches.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_what_is_inside_in_order() {
        let mut all = All::default();
        let row = all.add("ui.[static]node.create", vec![Val::U32(0), Val::String("row".into())]);
        let ask = all.get_mut(row).unwrap();
        ask.change("insert", vec![Val::U64(5), Val::Option(None)]);
        ask.change("insert", vec![Val::U64(6), Val::Option(None)]);
        ask.change("insert", vec![Val::U64(7), Val::Option(Some(Box::new(Val::U64(6))))]);
        assert_eq!(ask.children, [5, 7, 6]);
        // Putting one in again moves it.
        ask.change("insert", vec![Val::U64(5), Val::Option(None)]);
        ask.change("remove", vec![Val::U64(7)]);
        assert_eq!(ask.children, [6, 5]);
        ask.change("update", vec![Val::String("column".into())]);
        assert_eq!(ask.args[1], Val::String("column".into()));
    }
}
