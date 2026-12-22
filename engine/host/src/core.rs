//! The parts of the plugin interface every plugin needs: who and where it is, its log, its saved
//! data and its settings.

use std::{collections::BTreeMap, fs, path::PathBuf};

use serde_json::Value;
use wasmtime::component::{Linker, Val};

use crate::{Result, State};

/// A plugin's settings: what it declared, and what was chosen.
#[derive(Default)]
pub struct Settings {
    /// Each setting's default, from `define`.
    pub defaults: BTreeMap<String, Val>,
    pub values: BTreeMap<String, Val>,
    pub lists: BTreeMap<String, Vec<String>>,
    /// What the plugin declared, as it said it, for the settings page.
    pub declared: Vec<Val>,
    /// The tweaks each switch holds while it is on: `tweaks.take` or `tweaks.hide`, and its name.
    pub holds: BTreeMap<String, (&'static str, String)>,
}

impl Settings {
    pub fn get(&self, key: &str) -> Val {
        self.values.get(key).or(self.defaults.get(key)).cloned().unwrap_or(Val::Variant("none".into(), None))
    }

    /// The chosen values as JSON, to keep on disk.
    fn saved(&self) -> Value {
        let mut all = serde_json::Map::new();
        for (key, value) in &self.values {
            let Val::Variant(_, Some(inner)) = value else { continue };
            all.insert(key.clone(), match inner.as_ref() {
                Val::Bool(on) => (*on).into(),
                Val::Float64(number) => (*number).into(),
                Val::String(text) => text.clone().into(),
                _ => continue,
            });
        }
        for (key, list) in &self.lists {
            all.insert(key.clone(), list.clone().into());
        }
        Value::Object(all)
    }

    pub fn load(saved: &Value) -> Self {
        let mut settings = Self::default();
        let value = |case: &str, value: Val| Val::Variant(case.into(), Some(Box::new(value)));
        for (key, saved) in saved.as_object().into_iter().flatten() {
            let chosen = match saved {
                Value::Bool(on) => value("switch", Val::Bool(*on)),
                Value::Number(number) => value("number", Val::Float64(number.as_f64().unwrap_or(0.0))),
                Value::String(text) => value("text", Val::String(text.clone())),
                Value::Array(items) => {
                    settings.lists.insert(key.clone(), items.iter().filter_map(Value::as_str).map(str::to_owned).collect());
                    continue;
                }
                _ => continue,
            };
            settings.values.insert(key.clone(), chosen);
        }
        settings
    }
}

/// Where a plugin's saved data and settings are kept: a folder of its own, or nowhere.
#[derive(Clone, Default)]
pub struct Files(pub Option<PathBuf>);

impl Files {
    pub fn read(&self, name: &str) -> Value {
        let text = self.0.as_ref().and_then(|dir| fs::read_to_string(dir.join(name)).ok());
        text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// Writes beside the old file first, so a crash never leaves half of one.
    fn write(&self, name: &str, value: &Value) -> std::io::Result<()> {
        let Some(dir) = &self.0 else { return Ok(()) };
        fs::create_dir_all(dir)?;
        let fresh = dir.join(format!("{name}.new"));
        fs::write(&fresh, value.to_string())?;
        fs::rename(fresh, dir.join(name))
    }
}

impl State {
    pub fn save_settings(&self) {
        if let Err(err) = self.files.write("settings.json", &self.settings.saved()) {
            self.shared.discord.log(&self.name, "error", &format!("settings weren't saved: {err}"));
        }
        self.hold_tweaks();
    }

    fn save_storage(&self) -> bool {
        let all: serde_json::Map<String, Value> = self.storage.iter().filter_map(|(key, json)| Some((key.clone(), serde_json::from_str(json).ok()?))).collect();
        self.files.write("storage.json", &Value::Object(all)).is_ok()
    }

    /// Asks for the tweaks of the switches that are on, and lets go of the others'.
    pub fn hold_tweaks(&self) {
        let on = |key: &str| matches!(self.settings.get(key), Val::Variant(_, Some(on)) if matches!(*on, Val::Bool(true)));
        let wanted: Vec<_> = self.settings.holds.iter().filter(|(key, _)| on(key)).map(|(_, hold)| hold.clone()).collect();
        self.asked.lock().set_switches(wanted);
        self.shared.discord.asked(&self.name, "tweaks.take");
    }
}

/// What `sunbird-version` reports. Plugins compare it with the oldest version they need, as text
/// that starts with a date.
pub const VERSION: &str = "2026.12.21.0000-oxide";

pub fn wrong(what: &str) -> wasmtime::Error {
    wasmtime::format_err!("a plugin passed {what} the wrong way")
}

pub fn text(value: &Val) -> wasmtime::Result<&str> {
    match value {
        Val::String(text) => Ok(text),
        _ => Err(wrong("text")),
    }
}

pub fn link(linker: &mut Linker<State>) -> Result<()> {
    let mut host = linker.instance("sunbird:plugin/host@0.1.0")?;
    host.func_new("running-on", |_, _, _, out| {
        out[0] = Val::Enum(if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" }.into());
        Ok(())
    })?;
    host.func_new("sunbird-version", |_, _, _, out| {
        out[0] = Val::String(VERSION.into());
        Ok(())
    })?;
    host.func_new("now", |_, _, _, out| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        out[0] = Val::U64(now.as_millis() as u64);
        Ok(())
    })?;
    host.func_new_concurrent("sleep", |_, _, args, _| {
        let ms = match args { [Val::U32(ms)] => *ms, _ => 0 };
        Box::pin(async move {
            futures_timer::Delay::new(std::time::Duration::from_millis(ms.into())).await;
            Ok(())
        })
    })?;

    host.func_new("current-user", |store, _, _, out| {
        let me = store.data().shared.me();
        out[0] = Val::Option(me.map(|id| Box::new(Val::U64(id))));
        Ok(())
    })?;
    // Seconds east of UTC at a moment given in milliseconds.
    host.func_new("local-offset", |_, _, args, out| {
        let Val::U64(at) = args[0] else { return Err(wrong("a time")) };
        let at = i64::try_from(at).ok().and_then(chrono::DateTime::from_timestamp_millis);
        out[0] = Val::Option(at.map(|at| Box::new(Val::S32(at.with_timezone(&chrono::Local).offset().local_minus_utc()))));
        Ok(())
    })?;
    host.func_new("defer", |store, _, args, _| {
        store.data().later("lifecycle", "deferred", args.to_vec());
        Ok(())
    })?;

    linker.instance("sunbird:plugin/log@0.1.0")?.func_new("write", |store, _, args, _| {
        let level = match &args[0] { Val::Enum(level) => level.clone(), _ => "info".into() };
        store.data().shared.discord.log(&store.data().name, &level, text(&args[1])?);
        Ok(())
    })?;

    let mut storage = linker.instance("sunbird:plugin/storage@0.1.0")?;
    storage.func_new("get", |store, _, args, out| {
        out[0] = Val::Option(store.data().storage.get(text(&args[0])?).map(|json| Box::new(Val::String(json.clone()))));
        Ok(())
    })?;
    storage.func_new("set", |mut store, _, args, out| {
        let (key, json) = (text(&args[0])?.to_owned(), text(&args[1])?.to_owned());
        out[0] = if serde_json::from_str::<serde_json::Value>(&json).is_ok() {
            store.data_mut().storage.insert(key, json);
            if store.data().save_storage() { Val::Result(Ok(None)) } else { Val::Result(Err(Some(Box::new(Val::Enum("disk".into()))))) }
        } else {
            Val::Result(Err(Some(Box::new(Val::Enum("bad-json".into())))))
        };
        Ok(())
    })?;
    storage.func_new("delete", |mut store, _, args, _| {
        let key = text(&args[0])?.to_owned();
        store.data_mut().storage.remove(&key);
        store.data().save_storage();
        Ok(())
    })?;
    storage.func_new("keys", |store, _, _, out| {
        out[0] = Val::List(store.data().storage.keys().map(|key| Val::String(key.clone())).collect());
        Ok(())
    })?;

    let mut settings = linker.instance("sunbird:plugin/settings@0.1.0")?;
    settings.func_new("define", |mut store, _, args, _| {
        let Val::List(specs) = &args[0] else { return Err(wrong("settings")) };
        declare(&mut store.data_mut().settings, specs, spec_default);
        store.data().hold_tweaks();
        Ok(())
    })?;
    settings.func_new("define-page", |mut store, _, args, _| {
        let Val::List(fields) = &args[0] else { return Err(wrong("settings")) };
        declare(&mut store.data_mut().settings, fields, field_default);
        store.data().hold_tweaks();
        Ok(())
    })?;
    settings.func_new("get", |store, _, args, out| {
        out[0] = store.data().settings.get(text(&args[0])?);
        Ok(())
    })?;
    settings.func_new("set", |mut store, _, args, out| {
        let key = text(&args[0])?.to_owned();
        let known = store.data().settings.defaults.contains_key(&key);
        if known {
            store.data_mut().settings.values.insert(key, args[1].clone());
            store.data().save_settings();
        }
        out[0] = Val::Bool(known);
        Ok(())
    })?;
    settings.func_new("get-list", |store, _, args, out| {
        let list = store.data().settings.lists.get(text(&args[0])?);
        out[0] = Val::Option(list.map(|list| Box::new(Val::List(list.iter().map(|item| Val::String(item.clone())).collect()))));
        Ok(())
    })?;
    settings.func_new("set-list", |mut store, _, args, out| {
        let key = text(&args[0])?.to_owned();
        let Val::List(items) = &args[1] else { return Err(wrong("a list")) };
        let items = items.iter().map(|item| text(item).map(str::to_owned)).collect::<wasmtime::Result<_>>()?;
        store.data_mut().settings.lists.insert(key, items);
        store.data().save_settings();
        out[0] = Val::Bool(true);
        Ok(())
    })?;
    Ok(())
}

fn declare(settings: &mut Settings, specs: &[Val], default: fn(&Val) -> Option<(String, Val)>) {
    settings.declared = specs.to_vec();
    settings.defaults = specs.iter().filter_map(default).collect();
    settings.holds.clear();
    for spec in specs {
        let (Some(Val::String(key)), Some(mut kind)) = (field(spec, "key"), field(spec, "kind")) else { continue };
        if let Val::Variant(case, Some(inner)) = kind && case == "basic" {
            kind = inner;
        }
        let Val::Variant(case, Some(inner)) = kind else { continue };
        if case == "switch" && let Some(Val::Option(Some(hold))) = field(inner, "holds") && let Val::Variant(way, Some(name)) = hold.as_ref() && let Val::String(name) = name.as_ref() {
            let way = if way == "hide" { "tweaks.hide" } else { "tweaks.take" };
            settings.holds.insert(key.clone(), (way, name.clone()));
        }
        if case == "multiselect" && !settings.lists.contains_key(key) && let Some(Val::List(items)) = field(inner, "default") {
            let items = items.iter().filter_map(|item| if let Val::String(item) = item { Some(item.clone()) } else { None }).collect();
            settings.lists.insert(key.clone(), items);
        }
    }
}

pub fn field<'a>(record: &'a Val, name: &str) -> Option<&'a Val> {
    let Val::Record(fields) = record else { return None };
    fields.iter().find(|(key, _)| key == name).map(|(_, value)| value)
}

/// A `settings.spec`'s key and starting value.
fn spec_default(spec: &Val) -> Option<(String, Val)> {
    let Val::String(key) = field(spec, "key")? else { return None };
    Some((key.clone(), kind_default(field(spec, "kind")?)))
}

/// A `settings.field`'s key and starting value.
fn field_default(found: &Val) -> Option<(String, Val)> {
    let Val::String(key) = field(found, "key")? else { return None };
    let Val::Variant(case, Some(inner)) = field(found, "kind")? else { return Some((key.clone(), Val::Variant("none".into(), None))) };
    let value = match (case.as_str(), inner.as_ref()) {
        ("basic", kind) => kind_default(kind),
        ("slider", slider) => match field(slider, "default") {
            Some(Val::Float64(number)) => Val::Variant("number".into(), Some(Box::new(Val::Float64(*number)))),
            _ => Val::Variant("none".into(), None),
        },
        ("color", Val::String(color)) => Val::Variant("text".into(), Some(Box::new(Val::String(color.clone())))),
        _ => Val::Variant("none".into(), None),
    };
    Some((key.clone(), value))
}

fn kind_default(kind: &Val) -> Val {
    let value = |case: &str, value: Val| Val::Variant(case.into(), Some(Box::new(value)));
    match kind {
        Val::Variant(case, Some(inner)) => match (case.as_str(), inner.as_ref()) {
            ("switch", spec) => match field(spec, "default") {
                Some(Val::Bool(on)) => value("switch", Val::Bool(*on)),
                _ => value("switch", Val::Bool(false)),
            },
            ("text" | "multiline" | "secret", Val::String(text)) => value("text", Val::String(text.clone())),
            ("select", select) => match field(select, "default") {
                Some(Val::String(choice)) => value("text", Val::String(choice.clone())),
                _ => Val::Variant("none".into(), None),
            },
            ("number", Val::Float64(number)) => value("number", Val::Float64(*number)),
            _ => Val::Variant("none".into(), None),
        },
        _ => Val::Variant("none".into(), None),
    }
}
