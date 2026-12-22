//! The functions a plugin can call, apart from the basics in `core`.

use std::future::Future;

use serde_json::Value;
use wasmtime::{
    StoreContextMut,
    component::{Accessor, Linker, Val},
};

use crate::{
    Result, State,
    core::{text, wrong},
    discord::{Cell, Failure},
    entities::{self, ATTACHMENT_FLAGS, Entity, MESSAGE_FLAGS, flag_bits, flag_names},
    json::{Closed, Doc, Json, id},
    things::{Thing, give, look, type_id},
    web,
};

type Store<'a> = StoreContextMut<'a, State>;
type Done<T = ()> = wasmtime::Result<T>;

pub fn some(value: Option<Val>) -> Val {
    Val::Option(value.map(Box::new))
}

fn ok(value: Option<Val>) -> Val {
    Val::Result(Ok(value.map(Box::new)))
}

fn err(value: Val) -> Val {
    Val::Result(Err(Some(Box::new(value))))
}

fn fail(name: &str) -> Val {
    err(Val::Enum(name.into()))
}

fn texts(value: &Val) -> Done<Vec<String>> {
    let Val::List(items) = value else { return Err(wrong("a list")) };
    items.iter().map(|item| text(item).map(str::to_owned)).collect()
}

fn give_all(store: &mut Store<'_>, ty: &str, things: Vec<Thing>) -> Done<Val> {
    Ok(Val::List(things.into_iter().map(|thing| give(&mut *store, type_id(ty), thing)).collect::<Done<_>>()?))
}

fn give_some(store: &mut Store<'_>, ty: &str, thing: Option<Thing>) -> Done<Val> {
    Ok(some(thing.map(|thing| give(&mut *store, type_id(ty), thing)).transpose()?))
}

/// The record `value` as its fields by name.
pub fn record(value: &Val) -> impl Fn(&str) -> Option<Val> + '_ {
    |name| crate::core::field(value, name).cloned()
}

pub fn option(value: Option<Val>) -> Option<Val> {
    match value {
        Some(Val::Option(value)) => value.map(|value| *value),
        other => other,
    }
}

pub fn number(value: Option<Val>) -> Option<u64> {
    match option(value)? {
        Val::U64(number) => Some(number),
        _ => None,
    }
}

pub fn place(place: crate::discord::Place) -> Val {
    let id = |id: Option<u64>| some(id.map(Val::U64));
    Val::Record(vec![("channel".into(), id(place.channel)), ("guild".into(), id(place.guild))])
}

fn sync(linker: &mut Linker<State>, interface: &str, name: &str, run: impl Fn(&mut Store<'_>, &[Val]) -> Done<Option<Val>> + Send + Sync + 'static) -> Result<()> {
    linker.instance(&format!("sunbird:plugin/{interface}@0.1.0"))?.func_new(name, move |mut store, _, args, out| {
        if let (Some(answer), Some(slot)) = (run(&mut store, args)?, out.first_mut()) {
            *slot = answer;
        }
        Ok(())
    })?;
    Ok(())
}

/// A function that takes a while. `run` starts it, and what it answers is ready later.
fn slow<F>(linker: &mut Linker<State>, interface: &str, name: &str, run: impl Fn(&State, &[Val]) -> Done<F> + Send + Sync + 'static) -> Result<()>
where
    F: Future<Output = Val> + Send + 'static,
{
    let run = std::sync::Arc::new(run);
    linker.instance(&format!("sunbird:plugin/{interface}@0.1.0"))?.func_new_concurrent(name, move |store: &Accessor<State>, _, args, out| {
        let started = store.with(|mut store| run(store.data_mut(), args));
        Box::pin(async move {
            let answer = started?.await;
            if let Some(slot) = out.first_mut() {
                *slot = answer;
            }
            Ok(())
        })
    })?;
    Ok(())
}

pub fn link(linker: &mut Linker<State>) -> Result<()> {
    json(linker)?;
    gateway(linker)?;
    rewrite(linker)?;
    messages(linker)?;
    users_and_files(linker)?;
    web_and_discord(linker)?;
    patterns(linker)?;
    screen(linker)
}

fn json_of<'a>(store: &'a mut Store<'_>, object: &Val) -> Done<&'a mut Json> {
    match look(store, object)? {
        Thing::Json(json) => Ok(json),
        _ => Err(wrong("a value")),
    }
}

fn json(linker: &mut Linker<State>) -> Result<()> {
    let mut read = |name: &str, run: fn(&Value) -> Val| {
        sync(linker, "json", &format!("[method]value.{name}"), move |store, args| Ok(Some(run(json_of(store, &args[0])?.value()))))
    };
    read("kind", |value| {
        Val::Enum(match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "text",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }.into())
    })?;
    read("boolean", |value| some(value.as_bool().map(Val::Bool)))?;
    read("integer", |value| some(value.as_i64().map(Val::S64)))?;
    read("unsigned", |value| some(value.as_u64().map(Val::U64)))?;
    read("number", |value| some(value.as_f64().map(Val::Float64)))?;
    read("text", |value| some(value.as_str().map(|text| Val::String(text.into()))))?;
    read("to-text", |value| Val::String(value.to_string()))?;
    read("to-pretty-text", |value| Val::String(serde_json::to_string_pretty(value).unwrap_or_default()))?;

    sync(linker, "json", "[static]value.parse", |store, args| {
        let parsed = Json::parse(text(&args[0])?).map(Thing::Json);
        give_some(store, "value", parsed).map(Some)
    })?;
    sync(linker, "json", "[method]value.get", |store, args| {
        let found = json_of(store, &args[0])?.get(text(&args[1])?).map(Thing::Json);
        give_some(store, "value", found).map(Some)
    })?;
    sync(linker, "json", "[method]value.fields", |store, args| {
        let keys = texts(&args[1])?;
        let json = json_of(store, &args[0])?;
        let found: Vec<_> = keys.iter().map(|key| json.get(key).map(Thing::Json)).collect();
        Ok(Some(Val::List(found.into_iter().map(|found| give_some(store, "value", found)).collect::<Done<_>>()?)))
    })?;
    sync(linker, "json", "[method]value.items", |store, args| {
        let items = json_of(store, &args[0])?.items().into_iter().map(Thing::Json).collect();
        give_all(store, "value", items).map(Some)
    })?;
    sync(linker, "json", "[method]value.entries", |store, args| {
        let entries = json_of(store, &args[0])?.entries();
        let entries = entries.into_iter().map(|(key, json)| Ok(Val::Tuple(vec![Val::String(key), give(&mut *store, type_id("value"), Thing::Json(json))?])));
        Ok(Some(Val::List(entries.collect::<Done<_>>()?)))
    })?;
    sync(linker, "json", "[method]value.set", |store, args| Ok(Some(Val::Bool(json_of(store, &args[0])?.set(text(&args[1])?, text(&args[2])?)))))?;
    sync(linker, "json", "[method]value.remove", |store, args| Ok(Some(Val::Bool(json_of(store, &args[0])?.remove(text(&args[1])?)))))?;
    sync(linker, "json", "[method]value.remove-deep", |store, args| {
        let (keys, keep) = (texts(&args[1])?, number(Some(args[2].clone())));
        Ok(Some(Val::Bool(json_of(store, &args[0])?.remove_deep(&keys, keep))))
    })
}

fn payload(store: &mut Store<'_>, object: &Val) -> Done<(String, Doc)> {
    match look(store, object)? {
        Thing::Payload { event, doc } => Ok((event.clone(), doc.clone())),
        _ => Err(wrong("an event")),
    }
}

/// Where an event is about, for filters and for plugins that ask.
pub struct About {
    pub channel: Option<u64>,
    pub guild: Option<u64>,
    pub author: Option<u64>,
}

pub fn about(event: &str, data: &Value) -> About {
    let whole = |kind: &str| event.starts_with(kind) && ["_CREATE", "_UPDATE", "_DELETE"].iter().any(|end| event.strip_prefix(kind) == Some(end));
    let own = |kind: &str, key: &str| data.get(key).and_then(id).or_else(|| whole(kind).then(|| data.get("id").and_then(id)).flatten());
    let person = |key: &str| data.get(key).and_then(|user| user.get("id")).and_then(id);
    About {
        channel: own("CHANNEL", "channel_id"),
        guild: own("GUILD", "guild_id"),
        author: person("author").or_else(|| data.get("user_id").and_then(id)).or_else(|| person("user")),
    }
}

/// Holds something for the plugin and hands it the object that stands for it.
fn hold(store: &mut Store<'_>, part: &str, args: &[Val]) -> Done<Val> {
    let number = store.data().asked.lock().add(part, args.to_vec());
    store.data().shared.discord.asked(&store.data().name, part);
    give(store, type_id("held"), Thing::Held(number))
}

fn gateway(linker: &mut Linker<State>) -> Result<()> {
    let mut read = |name: &str, run: fn(&str, &Value) -> Val| {
        sync(linker, "gateway", &format!("[method]payload.{name}"), move |store, args| {
            let (event, doc) = payload(store, &args[0])?;
            Ok(Some(run(&event, doc.json().value())))
        })
    };
    fn id_val(id: Option<u64>) -> Val {
        some(id.map(Val::U64))
    }
    read("event", |event, _| Val::String(event.into()))?;
    read("id", |_, data| id_val(data.get("id").or(data.get("message_id")).and_then(id)))?;
    read("channel", |event, data| id_val(about(event, data).channel))?;
    read("guild", |event, data| id_val(about(event, data).guild))?;
    read("author", |event, data| id_val(about(event, data).author))?;
    read("content", |_, data| some(data.get("content").and_then(Value::as_str).map(|text| Val::String(text.into()))))?;
    sync(linker, "gateway", "[method]payload.json", |store, args| {
        let (_, doc) = payload(store, &args[0])?;
        give(store, type_id("value"), Thing::Json(doc.json())).map(Some)
    })?;
    sync(linker, "gateway", "[method]payload.message", |store, args| {
        let (event, doc) = payload(store, &args[0])?;
        let message = matches!(event.as_str(), "MESSAGE_CREATE" | "MESSAGE_UPDATE").then(|| Thing::Entity(Entity::whole(doc)));
        give_some(store, "message", message).map(Some)
    })?;
    sync(linker, "gateway", "[method]payload.channels", |store, args| {
        let (event, doc) = payload(store, &args[0])?;
        let whole = Entity::whole(doc);
        let mut found = Vec::new();
        if event.starts_with("CHANNEL_") || event.starts_with("THREAD_") {
            found.push(whole);
        } else {
            for key in ["channels", "private_channels", "threads"] {
                found.extend(whole.parts(key));
            }
            found.extend(whole.parts("guilds").iter().flat_map(|guild| [guild.parts("channels"), guild.parts("threads")].concat()));
        }
        give_all(store, "channel", found.into_iter().map(Thing::Entity).collect()).map(Some)
    })?;
    sync(linker, "gateway", "subscribe", |store, args| Ok(Some(ok(Some(hold(store, "gateway.subscribe", args)?)))))?;
    sync(linker, "gateway-send", "intercept", |store, args| {
        // Signing in and coming back carry the account's password for the session.
        if matches!(args[1], Val::U32(2 | 6)) {
            return Ok(Some(fail("refused")));
        }
        Ok(Some(ok(Some(hold(store, "gateway-send.intercept", args)?))))
    })
}

fn closed(result: std::result::Result<(), Closed>) -> Val {
    match result {
        Ok(()) => ok(None),
        Err(Closed::ReadOnly) => fail("read-only"),
        Err(Closed::TooLate) => fail("too-late"),
    }
}

fn rewrite(linker: &mut Linker<State>) -> Result<()> {
    sync(linker, "rewrite", "intercept", |store, args| Ok(Some(ok(Some(hold(store, "rewrite.intercept", args)?)))))?;
    sync(linker, "rewrite", "set-content", |store, args| {
        let (_, doc) = payload(store, &args[0])?;
        let content = text(&args[1])?.into();
        let done = doc.change(&[], |data| data["content"] = content);
        Ok(Some(if done.is_ok() { ok(None) } else { fail("too-late") }))
    })?;
    sync(linker, "rewrite", "set-raw-json", |store, args| {
        let (_, doc) = payload(store, &args[0])?;
        let Ok(json @ Value::Object(_)) = serde_json::from_str(text(&args[1])?) else { return Ok(Some(fail("bad-json"))) };
        let done = doc.change(&[], |data| *data = json);
        Ok(Some(if done.is_ok() { ok(None) } else { fail("too-late") }))
    })?;
    let deliver = |store: &mut Store<'_>, event: &str, json: &str| {
        if !serde_json::from_str::<Value>(json).is_ok_and(|json| json.is_object()) {
            return fail("bad-json");
        }
        if store.data().shared.discord.deliver(event, json) { ok(None) } else { fail("not-in-this-build") }
    };
    sync(linker, "rewrite", "enqueue", move |store, args| Ok(Some(deliver(store, text(&args[0])?, text(&args[1])?))))?;
    // There is one Discord window's worth of places to deliver to, so where doesn't matter.
    sync(linker, "rewrite", "enqueue-for", move |store, args| Ok(Some(deliver(store, text(&args[1])?, text(&args[2])?))))?;
    sync(linker, "rewrite", "destination-for", |_, _| {
        Ok(Some(some(Some(Val::Record(vec![("front".into(), Val::U64(0)), ("store".into(), some(None))])))))
    })?;
    sync(linker, "rewrite", "enqueue-update", move |store, args| {
        let json = entity(store, &args[0])?.json().value().to_string();
        Ok(Some(deliver(store, "MESSAGE_UPDATE", &json)))
    })?;
    slow(linker, "rewrite", "apply", |state, args| {
        let event = text(&args[0])?;
        let done = texts(&args[1])?.iter().map(|json| if state.shared.discord.deliver(event, json) { ok(None) } else { fail("not-in-this-build") }).collect();
        Ok(async move { Val::List(done) })
    })
}

fn entity(store: &mut Store<'_>, object: &Val) -> Done<Entity> {
    match look(store, object)? {
        Thing::Entity(entity) => Ok(entity.clone()),
        _ => Err(wrong("a message")),
    }
}

/// Adds functions that read or change one kind of object.
struct Kind<'a> {
    linker: &'a mut Linker<State>,
    name: &'static str,
}

impl Kind<'_> {
    fn on(&mut self, name: &str, run: impl Fn(&mut Store<'_>, Entity, &[Val]) -> Done<Val> + Send + Sync + 'static) -> Result<()> {
        sync(self.linker, "entities", &format!("[method]{}.{name}", self.name), move |store, args| {
            let entity = entity(store, &args[0])?;
            run(store, entity, args).map(Some)
        })
    }

    fn text(&mut self, name: &str, key: &'static str) -> Result<()> {
        self.on(name, move |_, entity, _| Ok(some(entity.text(key).map(Val::String))))
    }

    fn id(&mut self, name: &str, key: &'static str) -> Result<()> {
        self.on(name, move |_, entity, _| Ok(some(entity.id(key).map(Val::U64))))
    }

    fn flag(&mut self, name: &str, key: &'static str) -> Result<()> {
        self.on(name, move |_, entity, _| Ok(Val::Bool(entity.flag(key))))
    }

    fn part(&mut self, name: &str, ty: &'static str, key: &'static str) -> Result<()> {
        self.on(name, move |store, entity, _| give_some(store, ty, entity.part(key).map(Thing::Entity)))
    }

    fn set_text(&mut self, name: &str, key: &'static str) -> Result<()> {
        self.on(name, move |_, entity, args| Ok(closed(entity.set(key, text(&args[1])?.into()))))
    }

    fn flags(&mut self, names: &'static [(&'static str, u32)]) -> Result<()> {
        self.on("flags", |_, entity, _| Ok(Val::Flags(flag_names(names, entity.number("flags")))))?;
        self.on("set-flags", |_, entity, args| {
            let Val::Flags(wanted) = &args[1] else { return Err(wrong("flags")) };
            Ok(closed(entity.set("flags", flag_bits(names, entity.number("flags"), wanted).into())))
        })
    }
}

fn messages(linker: &mut Linker<State>) -> Result<()> {
    let mut message = Kind { linker, name: "message" };
    message.id("id", "id")?;
    message.id("channel", "channel_id")?;
    message.text("content", "content")?;
    message.part("author", "user", "author")?;
    message.part("referenced", "message", "referenced_message")?;
    message.set_text("set-content", "content")?;
    message.flags(MESSAGE_FLAGS)?;
    message.on("encode-flags", |_, entity, args| {
        let Val::Flags(wanted) = &args[1] else { return Err(wrong("flags")) };
        Ok(Val::U64(flag_bits(MESSAGE_FLAGS, entity.number("flags"), wanted)))
    })?;
    message.on("nonce", |_, entity, _| {
        let nonce = entity.json().value().get("nonce").and_then(|nonce| nonce.as_str().map(str::to_owned).or_else(|| nonce.as_u64().map(|nonce| nonce.to_string())));
        Ok(some(nonce.map(Val::String)))
    })?;
    message.on("json", |store, entity, _| give(store, type_id("value"), Thing::Json(entity.json())))?;
    message.on("detach", |store, entity, _| Ok(ok(Some(give(store, type_id("message"), Thing::Entity(entity.detach()))?))))?;
    message.on("attachments", |store, entity, _| give_all(store, "attachment", entity.parts("attachments").into_iter().map(Thing::Entity).collect()))?;
    message.on("embeds", |store, entity, _| give_all(store, "embed", entity.parts("embeds").into_iter().map(Thing::Entity).collect()))?;
    message.on("snapshots", |store, entity, _| give_all(store, "message", entity.snapshots().into_iter().map(Thing::Entity).collect()))?;
    message.on("reply-to", |_, entity, _| Ok(some(entity.reply_to().map(Val::U64))))?;
    message.on("reply-ping", |_, entity, _| Ok(Val::Bool(entity.reply_ping())))?;
    message.on("set-reply-ping", |_, entity, args| Ok(closed(entity.set_reply_ping(args[1] == Val::Bool(true)))))?;

    let doc = |store: &mut Store<'_>, object: &Val| match look(store, object)? {
        Thing::Body(doc) => Ok(doc.clone()),
        _ => Err(wrong("a body")),
    };
    // A body that wasn't JSON is kept as its text.
    sync(linker, "entities", "[method]body.text", move |store, args| {
        let json = doc(store, &args[0])?.json();
        Ok(Some(some(Some(Val::String(json.value().as_str().map_or_else(|| json.value().to_string(), str::to_owned))))))
    })?;
    sync(linker, "entities", "[method]body.json", move |store, args| {
        let json = doc(store, &args[0])?.json();
        give_some(store, "value", (!json.value().is_string()).then_some(Thing::Json(json))).map(Some)
    })?;
    sync(linker, "entities", "[method]body.messages", move |store, args| {
        let doc = doc(store, &args[0])?;
        let mut found = entities::messages(&doc);
        // What is being sent has no ID yet, and is a message all the same.
        if found.is_empty() && doc.json().value().get("content").is_some() {
            found.push(Entity::whole(doc));
        }
        give_all(store, "message", found.into_iter().map(Thing::Entity).collect()).map(Some)
    })?;
    sync(linker, "entities", "[method]body.uploads", move |store, args| {
        let doc = doc(store, &args[0])?;
        let mut found = Entity::whole(doc.clone()).parts("attachments");
        found.extend(Entity::whole(doc).parts("files"));
        give_all(store, "attachment", found.into_iter().map(Thing::Entity).collect()).map(Some)
    })
}

fn users_and_files(linker: &mut Linker<State>) -> Result<()> {
    let mut user = Kind { linker, name: "user" };
    user.id("id", "id")?;
    user.text("username", "username")?;
    user.flag("bot", "bot")?;
    let mut channel = Kind { linker, name: "channel" };
    channel.id("id", "id")?;
    channel.flag("nsfw", "nsfw")?;
    let mut media = Kind { linker, name: "media" };
    media.text("url", "url")?;
    media.text("proxy-url", "proxy_url")?;

    let mut file = Kind { linker, name: "attachment" };
    file.text("filename", "filename")?;
    file.text("title", "title")?;
    file.text("url", "url")?;
    file.text("proxy-url", "proxy_url")?;
    file.text("content-type", "content_type")?;
    file.text("uploaded-filename", "uploaded_filename")?;
    file.set_text("set-filename", "filename")?;
    file.on("clear-title", |_, entity, _| Ok(closed(entity.remove("title"))))?;
    file.flags(ATTACHMENT_FLAGS)?;

    let mut embed = Kind { linker, name: "embed" };
    embed.text("title", "title")?;
    embed.text("url", "url")?;
    embed.text("kind", "type")?;
    embed.set_text("set-title", "title")?;
    for part in ["image", "thumbnail", "video"] {
        embed.part(part, "media", part)?;
    }
    // Whether there was a picture to change.
    embed.on("set-thumbnail", |_, entity, args| {
        let url = text(&args[1])?.to_owned();
        let Some(picture) = entity.part("thumbnail") else { return Ok(ok(Some(Val::Bool(false)))) };
        let done = picture.doc.change(&picture.path, |picture| {
            picture["url"] = url.clone().into();
            picture["proxy_url"] = url.into();
        });
        Ok(match done {
            Ok(()) => ok(Some(Val::Bool(true))),
            Err(why) => closed(Err(why)),
        })
    })
}

fn answer(result: std::result::Result<(u16, String), Failure>) -> Val {
    match result {
        Ok((status, body)) => ok(Some(Val::Record(vec![("status".into(), Val::U16(status)), ("body".into(), Val::String(body))]))),
        Err(why) => fail(why.name()),
    }
}

/// A path on Discord's API, and nothing that could lead elsewhere.
fn good_path(path: &str) -> bool {
    path.starts_with('/') && !path.starts_with("//") && !path.split(['/', '?']).any(|part| part == "..") && !path.contains(['\\', '#', '\r', '\n', ' '])
}

fn web_and_discord(linker: &mut Linker<State>) -> Result<()> {
    slow(linker, "discord", "get", |state, args| {
        let path = text(&args[0])?;
        let request = good_path(path).then(|| state.shared.discord.request("get", path, None));
        Ok(async move { match request { Some(request) => answer(request.await), None => fail("bad-path") } })
    })?;
    slow(linker, "discord-write", "send", |state, args| {
        let field = record(&args[0]);
        let (Some(Val::Enum(method)), Some(Val::String(path))) = (field("method"), field("path")) else { return Err(wrong("a request")) };
        let body = match option(field("body")) { Some(Val::String(body)) => Some(body), _ => None };
        let request = good_path(&path).then(|| state.shared.discord.request(&method, &path, body));
        Ok(async move { match request { Some(request) => answer(request.await), None => fail("bad-path") } })
    })?;
    for part in ["intercept-requests", "intercept-responses"] {
        sync(linker, "discord-write", part, move |store, args| hold(store, &format!("discord-write.{part}"), args).map(Some))?;
    }
    slow(linker, "stores", "sql", |state, args| {
        let asked = state.shared.discord.sql(text(&args[0])?, texts(&args[1])?);
        Ok(async move {
            let table = match asked.await { Ok(table) => table, Err(why) => return err(Val::String(why)) };
            let case = |name: &str, value: Option<Val>| Val::Variant(name.into(), value.map(Box::new));
            let cell = |cell: Cell| match cell {
                Cell::Null => case("null", None),
                Cell::Integer(number) => case("integer", Some(Val::S64(number))),
                Cell::Real(number) => case("real", Some(Val::Float64(number))),
                Cell::Text(text) => case("text", Some(Val::String(text))),
                Cell::Blob(bytes) => case("blob", Some(Val::List(bytes.into_iter().map(Val::U8).collect()))),
            };
            let rows = table.rows.into_iter().map(|row| Val::List(row.into_iter().map(cell).collect())).collect();
            ok(Some(Val::Record(vec![("columns".into(), Val::List(table.columns.into_iter().map(Val::String).collect())), ("rows".into(), Val::List(rows))])))
        })
    })?;
    sync(linker, "stores", "drawn-message", |store, args| {
        let Val::U64(id) = args[0] else { return Err(wrong("a message's ID")) };
        // What is on screen is only for looking at; a detached copy can be changed.
        let message = store.data().shared.discord.message(id).map(|message| Thing::Entity(Entity::whole(Doc::new(message, Err(Closed::ReadOnly)))));
        give_some(store, "message", message).map(Some)
    })?;

    sync(linker, "http", "require-grant", |_, _| Ok(None))?;
    let fetch = |request: &Val, redirects: Option<Vec<String>>| -> Done<_> {
        let field = record(request);
        let (Some(Val::Enum(method)), Some(Val::String(url)), Some(Val::List(headers))) = (field("method"), field("url"), field("headers")) else { return Err(wrong("a request")) };
        let headers = headers.iter().filter_map(|pair| match pair {
            Val::Tuple(pair) => match &pair[..] {
                [Val::String(name), Val::String(value)] => Some((name.clone(), value.clone())),
                _ => None,
            },
            _ => None,
        }).collect();
        let body = match option(field("body")) {
            Some(Val::List(bytes)) => Some(bytes.iter().filter_map(|byte| if let Val::U8(byte) = byte { Some(*byte) } else { None }).collect()),
            _ => None,
        };
        let request = web::Request { method, url, headers, body, redirects };
        Ok(async move {
            let case = |name: &str, value: Option<Val>| err(Val::Variant(name.into(), value.map(Box::new)));
            match web::fetch(request).await {
                Ok(response) => {
                    let headers = response.headers.into_iter().map(|(name, value)| Val::Tuple(vec![Val::String(name), Val::String(value)])).collect();
                    let body = response.body.into_iter().map(Val::U8).collect();
                    ok(Some(Val::Record(vec![("status".into(), Val::U16(response.status)), ("headers".into(), Val::List(headers)), ("body".into(), Val::List(body))])))
                }
                Err(web::Error::BadUrl) => case("bad-url", None),
                Err(web::Error::Timeout) => case("timeout", None),
                Err(web::Error::TooLarge) => case("too-large", None),
                Err(web::Error::Network(why)) => case("network", Some(Val::String(why))),
            }
        })
    };
    slow(linker, "http", "fetch", move |_, args| fetch(&args[0], None))?;
    slow(linker, "http", "fetch-with-redirects", move |_, args| fetch(&args[0], Some(texts(&args[1])?)))
}

fn patterns(linker: &mut Linker<State>) -> Result<()> {
    sync(linker, "regex", "[static]pattern.parse", |store, args| {
        let Val::Flags(flags) = &args[1] else { return Err(wrong("flags")) };
        let on = |name: &str| flags.iter().any(|flag| flag == name);
        let options = regress::Flags { icase: on("ignore-case"), multiline: on("multiline"), dot_all: on("dot-all"), unicode: on("unicode"), ..Default::default() };
        Ok(Some(match regress::Regex::with_flags(text(&args[0])?, options) {
            Ok(regex) => ok(Some(give(store, type_id("pattern"), Thing::Pattern(Box::new(regex), on("global")))?)),
            Err(why) => err(Val::String(why.to_string())),
        }))
    })?;
    sync(linker, "regex", "[method]pattern.find", |store, args| {
        let Thing::Pattern(regex, global) = look(store, &args[0])? else { return Err(wrong("a pattern")) };
        let span = |range: std::ops::Range<usize>| Val::Record(vec![("start".into(), Val::U32(range.start as u32)), ("end".into(), Val::U32(range.end as u32))]);
        let found = regex.find_iter(text(&args[1])?).take(if *global { usize::MAX } else { 1 }).map(|found| {
            let groups = found.captures.iter().map(|group| some(group.clone().map(span))).collect();
            Val::Record(vec![("whole".into(), span(found.range())), ("groups".into(), Val::List(groups))])
        });
        Ok(Some(Val::List(found.collect())))
    })?;
    sync(linker, "regex", "[method]pattern.replace", |store, args| {
        let Thing::Pattern(regex, global) = look(store, &args[0])? else { return Err(wrong("a pattern")) };
        Ok(Some(Val::String(replace(regex, *global, text(&args[1])?, text(&args[2])?))))
    })
}

/// Replaces as JavaScript does: `$1` or `$<name>` for a group, `$&` for all of it, `$$` for `$`.
pub fn replace(regex: &regress::Regex, global: bool, text: &str, with: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for found in regex.find_iter(text).take(if global { usize::MAX } else { 1 }) {
        out.push_str(&text[last..found.start()]);
        last = found.end();
        let mut rest = with;
        while let Some(at) = rest.find('$') {
            out.push_str(&rest[..at]);
            rest = &rest[at + 1..];
            if let Some(after) = rest.strip_prefix('$') {
                out.push('$');
                rest = after;
            } else if let Some(after) = rest.strip_prefix('&') {
                out.push_str(&text[found.range()]);
                rest = after;
            } else if let Some((name, after)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>')) {
                out.push_str(found.named_group(name).map_or("", |group| &text[group]));
                rest = after;
            } else {
                // Two digits where there are that many groups, else one.
                let digits = rest.bytes().take(2).take_while(u8::is_ascii_digit).count();
                let group = (1..=digits).rev().find_map(|len| rest[..len].parse::<usize>().ok().filter(|number| (1..=found.captures.len()).contains(number)).map(|number| (number, len)));
                match group {
                    Some((number, len)) => {
                        out.push_str(found.group(number).map_or("", |group| &text[group]));
                        rest = &rest[len..];
                    }
                    None => out.push('$'),
                }
            }
        }
        out.push_str(rest);
    }
    out + &text[last..]
}

fn screen(linker: &mut Linker<State>) -> Result<()> {
    for part in ["register", "declare", "declare-command"] {
        sync(linker, "commands", part, move |store, args| {
            let name = text(&args[1])?.to_lowercase();
            if !store.data().shared.take_command(&name) {
                let taken = if part == "register" { Val::Enum("taken".into()) } else { Val::Variant("taken".into(), None) };
                return Ok(Some(err(taken)));
            }
            Ok(Some(ok(Some(hold(store, &format!("commands.{part}"), args)?))))
        })?;
    }
    sync(linker, "commands", "[method]command.suggest", |store, args| {
        let Thing::Held(number) = *look(store, &args[0])? else { return Err(wrong("a command")) };
        let parameter = args[1].clone();
        store.data().asked.lock().add("commands.suggest", vec![Val::U64(number), parameter]);
        Ok(Some(ok(None)))
    })?;
    sync(linker, "messages", "hook-send", |store, args| hold(store, "messages.hook-send", args).map(Some))?;

    sync(linker, "ui", "toast", |store, args| { store.data().shared.discord.toast(text(&args[0])?); Ok(None) })?;
    sync(linker, "ui", "copy", |store, args| { store.data().shared.discord.copy(text(&args[0])?); Ok(None) })?;
    sync(linker, "ui", "notify", |store, args| {
        let body = option(Some(args[1].clone()));
        store.data().shared.discord.notify(text(&args[0])?, body.as_ref().map(text).transpose()?);
        Ok(None)
    })?;
    sync(linker, "ui", "insert-composer", |store, args| {
        Ok(Some(if store.data().shared.discord.insert(text(&args[0])?) { ok(None) } else { fail("not-found-in-this-build") }))
    })?;
    sync(linker, "ui", "current-place", |store, _| Ok(Some(place(store.data().shared.discord.place()))))?;
    for interface in ["ui", "http"] {
        sync(linker, interface, "open-url", |store, args| {
            let url = text(&args[0])?;
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return Ok(Some(fail("refused")));
            }
            Ok(Some(if store.data().shared.discord.open(url) { ok(None) } else { fail("failed") }))
        })?;
    }
    slow(linker, "ui", "choose", |state, args| {
        let words = |value: &Val| match option(Some(value.clone())) { Some(Val::String(text)) => Some(text), _ => None };
        let Val::List(rows) = &args[2] else { return Err(wrong("choices")) };
        let rows = rows.iter().filter_map(|row| match record(row)("label") { Some(Val::String(label)) => Some(label), _ => None }).collect();
        let choice = state.shared.discord.choose(words(&args[0]), words(&args[1]), rows);
        Ok(async move { some(choice.await.map(Val::U32)) })
    })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_like_javascript() {
        let regex = regress::Regex::new(r"(\w+)@(?<site>\w+)").unwrap();
        assert_eq!(replace(&regex, true, "a@b c@d", "$2:$1$$"), "b:a$ d:c$");
        assert_eq!(replace(&regex, false, "a@b c@d", "[$&|$<site>|$3]"), "[a@b|b|$3] c@d");
    }

    #[test]
    fn knows_a_path_from_a_trick() {
        assert!(good_path("/channels/1/messages?limit=5"));
        for bad in ["users/@me", "//evil.example/", "/a/../b", "/a b", "/a\r\nHost: x"] {
            assert!(!good_path(bad), "{bad}");
        }
    }
}
