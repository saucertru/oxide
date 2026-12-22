//! The objects plugins hold. A plugin only has a number for each; what it stands for is here.

use std::collections::HashMap;

use wasmtime::{
    AsContextMut, StoreContextMut,
    component::{ResourceDynamic, Val},
};

use crate::{
    entities::Entity,
    json::{Doc, Json},
    State,
};

pub enum Thing {
    Json(Json),
    /// A gateway event.
    Payload { event: String, doc: Doc },
    /// Part of a document: a message, person, attachment, embed or picture.
    Entity(Entity),
    /// What a web request sends or answers.
    Body(Doc),
    Pattern(Box<regress::Regex>, bool),
    /// Something that lasts while the plugin holds it, by its number in the plugin's `Asked`.
    Held(u64),
}

/// The object types Oxide gives a meaning, each by the name plugins import it under.
pub const NAMES: [&str; 11] = ["value", "payload", "message", "user", "channel", "attachment", "embed", "media", "body", "pattern", "held"];

pub fn type_id(name: &str) -> u32 {
    NAMES.iter().position(|known| *known == name).unwrap_or(NAMES.len() - 1) as u32
}

#[derive(Default)]
pub struct Things {
    next: u32,
    all: HashMap<u32, Thing>,
}

impl Things {
    pub fn add(&mut self, thing: Thing) -> u32 {
        self.next = self.next.wrapping_add(1);
        self.all.insert(self.next, thing);
        self.next
    }

    pub fn remove(&mut self, number: u32) -> Option<Thing> {
        self.all.remove(&number)
    }
}

/// Hands a plugin an object of the type numbered `ty`.
pub fn give(mut store: impl AsContextMut<Data = State>, ty: u32, thing: Thing) -> wasmtime::Result<Val> {
    let mut store = store.as_context_mut();
    let number = store.data_mut().things.add(thing);
    ResourceDynamic::new_own(number, ty).try_into_resource_any(store).map(Val::Resource)
}

/// What an object a plugin passed stands for.
pub fn look<'a>(store: &'a mut StoreContextMut<'_, State>, object: &Val) -> wasmtime::Result<&'a mut Thing> {
    let Val::Resource(object) = object else { return Err(wasmtime::format_err!("a plugin passed something else than an object")) };
    let number = ResourceDynamic::try_from_resource_any(*object, store.as_context_mut())?.rep();
    store.data_mut().things.all.get_mut(&number).ok_or_else(|| wasmtime::format_err!("a plugin used an object that is gone"))
}

/// A function's arguments as they can be kept: each object by the number it is held under. Every
/// object a plugin lends has to be handed back before the function is done, which this does.
pub fn settle(store: &mut StoreContextMut<'_, State>, args: &[Val]) -> wasmtime::Result<Vec<Val>> {
    args.iter().map(|arg| Ok(match arg {
        Val::Resource(_) => match look(store, arg)? {
            Thing::Held(number) => Val::U64(*number),
            _ => Val::U64(0),
        },
        Val::Option(Some(inner)) if matches!(**inner, Val::Resource(_)) => Val::Option(settle(store, std::slice::from_ref(inner))?.pop().map(Box::new)),
        other => other.clone(),
    })).collect()
}
