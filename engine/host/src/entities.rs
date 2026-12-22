//! Messages and what is in them. Each is a place in a document, so changing a message in an event
//! changes the event.

use serde_json::{Value, json};

use crate::json::{Closed, Doc, Json, Step, id};

#[derive(Clone)]
pub struct Entity {
    pub doc: Doc,
    pub path: Vec<Step>,
}

/// The names of a message's flags, by bit.
pub const MESSAGE_FLAGS: &[(&str, u32)] = &[
    ("crossposted", 0), ("is-crosspost", 1), ("suppress-embeds", 2), ("source-message-deleted", 3), ("urgent", 4),
    ("has-thread", 5), ("ephemeral", 6), ("loading", 7), ("failed-to-mention-some-roles-in-thread", 8), ("guild-feed-hidden", 9),
    ("should-show-link-not-discord-warning", 10), ("suppress-notifications", 12), ("is-voice-message", 13), ("has-snapshot", 14),
    ("is-components-v2", 15), ("sent-by-social-layer-integration", 16),
];
pub const ATTACHMENT_FLAGS: &[(&str, u32)] = &[
    ("is-clip", 0), ("is-thumbnail", 1), ("is-remix", 2), ("is-spoiler", 3), ("contains-explicit-media", 4), ("is-animated", 5),
    ("contains-gore-content", 6), ("contains-self-harm-content", 7),
];

pub fn flag_names(names: &[(&str, u32)], bits: u64) -> Vec<String> {
    names.iter().filter(|(_, bit)| bits & (1 << bit) != 0).map(|(name, _)| (*name).to_owned()).collect()
}

/// `now` with the flags Oxide knows set as in `wanted`, and any other kept.
pub fn flag_bits(names: &[(&str, u32)], now: u64, wanted: &[String]) -> u64 {
    names.iter().fold(now, |bits, (name, bit)| if wanted.iter().any(|flag| flag == name) { bits | 1 << bit } else { bits & !(1 << bit) })
}

impl Entity {
    pub fn whole(doc: Doc) -> Self {
        Self { doc, path: Vec::new() }
    }

    pub fn json(&self) -> Json {
        self.doc.at(&self.path)
    }

    fn step(&self, steps: &[Step]) -> Self {
        Self { doc: self.doc.clone(), path: [&self.path, steps].concat() }
    }

    /// The part under `key`, when it is there and is an object.
    pub fn part(&self, key: &str) -> Option<Self> {
        self.json().value().get(key)?.is_object().then(|| self.step(&[Step::Key(key.into())]))
    }

    /// Each of the list under `key`.
    pub fn parts(&self, key: &str) -> Vec<Self> {
        let count = self.json().value().get(key).and_then(Value::as_array).map_or(0, Vec::len);
        (0..count).map(|index| self.step(&[Step::Key(key.into()), Step::Index(index)])).collect()
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.json().value().get(key)?.as_str().map(str::to_owned)
    }

    pub fn id(&self, key: &str) -> Option<u64> {
        self.json().value().get(key).and_then(id)
    }

    pub fn flag(&self, key: &str) -> bool {
        self.json().value().get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn number(&self, key: &str) -> u64 {
        self.json().value().get(key).and_then(Value::as_u64).unwrap_or(0)
    }

    pub fn set(&self, key: &str, value: Value) -> Result<(), Closed> {
        self.doc.change(&self.path, |object| object[key] = value)
    }

    pub fn remove(&self, key: &str) -> Result<(), Closed> {
        self.doc.change(&self.path, |object| drop(object.as_object_mut().and_then(|fields| fields.shift_remove(key))))
    }

    /// The messages forwarded in this one.
    pub fn snapshots(&self) -> Vec<Self> {
        self.parts("message_snapshots").iter().filter_map(|shot| shot.part("message")).collect()
    }

    /// The message this one answers. Only a reply has one; a forward points at a message too.
    pub fn reply_to(&self) -> Option<u64> {
        let points = self.part("message_reference")?;
        (points.number("type") == 0).then(|| points.id("message_id")).flatten()
    }

    /// Whether sending this reply pings who it answers, which Discord does unless told not to.
    pub fn reply_ping(&self) -> bool {
        self.part("allowed_mentions").and_then(|allowed| allowed.json().value().get("replied_user")?.as_bool()).unwrap_or(true)
    }

    pub fn set_reply_ping(&self, ping: bool) -> Result<(), Closed> {
        self.doc.change(&self.path, |message| {
            if message["allowed_mentions"].is_object() {
                message["allowed_mentions"]["replied_user"] = ping.into();
            } else {
                message["allowed_mentions"] = json!({"parse": ["users", "roles", "everyone"], "replied_user": ping});
            }
        })
    }

    /// A copy that can be changed without changing anything else.
    pub fn detach(&self) -> Self {
        Self::whole(Doc::new(self.json().value().clone(), Ok(())))
    }
}

fn looks_like_message(value: &Value) -> bool {
    value.is_object() && value.get("id").is_some() && value.get("channel_id").is_some() && value.get("author").is_some_and(Value::is_object)
}

/// Every message in what Discord sent or was sent: one, a list, or search results.
pub fn messages(doc: &Doc) -> Vec<Entity> {
    fn find(value: &Value, path: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
        if looks_like_message(value) {
            return found.push(path.clone());
        }
        if let Value::Array(items) = value {
            for (index, item) in items.iter().enumerate() {
                path.push(Step::Index(index));
                find(item, path, found);
                path.pop();
            }
        }
    }
    let json = doc.json();
    let mut found = Vec::new();
    find(json.value(), &mut Vec::new(), &mut found);
    for key in ["messages", "message", "items"] {
        if let Some(value) = json.value().get(key) {
            find(value, &mut vec![Step::Key(key.into())], &mut found);
        }
    }
    found.into_iter().map(|path| Entity { doc: doc.clone(), path }).collect()
}
