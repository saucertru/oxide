//! What the engine needs from Discord and the PC. Inside Discord, Oxide's hooks answer; on their
//! own, plugins get [`Nowhere`], which has nothing.

use std::{future::Future, pin::Pin};

use serde_json::Value;

pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Why a request to Discord came to nothing, as the interface names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NoSessionYet,
    BadPath,
    Network,
}

impl Failure {
    pub fn name(self) -> &'static str {
        match self {
            Self::NoSessionYet => "no-session-yet",
            Self::BadPath => "bad-path",
            Self::Network => "network",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub channel: Option<u64>,
    pub guild: Option<u64>,
}

/// One cell of an answer from Discord's saved data.
#[derive(Clone, Debug)]
pub enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

pub trait Discord: Send + Sync + 'static {
    /// Whether a part of the interface, by its name such as `ui.decorate`, works right now.
    /// Plugins that can't do without a missing one say so when they start.
    fn has(&self, _part: &str) -> bool {
        false
    }

    /// A request as the signed-in account. `method` is in lower case.
    fn request(&self, _method: &str, _path: &str, _body: Option<String>) -> Later<Result<(u16, String), Failure>> {
        Box::pin(async { Err(Failure::NoSessionYet) })
    }

    /// Looks something up in Discord's saved data.
    fn sql(&self, _query: &str, _args: Vec<String>) -> Later<Result<Table, String>> {
        Box::pin(async { Err("Discord's saved data isn't here".into()) })
    }

    /// Has Discord handle an event as if its server had sent it.
    fn deliver(&self, _event: &str, _json: &str) -> bool {
        false
    }

    /// A message that is on screen.
    fn message(&self, _id: u64) -> Option<Value> {
        None
    }

    fn place(&self) -> Place {
        Place::default()
    }

    /// Asks the person to pick one of `options`, given as the plugin described them.
    fn choose(&self, _title: Option<String>, _message: Option<String>, _options: Vec<String>) -> Later<Option<u32>> {
        Box::pin(async { None })
    }

    fn toast(&self, _text: &str) {}
    fn notify(&self, _title: &str, _body: Option<&str>) {}
    fn copy(&self, _text: &str) {}
    fn insert(&self, _text: &str) -> bool {
        false
    }
    /// Opens a page in the browser. Only `http` and `https` addresses get here.
    fn open(&self, _url: &str) -> bool {
        false
    }

    /// A plugin added, changed or took away something it asked for, such as a menu row.
    fn asked(&self, _plugin: &str, _part: &str) {}

    fn log(&self, plugin: &str, level: &str, text: &str) {
        eprintln!("[{plugin}] {level}: {text}");
    }
}

/// No Discord at all.
pub struct Nowhere;

impl Discord for Nowhere {}
