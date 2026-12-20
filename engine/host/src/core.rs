//! The parts of the plugin interface every plugin needs: who and where it is, its log, its saved
//! data and its settings.

use std::collections::BTreeMap;

use wasmtime::component::{Linker, Val};

use crate::{Result, State};

/// A plugin's settings: what it declared, and what was chosen.
#[derive(Default)]
pub struct Settings {
    /// Each setting's default, from `define`.
    pub defaults: BTreeMap<String, Val>,
    pub values: BTreeMap<String, Val>,
    pub lists: BTreeMap<String, Vec<String>>,
    /// How many settings it declared, for the settings page.
    pub declared: usize,
}

/// What `sunbird-version` reports. Plugins compare it with the oldest version they need, as text
/// that starts with a date.
pub const VERSION: &str = "2026.12.21.0000-rustcordia";

fn wrong(what: &str) -> wasmtime::Error {
    wasmtime::format_err!("a plugin passed {what} the wrong way")
}

fn text(value: &Val) -> wasmtime::Result<&str> {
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

    linker.instance("sunbird:plugin/log@0.1.0")?.func_new("write", |mut store, _, args, _| {
        let level = match &args[0] { Val::Enum(level) => level.clone(), _ => "info".into() };
        let line = format!("[{}] {level}: {}", store.data().name, text(&args[1])?);
        store.data_mut().log.push(line);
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
            Val::Result(Ok(None))
        } else {
            Val::Result(Err(Some(Box::new(Val::Enum("bad-json".into())))))
        };
        Ok(())
    })?;
    storage.func_new("delete", |mut store, _, args, _| {
        let key = text(&args[0])?.to_owned();
        store.data_mut().storage.remove(&key);
        Ok(())
    })?;
    storage.func_new("keys", |store, _, _, out| {
        out[0] = Val::List(store.data().storage.keys().map(|key| Val::String(key.clone())).collect());
        Ok(())
    })?;

    let mut settings = linker.instance("sunbird:plugin/settings@0.1.0")?;
    settings.func_new("define", |mut store, _, args, _| {
        let Val::List(specs) = &args[0] else { return Err(wrong("settings")) };
        let found: Vec<(String, Val)> = specs.iter().filter_map(spec_default).collect();
        let settings = &mut store.data_mut().settings;
        settings.declared = specs.len();
        settings.defaults = found.into_iter().collect();
        Ok(())
    })?;
    settings.func_new("define-page", |mut store, _, args, _| {
        let Val::List(fields) = &args[0] else { return Err(wrong("settings")) };
        let found: Vec<(String, Val)> = fields.iter().filter_map(field_default).collect();
        let settings = &mut store.data_mut().settings;
        settings.declared = fields.len();
        settings.defaults = found.into_iter().collect();
        Ok(())
    })?;
    settings.func_new("get", |store, _, args, out| {
        let key = text(&args[0])?;
        let settings = &store.data().settings;
        out[0] = settings.values.get(key).or(settings.defaults.get(key)).cloned().unwrap_or(Val::Variant("none".into(), None));
        Ok(())
    })?;
    settings.func_new("set", |mut store, _, args, out| {
        let key = text(&args[0])?.to_owned();
        let known = store.data().settings.defaults.contains_key(&key);
        if known {
            store.data_mut().settings.values.insert(key, args[1].clone());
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
        out[0] = Val::Bool(true);
        Ok(())
    })?;
    Ok(())
}

fn field<'a>(record: &'a Val, name: &str) -> Option<&'a Val> {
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
