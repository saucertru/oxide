//! Runs Oxide's plugins, and Sunbird's: a WebAssembly component, with a JSON manifest in a
//! `sunbird:manifest` section, that imports what it may use from Oxide.
//!
//! [`Host`] is what the rest of Oxide talks to. It starts plugins, each on a thread of its own, and
//! passes on what happens in Discord to those that asked for it. [`Discord`] is the other way
//! round: what plugins ask of Discord.

mod api;
mod asked;
mod core;
pub mod discord;
mod entities;
mod host;
mod json;
mod missing;
mod plugin;
mod things;
mod web;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, AtomicU64, Ordering::Relaxed},
    },
};

use futures::channel::mpsc::UnboundedSender;
use wasmtime::component::Val;

pub use crate::{
    core::Files,
    discord::Discord,
    host::{Change, Filled, Host, Outcome, Request, Row, RowKey, Sent, Target, Verdict},
    plugin::Status,
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// The plugin interface version this engine speaks.
pub const INTERFACE: &str = "sunbird:plugin@0.1.0";

/// What the plugin says about itself.
#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub description: String,
    pub version: String,
    pub author: String,
}

/// What all plugins share.
pub(crate) struct Shared {
    pub discord: Box<dyn Discord>,
    me: AtomicU64,
    commands: Mutex<HashSet<String>>,
}

impl Shared {
    /// The signed-in account, once Discord has said who it is.
    pub fn me(&self) -> Option<u64> {
        Some(self.me.load(Relaxed)).filter(|id| *id != 0)
    }

    /// Takes a command's name, unless another plugin has it.
    pub fn take_command(&self, name: &str) -> bool {
        lock(&self.commands).insert(name.to_owned())
    }

    fn free_command(&self, name: &str) {
        lock(&self.commands).remove(name);
    }
}

/// One plugin's side of the engine. Its functions get this when it calls them.
pub(crate) struct State {
    pub name: String,
    pub things: things::Things,
    pub storage: BTreeMap<String, String>,
    pub settings: core::Settings,
    pub files: Files,
    pub asked: asked::Asked,
    pub shared: Arc<Shared>,
    /// Missing functions the plugin called, for working out what to build next.
    pub missed: Arc<Mutex<BTreeSet<String>>>,
    jobs: UnboundedSender<plugin::Job>,
    limits: wasmtime::StoreLimits,
    /// How many ticks the plugin has run without a break.
    busy: Arc<AtomicU32>,
}

impl State {
    /// Has the plugin's own thread call it back once it is free.
    pub fn later(&self, interface: &'static str, func: &'static str, args: Vec<Val>) {
        let args = args.into_iter().map(plugin::Arg::Val).collect();
        let _ = self.jobs.unbounded_send(plugin::Job::Call { interface, func, args, reply: None });
    }

    /// Takes back what a held object stood for.
    fn let_go(&self, number: u64) {
        let Some(ask) = self.asked.lock().remove(number) else { return };
        if ask.part.starts_with("commands.") && let Some(Val::String(name)) = ask.args.get(1) {
            self.shared.free_command(&name.to_lowercase());
        }
        self.shared.discord.asked(&self.name, &ask.part);
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The JSON a plugin carries in its `sunbird:manifest` section.
pub fn manifest(bytes: &[u8]) -> Option<Manifest> {
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        if let Ok(wasmparser::Payload::CustomSection(section)) = payload
            && section.name() == "sunbird:manifest"
        {
            let json: serde_json::Value = serde_json::from_slice(section.data()).ok()?;
            let text = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
            return Some(Manifest { description: text("description"), version: text("version"), author: text("author") });
        }
    }
    None
}
