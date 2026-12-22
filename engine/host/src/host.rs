//! Passes on what happens in Discord to the plugins that asked for it.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering::Relaxed},
    time::Duration,
};

use serde::Deserialize;
use serde_json::Value;
use wasmtime::{Config, Engine, component::{Component, Val}};

use crate::{
    Discord, Error, Files, Manifest, Result, Shared,
    api::{about, number, option, place, record},
    discord::Place,
    entities::Entity,
    json::{Closed, Doc},
    lock,
    plugin::{Arg, Plugin, Status, TICK},
    things::Thing,
};

/// How long Discord waits for a plugin that may change something. One that takes longer is passed
/// over, and what it changes then comes too late.
const WAIT: Duration = Duration::from_millis(250);
/// How long a person waits for a command or a menu row they pressed.
const LONG_WAIT: Duration = Duration::from_secs(60);
/// How long a plugin may take to start before Oxide goes on without waiting.
const START: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Same,
    Drop,
    New(String),
}

/// What becomes of a message being sent.
pub type Sent = Change;
/// What becomes of a request or a frame on its way out.
pub type Verdict = Change;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// Shown to the person alone.
    Reply(String),
    Send(String),
}

/// What someone filled in for one of a command's options.
#[derive(Clone, Debug, PartialEq)]
pub enum Filled {
    Text(String),
    Integer(i64),
    Number(f64),
    Boolean(bool),
    User(u64),
    Channel(u64),
    Role(u64),
    Mentionable(u64),
}

impl Filled {
    fn val(&self) -> Val {
        let (case, value) = match self {
            Self::Text(text) => ("text", Val::String(text.clone())),
            Self::Integer(number) => ("integer", Val::S64(*number)),
            Self::Number(number) => ("number", Val::Float64(*number)),
            Self::Boolean(on) => ("boolean", Val::Bool(*on)),
            Self::User(id) => ("user", Val::U64(*id)),
            Self::Channel(id) => ("channel", Val::U64(*id)),
            Self::Role(id) => ("role", Val::U64(*id)),
            Self::Mentionable(id) => ("mentionable", Val::U64(*id)),
        };
        Val::Variant(case.into(), Some(Box::new(value)))
    }
}

fn filled(options: &[(String, Filled)]) -> Val {
    Val::List(options.iter().map(|(name, value)| Val::Record(vec![("name".into(), Val::String(name.clone())), ("value".into(), value.val())])).collect())
}

fn invocation(path: &[&str], options: &[(String, Filled)]) -> Val {
    let path = path.iter().map(|name| Val::String((*name).into())).collect();
    Val::Record(vec![("path".into(), Val::List(path)), ("arguments".into(), filled(options))])
}

fn named(ask: &[Val], name: &str) -> bool {
    matches!(ask.get(1), Some(Val::String(own)) if own.to_lowercase() == name)
}

fn outcome(answer: Option<Val>) -> Outcome {
    match answer {
        Some(Val::Variant(case, Some(text))) => match (case.as_str(), *text) {
            ("reply", Val::String(text)) => Outcome::Reply(text),
            ("send", Val::String(text)) => Outcome::Send(text),
            _ => Outcome::Nothing,
        },
        _ => Outcome::Nothing,
    }
}

/// A request to Discord's API.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// In lower case.
    pub method: String,
    /// Below the API's address, with any query.
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    User,
    Channel,
    Guild,
}

/// Which plugin's row it is, and which of its asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowKey {
    pub plugin: String,
    ask: u64,
}

/// A row for one of Discord's menus.
#[derive(Clone, Debug)]
pub struct Row {
    pub key: RowKey,
    pub label: String,
    pub danger: bool,
    pub priority: i32,
    /// The rows of its submenu, if it has one.
    pub children: Vec<String>,
}

pub struct Host {
    engine: Engine,
    shared: Arc<Shared>,
    dir: Option<PathBuf>,
    /// Where compiled plugins are kept, for this version of the engine alone.
    cache: Option<PathBuf>,
    plugins: Mutex<BTreeMap<String, Arc<Plugin>>>,
}

fn id(value: u64) -> Arg {
    Arg::Val(Val::U64(value))
}

fn tag(args: &[Val]) -> Arg {
    Arg::Val(args.first().cloned().unwrap_or(Val::U32(0)))
}

fn string(text: &str) -> Arg {
    Arg::Val(Val::String(text.to_owned()))
}

/// `keep`, `drop` or `replace(text)`, as plugins answer it.
fn change(answer: Option<Val>) -> Change {
    match answer {
        Some(Val::Variant(case, Some(text))) if case == "replace" => match *text {
            Val::String(text) => Change::New(text),
            _ => Change::Same,
        },
        Some(Val::Variant(case, None) | Val::Enum(case)) if case == "drop" => Change::Drop,
        _ => Change::Same,
    }
}

impl Host {
    /// `dir` is where plugins' settings and data are kept, a folder for each. Without one they last
    /// as long as the host.
    pub fn new(discord: impl Discord, dir: Option<PathBuf>) -> Result<Self> {
        let mut config = Config::new();
        config.wasm_component_model_async(true).concurrency_support(true).max_wasm_stack(256 << 10).epoch_interruption(true);
        let engine = Engine::new(&config)?;
        let clock = engine.weak();
        std::thread::Builder::new().name("oxide-clock".into()).spawn(move || {
            while let Some(engine) = clock.upgrade() {
                engine.increment_epoch();
                drop(engine);
                std::thread::sleep(TICK);
            }
        })?;
        let shared = Arc::new(Shared { discord: Box::new(discord), me: 0.into(), commands: Mutex::default() });
        Ok(Self { engine, shared, dir, cache: None, plugins: Mutex::default() })
    }

    /// Keeps compiled plugins in `dir`, so that each is compiled only once. Nothing else may write
    /// there: what is in it runs as it is.
    pub fn keep_compiled(&mut self, dir: &Path) {
        self.cache = Some(dir.join(format!("{:016x}", hash(&self.engine.precompile_compatibility_hash()))));
    }

    fn compile(&self, bytes: &[u8]) -> Result<Component> {
        let kept = self.cache.as_ref().map(|dir| dir.join(format!("{:016x}-{:x}", hash(&bytes), bytes.len())));
        if let Some(kept) = kept.as_ref().filter(|kept| kept.is_file()) {
            // SAFETY: only the lines below write in this folder, for this very engine.
            if let Ok(component) = unsafe { Component::deserialize_file(&self.engine, kept) } {
                return Ok(component);
            }
        }
        let component = Component::new(&self.engine, bytes)?;
        if let Some(kept) = kept && let Ok(code) = component.serialize() {
            let fresh = kept.with_extension(format!("new{}", std::process::id()));
            // Without it the plugin still runs, and is compiled again next time.
            let _ = kept.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| fs::write(&fresh, code)).and_then(|()| fs::rename(&fresh, &kept));
        }
        Ok(component)
    }

    /// Starts a plugin, or starts it again. Fails with what the plugin says if it can't run.
    pub fn start(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.start_as(name, bytes, true)
    }

    /// Starts a plugin that hears nothing from Discord until [`Host::wake`].
    pub fn start_asleep(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.start_as(name, bytes, false)
    }

    /// Has a plugin hear Discord from now on. Answers whether it runs.
    pub fn wake(&self, name: &str) -> bool {
        let Some(plugin) = self.plugin(name).filter(|plugin| plugin.status() == Status::Running) else { return false };
        plugin.awake.store(true, Relaxed);
        true
    }

    fn start_as(&self, name: &str, bytes: &[u8], awake: bool) -> Result<()> {
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte)) {
            return Err("a plugin's name can only have letters, digits, - and _".into());
        }
        self.stop(name);
        let files = Files(self.dir.as_ref().map(|dir| dir.join(name)));
        let (plugin, started) = Plugin::start(&self.engine, self.shared.clone(), name, bytes, files, self.compile(bytes)?)?;
        plugin.awake.store(awake, Relaxed);
        // Known before it is done starting, as events may already come.
        lock(&self.plugins).insert(name.to_owned(), Arc::new(plugin));
        match started.recv_timeout(START) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(why)) => Err(why.into()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Ok(()),
            Err(_) => Err(match self.status(name) {
                Some(Status::Stopped(Some(why))) => why.into(),
                _ => Error::from("it stopped while starting"),
            }),
        }
    }

    pub fn stop(&self, name: &str) {
        let Some(plugin) = lock(&self.plugins).remove(name) else { return };
        plugin.stop();
        for part in ["commands.register", "commands.declare", "commands.declare-command"] {
            for (_, args) in plugin.asked.of(part) {
                if let Some(Val::String(name)) = args.get(1) {
                    lock(&self.shared.commands).remove(&name.to_lowercase());
                }
            }
        }
        plugin.asked.lock().clear();
    }

    pub fn status(&self, name: &str) -> Option<Status> {
        self.plugin(name).map(|plugin| plugin.status())
    }

    pub fn manifests(&self) -> Vec<(String, Manifest)> {
        self.all().iter().map(|plugin| (plugin.name.clone(), plugin.manifest.clone())).collect()
    }

    /// The missing functions a plugin reached for.
    pub fn missed(&self, name: &str) -> Vec<String> {
        self.plugin(name).map(|plugin| lock(&plugin.missed).iter().cloned().collect()).unwrap_or_default()
    }

    fn plugin(&self, name: &str) -> Option<Arc<Plugin>> {
        lock(&self.plugins).get(name).cloned()
    }

    fn all(&self) -> Vec<Arc<Plugin>> {
        lock(&self.plugins).values().cloned().collect()
    }

    /// Everything plugins asked for through `part`.
    fn asks(&self, part: &str) -> Vec<(Arc<Plugin>, u64, Vec<Val>)> {
        self.all().into_iter().filter(|plugin| plugin.awake.load(Relaxed)).flat_map(|plugin| {
            let asks = plugin.asked.of(part);
            asks.into_iter().map(move |(number, args)| (plugin.clone(), number, args))
        }).collect()
    }

    /// The tweaks plugins want in Discord: `tweaks.take` or `tweaks.hide`, by name.
    pub fn tweaks(&self, part: &str) -> Vec<String> {
        let mut names: Vec<String> = self.asks(part).into_iter().filter_map(|(_, _, args)| match args.into_iter().next() {
            Some(Val::String(name)) => Some(name),
            _ => None,
        }).collect();
        names.sort();
        names.dedup();
        names
    }

    /// Whether any plugin wants `event`, to leave the rest unread.
    pub fn wants(&self, event: &str) -> bool {
        event == "READY" || ["rewrite.intercept", "gateway.subscribe"].iter().any(|part| {
            self.asks(part).iter().any(|(_, _, args)| matches!(args.get(1), Some(Val::String(name)) if name == event))
        })
    }

    /// An event from Discord's gateway, before Discord sees it. `data` is its `d` field.
    pub fn gateway(&self, event: &str, data: &str) -> Change {
        if !self.wants(event) {
            return Change::Same;
        }
        if event == "READY" {
            self.signed_in(data);
        }
        let Ok(value) = serde_json::from_str::<Value>(data) else { return Change::Same };
        let doc = Doc::new(value, Ok(()));
        let payload = |doc: &Doc| Arg::Thing("payload", Thing::Payload { event: event.to_owned(), doc: doc.clone() });
        for (plugin, _, args) in self.matching("rewrite.intercept", event, &doc) {
            let verdict = plugin.ask("rewrite-handler", "on-event", vec![tag(&args), payload(&doc)], WAIT);
            if change(verdict) == Change::Drop {
                doc.close();
                return Change::Drop;
            }
        }
        doc.close();
        for (plugin, _, args) in self.matching("gateway.subscribe", event, &doc) {
            plugin.tell("gateway-handler", "on-event", vec![tag(&args), payload(&doc)]);
        }
        if doc.changed() { Change::New(doc.json().value().to_string()) } else { Change::Same }
    }

    fn matching(&self, part: &str, event: &str, doc: &Doc) -> Vec<(Arc<Plugin>, u64, Vec<Val>)> {
        let json = doc.json();
        let about = about(event, json.value());
        let fits = |args: &[Val]| {
            let [_, Val::String(name), filter] = args else { return false };
            let filter = record(filter);
            let same = |key: &str, is: Option<u64>| number(filter(key)).is_none_or(|wanted| is == Some(wanted));
            name == event && same("channel", about.channel) && same("guild", about.guild) && same("author", about.author)
        };
        self.asks(part).into_iter().filter(|(_, _, args)| fits(args)).collect()
    }

    fn signed_in(&self, ready: &str) {
        #[derive(Deserialize)]
        struct User { id: String }
        #[derive(Deserialize)]
        struct Ready { user: User }
        let Some(me) = serde_json::from_str::<Ready>(ready).ok().and_then(|ready| ready.user.id.parse().ok()) else { return };
        if self.shared.me.swap(me, Relaxed) != me {
            for plugin in self.all().iter().filter(|plugin| plugin.has_export("account-handler")) {
                plugin.tell("account-handler", "switched", vec![id(me)]);
            }
        }
    }

    /// A frame Discord is about to send its gateway. `data` is its `d` field.
    pub fn gateway_out(&self, op: u32, data: &str) -> Verdict {
        if matches!(op, 2 | 6) {
            return Change::Same;
        }
        let mut now = Change::Same;
        for (plugin, _, args) in self.asks("gateway-send.intercept") {
            if args.get(1) == Some(&Val::U32(op)) {
                let data = if let Change::New(data) = &now { data } else { data };
                match change(plugin.ask("gateway-send-handler", "on-send", vec![tag(&args), Arg::Val(Val::U32(op)), string(data)], WAIT)) {
                    Change::Same => {}
                    Change::Drop => return Change::Drop,
                    new => now = new,
                }
            }
        }
        now
    }

    /// A message the person is sending.
    pub fn sending(&self, text: &str, at: Place) -> Sent {
        let mut now = Change::Same;
        for (plugin, _, args) in self.asks("messages.hook-send") {
            let text = if let Change::New(text) = &now { text } else { text };
            match change(plugin.ask("messages-handler", "on-send", vec![tag(&args), string(text), Arg::Val(place(at))], WAIT)) {
                Change::Same => {}
                Change::Drop => return Change::Drop,
                new => now = new,
            }
        }
        now
    }

    /// A request Discord is about to make.
    pub fn request(&self, request: &Request, body: &str) -> Verdict {
        let asks = self.routed("discord-write.intercept-requests", request);
        if asks.is_empty() {
            return Change::Same;
        }
        let doc = Doc::new(parse(body), Ok(()));
        let mut replaced = false;
        for (plugin, _, args) in asks {
            match change(plugin.ask("discord-write-handler", "on-request", vec![tag(&args), Arg::Val(describe(request)), Arg::Thing("body", Thing::Body(doc.clone()))], WAIT)) {
                Change::Same => {}
                Change::Drop => return Change::Drop,
                Change::New(body) => {
                    let body = parse(&body);
                    let _ = doc.change(&[], |now| *now = body);
                    replaced = true;
                }
            }
        }
        doc.close();
        if replaced || doc.changed() { Change::New(written(&doc)) } else { Change::Same }
    }

    /// The answer to one, before Discord sees it. Answers the new status and body if a plugin
    /// changed them.
    pub fn response(&self, request: &Request, status: u16, body: &str) -> Option<(u16, String)> {
        let asks = self.routed("discord-write.intercept-responses", request);
        if asks.is_empty() {
            return None;
        }
        let mut status = status;
        let doc = Doc::new(parse(body), Ok(()));
        for (plugin, _, args) in asks {
            let answer = plugin.ask("discord-write-handler", "on-response", vec![tag(&args), Arg::Val(describe(request)), Arg::Val(Val::U16(status)), Arg::Thing("body", Thing::Body(doc.clone()))], WAIT);
            if let Some(new) = option(answer) && let (Some(Val::U16(to)), Some(Val::String(body))) = (record(&new)("status"), record(&new)("body")) {
                status = to;
                let body = parse(&body);
                let _ = doc.change(&[], |now| *now = body);
            }
        }
        doc.close();
        doc.changed().then(|| (status, written(&doc)))
    }

    fn routed(&self, part: &str, request: &Request) -> Vec<(Arc<Plugin>, u64, Vec<Val>)> {
        let path = request.path.split('?').next().unwrap_or_default();
        self.asks(part).into_iter().filter(|(_, _, args)| {
            let Some(route) = args.get(1) else { return false };
            let route = record(route);
            let method = match option(route("method")) { Some(Val::Enum(method)) => method == request.method, _ => true };
            let endpoint = match route("endpoint") {
                Some(Val::Variant(case, Some(pattern))) if case == "path" => {
                    let field = record(&pattern);
                    let start = matches!(field("prefix"), Some(Val::String(prefix)) if path.starts_with(&prefix));
                    start && match option(field("suffix")) { Some(Val::String(suffix)) => path.ends_with(&suffix), _ => true }
                }
                // Discord's own names for its endpoints aren't known to Oxide yet.
                _ => false,
            };
            method && endpoint
        }).collect()
    }

    /// Runs `/name args`, if a plugin has that command.
    pub fn command(&self, name: &str, args: &str, at: Place) -> Option<Outcome> {
        let name = name.to_lowercase();
        let (plugin, _, ask) = self.asks("commands.register").into_iter().find(|(_, _, ask)| named(ask, &name))?;
        Some(outcome(plugin.ask("commands-handler", "run", vec![tag(&ask), string(args), Arg::Val(place(at))], LONG_WAIT)))
    }

    /// Runs a command that has options, with what was filled in. `path` names the subcommand, group
    /// first, and is empty without one.
    pub fn invoke(&self, name: &str, path: &[&str], options: &[(String, Filled)], at: Place) -> Option<Outcome> {
        let name = name.to_lowercase();
        if let Some((plugin, _, ask)) = self.asks("commands.declare").into_iter().find(|(_, _, ask)| named(ask, &name)) {
            return Some(outcome(plugin.ask("arguments-handler", "run", vec![tag(&ask), Arg::Val(filled(options)), Arg::Val(place(at))], LONG_WAIT)));
        }
        let (plugin, _, ask) = self.asks("commands.declare-command").into_iter().find(|(_, _, ask)| named(ask, &name))?;
        Some(outcome(plugin.ask("invocations-handler", "run", vec![tag(&ask), Arg::Val(invocation(path, options)), Arg::Val(place(at))], LONG_WAIT)))
    }

    /// What a plugin suggests for `option` while someone types in it: what is shown, and the value.
    pub fn suggest(&self, name: &str, path: &[&str], option: &str, typed: &str, options: &[(String, Filled)], at: Place) -> Vec<(String, String)> {
        let name = name.to_lowercase();
        let find = |part| self.asks(part).into_iter().find(|(_, _, ask)| named(ask, &name));
        let answer = if let Some((plugin, _, ask)) = find("commands.declare") {
            plugin.ask("suggestions-handler", "suggest", vec![tag(&ask), string(option), string(typed), Arg::Val(filled(options)), Arg::Val(place(at))], WAIT)
        } else if let Some((plugin, _, ask)) = find("commands.declare-command") {
            plugin.ask("option-suggestions-handler", "suggest", vec![tag(&ask), Arg::Val(invocation(path, options)), string(option), string(typed), Arg::Val(place(at))], WAIT)
        } else {
            None
        };
        let Some(Val::List(rows)) = answer else { return Vec::new() };
        rows.iter().filter_map(|row| match (record(row)("label"), record(row)("value")) {
            (Some(Val::String(label)), Some(Val::String(value))) => Some((label, value)),
            _ => None,
        }).collect()
    }

    /// Every command: its name and what it does.
    pub fn commands(&self) -> Vec<(String, String)> {
        let asks = ["commands.register", "commands.declare", "commands.declare-command"].iter().flat_map(|part| self.asks(part));
        let mut all: Vec<_> = asks.filter_map(|(_, _, args)| match (args.get(1), args.get(2)) {
            (Some(Val::String(name)), Some(Val::String(about))) => Some((name.clone(), about.clone())),
            _ => None,
        }).collect();
        all.sort();
        all
    }

    /// The rows plugins add to the menu on a message.
    pub fn message_rows(&self, message: &Value) -> Vec<Row> {
        let doc = Doc::new(message.clone(), Err(Closed::ReadOnly));
        self.rows("ui.add-message-action", |_| true, 1, |plugin, args| {
            plugin.ask("ui-handler", "action-visible", vec![tag(args), Arg::Thing("message", Thing::Entity(Entity::whole(doc.clone())))], WAIT)
        }, |_, _| None)
    }

    /// The rows for the menu on a person, channel or server.
    pub fn menu_rows(&self, target: Target, on: u64) -> Vec<Row> {
        let about = |args: &[Val]| vec![tag(args), Arg::Val(target.val()), id(on)];
        self.rows("ui.add-menu-action", |args| args.get(1) == Some(&target.val()), 2,
            |plugin, args| plugin.ask("menu-handler", "menu-action-visible", about(args), WAIT),
            |plugin, args| plugin.ask("menu-handler", "menu-children", about(args), WAIT))
    }

    fn rows(&self, part: &str, fits: impl Fn(&[Val]) -> bool, at: usize, visible: impl Fn(&Plugin, &[Val]) -> Option<Val>, children: impl Fn(&Plugin, &[Val]) -> Option<Val>) -> Vec<Row> {
        let label = |choice: &Val| match record(choice)("label") { Some(Val::String(label)) => label, _ => String::new() };
        let mut rows: Vec<Row> = self.asks(part).into_iter().filter(|(_, _, args)| fits(args)).filter_map(|(plugin, ask, args)| {
            let action = args.get(at)?;
            let field = record(action);
            if field("conditional") == Some(Val::Bool(true)) && visible(&plugin, &args) != Some(Val::Bool(true)) {
                return None;
            }
            let row = field("row")?;
            let own = match field("children") { Some(Val::List(own)) => own, _ => Vec::new() };
            // Rows that depend on what the menu is on replace the ones it was added with.
            let own = match children(&plugin, &args) { Some(Val::List(now)) if !now.is_empty() => now, _ => own };
            Some(Row {
                key: RowKey { plugin: plugin.name.clone(), ask },
                label: label(&row),
                danger: record(&row)("danger") == Some(Val::Bool(true)),
                priority: match field("priority") { Some(Val::S32(priority)) => priority, _ => 0 },
                children: own.iter().map(label).collect(),
            })
        }).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.priority));
        rows
    }

    fn ask_of(&self, part: &str, key: &RowKey) -> Option<(Arc<Plugin>, Vec<Val>)> {
        let plugin = self.plugin(&key.plugin)?;
        let (_, args) = plugin.asked.of(part).into_iter().find(|(number, _)| *number == key.ask)?;
        Some((plugin, args))
    }

    /// Someone pressed a row in a message's menu.
    pub fn press_message_row(&self, key: &RowKey, child: Option<u32>, message: &Value) {
        if let Some((plugin, args)) = self.ask_of("ui.add-message-action", key) {
            let doc = Doc::new(message.clone(), Err(Closed::ReadOnly));
            let child = Arg::Val(Val::Option(child.map(|child| Box::new(Val::U32(child)))));
            plugin.tell("ui-handler", "on-message-action", vec![tag(&args), child, Arg::Thing("message", Thing::Entity(Entity::whole(doc)))]);
        }
    }

    pub fn press_menu_row(&self, key: &RowKey, child: Option<u32>, target: Target, on: u64) {
        if let Some((plugin, args)) = self.ask_of("ui.add-menu-action", key) {
            let child = Arg::Val(Val::Option(child.map(|child| Box::new(Val::U32(child)))));
            plugin.tell("menu-handler", "on-menu-action", vec![tag(&args), child, Arg::Val(target.val()), id(on)]);
        }
    }

    /// What plugins draw at a place such as `author-name`, for the person or message `on`: each
    /// piece's text and colour.
    pub fn drawn(&self, at: &str, on: u64) -> Vec<(String, Option<u32>)> {
        let mut asks = self.asks("ui.decorate");
        asks.retain(|(_, _, args)| matches!(args.get(1), Some(Val::String(place)) if place == at));
        asks.sort_by_key(|(_, _, args)| match args.get(2) { Some(Val::S32(priority)) => -priority, _ => 0 });
        asks.into_iter().filter_map(|(plugin, _, args)| option(plugin.ask("ui-handler", "render", vec![tag(&args), id(on)], WAIT))).flat_map(|drawn| {
            let pieces = match record(&drawn)("pieces") { Some(Val::List(pieces)) => pieces, _ => Vec::new() };
            pieces.into_iter().map(|piece| {
                let text = match record(&piece)("text") { Some(Val::String(text)) => text, _ => String::new() };
                let color = match option(record(&piece)("color")) { Some(Val::U32(color)) => Some(color), _ => None };
                (text, color)
            }).collect::<Vec<_>>()
        }).collect()
    }

    /// Changes one of a plugin's settings, as its settings page does. `value` is a switch, a number
    /// or text.
    pub fn set(&self, plugin: &str, key: &str, value: &Value) {
        let value = match value {
            Value::Bool(on) => Val::Variant("switch".into(), Some(Box::new(Val::Bool(*on)))),
            Value::Number(number) => Val::Variant("number".into(), Some(Box::new(Val::Float64(number.as_f64().unwrap_or(0.0))))),
            Value::String(text) => Val::Variant("text".into(), Some(Box::new(Val::String(text.clone())))),
            _ => return,
        };
        let Some(plugin) = self.plugin(plugin) else { return };
        let (own, new) = (key.to_owned(), value.clone());
        plugin.with(move |state| {
            state.settings.values.insert(own, new);
            state.save_settings();
        });
        plugin.tell("settings-handler", "on-change", vec![string(key), Arg::Val(value)]);
    }
}

fn hash(value: &impl std::hash::Hash) -> u64 {
    // Not the one `HashMap` uses, which differs each run.
    let mut hasher = std::hash::DefaultHasher::new();
    value.hash(&mut hasher);
    std::hash::Hasher::finish(&hasher)
}

impl Target {
    fn val(self) -> Val {
        Val::Enum(match self { Self::User => "user", Self::Channel => "channel", Self::Guild => "guild" }.into())
    }
}

/// A body as JSON, or as its text when it isn't any.
fn parse(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|_| Value::String(body.to_owned()))
}

fn written(doc: &Doc) -> String {
    let json = doc.json();
    json.value().as_str().map_or_else(|| json.value().to_string(), str::to_owned)
}

/// A request as plugins see it, with the IDs its path names.
fn describe(request: &Request) -> Val {
    let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
    let parts: Vec<&str> = path.split('/').collect();
    let after = |name: &str| {
        let found = parts.windows(2).find(|pair| pair[0] == name).and_then(|pair| pair[1].parse::<u64>().ok());
        Val::Option(found.map(|id| Box::new(Val::U64(id))))
    };
    let query = query.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        Val::Tuple(vec![Val::String(key.into()), Val::String(value.into())])
    }).collect();
    Val::Record(vec![
        ("method".into(), Val::Enum(request.method.clone())),
        ("path".into(), Val::String(path.into())),
        ("endpoint".into(), Val::Option(None)),
        ("channel".into(), after("channels")),
        ("guild".into(), after("guilds")),
        ("message".into(), after("messages")),
        ("user".into(), after("users")),
        ("query".into(), Val::List(query)),
    ])
}
