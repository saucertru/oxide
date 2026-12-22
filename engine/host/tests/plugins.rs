//! Real plugins on the engine, with a pretend Discord. Needs the built plugins: set
//! `OXIDE_PLUGINS` to their folder. Without it these tests do nothing.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use oxide_host::{
    Change, Discord, Filled, Host, Outcome, Request, Status, Target,
    discord::{Failure, Later, Place},
};
use serde_json::{Value, json};

/// What plugins did, and what Discord answers them.
#[derive(Default)]
struct Seen {
    did: Vec<String>,
    messages: HashMap<u64, Value>,
    answers: HashMap<String, (u16, String)>,
    choice: Option<u32>,
}

#[derive(Clone, Default)]
struct Pretend(Arc<Mutex<Seen>>);

impl Pretend {
    fn did(&self, what: String) {
        self.0.lock().unwrap().did.push(what);
    }

    /// Waits for something a plugin does on its own thread.
    fn wait(&self, what: &str) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if self.0.lock().unwrap().did.iter().any(|did| did == what) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no {what:?} in {:#?}", self.0.lock().unwrap().did);
    }

    fn answer(&self, request: &str, body: Value) {
        self.0.lock().unwrap().answers.insert(request.into(), (200, body.to_string()));
    }
}

impl Discord for Pretend {
    fn has(&self, _part: &str) -> bool {
        true
    }
    fn request(&self, method: &str, path: &str, body: Option<String>) -> Later<Result<(u16, String), Failure>> {
        self.did(format!("{method} {path} {}", body.unwrap_or_default()).trim().to_owned());
        let answer = self.0.lock().unwrap().answers.get(&format!("{method} {path}")).cloned();
        if answer.as_ref().is_some_and(|(status, _)| *status == 0) {
            return Box::pin(std::future::pending());
        }
        Box::pin(async move { answer.ok_or(Failure::Network) })
    }
    fn deliver(&self, event: &str, json: &str) -> bool {
        self.did(format!("deliver {event} {json}"));
        true
    }
    fn message(&self, id: u64) -> Option<Value> {
        self.0.lock().unwrap().messages.get(&id).cloned()
    }
    fn choose(&self, title: Option<String>, message: Option<String>, _options: Vec<String>) -> Later<Option<u32>> {
        self.did(format!("choose {} | {}", title.unwrap_or_default(), message.unwrap_or_default()));
        let choice = self.0.lock().unwrap().choice;
        Box::pin(async move { choice })
    }
    fn toast(&self, text: &str) {
        self.did(format!("toast {text}"));
    }
    fn notify(&self, title: &str, body: Option<&str>) {
        self.did(format!("notify {title}: {}", body.unwrap_or_default()));
    }
    fn copy(&self, text: &str) {
        self.did(format!("copy {text}"));
    }
    fn log(&self, plugin: &str, level: &str, text: &str) {
        self.did(format!("log {plugin} {level} {text}"));
    }
}

/// Starts `plugins`, or answers `None` when there are none built to test with.
fn host(plugins: &[&str], dir: Option<PathBuf>) -> Option<(Host, Pretend)> {
    let Some(built) = std::env::var_os("OXIDE_PLUGINS") else {
        eprintln!("OXIDE_PLUGINS isn't set; skipped");
        return None;
    };
    let discord = Pretend::default();
    let host = Host::new(discord.clone(), dir).unwrap();
    for name in plugins {
        let bytes = std::fs::read(PathBuf::from(&built).join(format!("{name}.wasm"))).unwrap();
        host.start(name, &bytes).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(host.status(name), Some(Status::Running));
    }
    Some((host, discord))
}

fn ready(host: &Host) {
    let ready = json!({
        "user": {"id": "1", "username": "me"},
        "users": [{"id": "5", "username": "sam", "global_name": "Sam"}],
        "relationships": [{"id": "5", "type": 1}],
        "guilds": [], "private_channels": [], "sessions": []
    });
    assert_eq!(host.gateway("READY", &ready.to_string()), Change::Same);
}

fn changed(change: Change) -> Value {
    match change {
        Change::New(json) => serde_json::from_str(&json).unwrap(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn hears_events_and_sees_requests() {
    let Some((host, discord)) = host(&["relationship-notifier"], None) else { return };
    ready(&host);
    // Taking someone off yourself isn't news.
    let own = Request { method: "delete".into(), path: "/users/@me/relationships/9".into() };
    assert_eq!(host.request(&own, ""), Change::Same);
    host.gateway("RELATIONSHIP_REMOVE", r#"{"id":"9","type":1}"#);
    host.gateway("RELATIONSHIP_REMOVE", r#"{"id":"5","type":1}"#);
    discord.wait("notify Friend removed: Sam is no longer your friend.");
    let said = discord.0.lock().unwrap().did.iter().filter(|did| did.starts_with("notify")).count();
    assert_eq!(said, 1);
}

#[test]
fn changes_events_on_their_way_in() {
    let Some((host, _)) = host(&["i-love-spam", "one-ping-per-dm"], None) else { return };
    ready(&host);
    let message = |id: u64| json!({"id": id.to_string(), "channel_id": "50", "content": "hey", "flags": 0, "author": {"id": "7", "username": "x", "public_flags": (1 << 20) | 1}});
    let first = changed(host.gateway("MESSAGE_CREATE", &message(1).to_string()));
    assert_eq!((&first["author"]["public_flags"], &first["flags"]), (&json!(1), &json!(0)));
    // The rest of the message is as it was, in the same order.
    let mut same = message(1);
    same["author"]["public_flags"] = 1.into();
    assert_eq!(first.to_string(), same.to_string());
    // Both plugins had their turn at the second one.
    let second = changed(host.gateway("MESSAGE_CREATE", &message(2).to_string()));
    assert_eq!((&second["author"]["public_flags"], &second["flags"]), (&json!(1), &json!(1 << 12)));
    // Nothing wants this event, or could read it.
    assert_eq!(host.gateway("TYPING_START", "not json"), Change::Same);
    assert_eq!(host.gateway("MESSAGE_CREATE", "not json"), Change::Same);
}

#[test]
fn keeps_a_deleted_message() {
    let Some((host, discord)) = host(&["message-history"], None) else { return };
    ready(&host);
    let message = json!({"id": "10", "channel_id": "50", "content": "oops", "author": {"id": "7", "username": "x"}});
    discord.0.lock().unwrap().messages.insert(10, message);
    let gone = r#"{"id":"10","channel_id":"50"}"#;
    assert_eq!(host.gateway("MESSAGE_DELETE", gone), Change::Drop);
    let seen = discord.0.lock().unwrap().did.clone();
    let update = seen.iter().find_map(|did| did.strip_prefix("deliver MESSAGE_UPDATE ")).unwrap_or_else(|| panic!("{seen:#?}"));
    let update: Value = serde_json::from_str(update).unwrap();
    assert_eq!(update["id"], "10");
    let content = update["content"].as_str().unwrap();
    assert!(content.starts_with("oops") && content.contains("(deleted)"), "{content}");
    // One it never saw goes as usual.
    assert_eq!(host.gateway("MESSAGE_DELETE", r#"{"id":"11","channel_id":"50"}"#), Change::Same);
}

#[test]
fn changes_messages_being_sent() {
    let Some((host, _)) = host(&["unindent", "normalize-message-links", "clear-urls"], None) else { return };
    let sent = host.sending("https://ptb.discord.com/channels/1/2/3 https://example.com/?a=1&utm_source=x\n```\n  a\n    b\n```", Place::default());
    assert_eq!(sent, Change::New("https://discord.com/channels/1/2/3 https://example.com/?a=1\n```\na\n  b\n```".into()));
    assert_eq!(host.sending("hello", Place::default()), Change::Same);
}

#[test]
fn runs_commands() {
    let Some((host, _)) = host(&["more-kaomoji", "more-commands"], None) else { return };
    assert_eq!(host.command("flip", "", Place::default()), Some(Outcome::Send("(╯°□°)╯︵ ┻━┻".into())));
    assert_eq!(host.command("REVERSE", "abc", Place::default()), Some(Outcome::Send("cba".into())));
    assert_eq!(host.command("roll", "0d0", Place::default()), Some(Outcome::Reply("Try /roll 2d6: up to 100 dice of 2 to 1000 sides".into())));
    assert_eq!(host.command("nope", "", Place::default()), None);
    assert!(host.commands().iter().any(|(name, _)| name == "coinflip"));
    // Its names are free again once it is off.
    host.stop("more-commands");
    assert_eq!(host.command("reverse", "abc", Place::default()), None);
    let bytes = std::fs::read(PathBuf::from(std::env::var_os("OXIDE_PLUGINS").unwrap()).join("more-commands.wasm")).unwrap();
    host.start("more-commands", &bytes).unwrap();
    assert_eq!(host.command("upper", "a", Place::default()), Some(Outcome::Send("A".into())));
}

#[test]
fn runs_commands_with_options() {
    let Some((host, _)) = host(&["message-tags", "example"], None) else { return };
    let text = |name: &str, text: &str| (name.to_owned(), Filled::Text(text.into()));
    assert_eq!(host.invoke("echo", &[], &[text("text", "hi there")], Place::default()), Some(Outcome::Reply("hi there".into())));
    // Saving some text makes a command of it, right away.
    let saved = host.invoke("tags", &["create"], &[text("name", "brb"), text("message", "back soon")], Place::default());
    assert!(matches!(saved, Some(Outcome::Reply(_))), "{saved:?}");
    assert_eq!(host.command("brb", "", Place::default()), Some(Outcome::Send("back soon".into())));
}

#[test]
fn adds_menu_rows() {
    let Some((host, discord)) = host(&["copy-emoji-markdown", "friends-since", "server-info"], None) else { return };
    let plain = json!({"id": "1", "channel_id": "2", "content": "hi", "author": {"id": "3"}});
    assert!(host.message_rows(&plain).is_empty());
    let emoji = json!({"id": "1", "channel_id": "2", "content": "hi <:pog:123>", "author": {"id": "3"}});
    let rows = host.message_rows(&emoji);
    assert_eq!(rows.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["Copy emoji markdown"]);
    host.press_message_row(&rows[0].key, None, &emoji);
    discord.wait("copy <:pog:123>");

    let rows = host.menu_rows(Target::User, 5);
    assert_eq!(rows.iter().map(|row| row.label.as_str()).collect::<Vec<_>>(), ["Friends since"]);
    discord.answer("get /users/@me/relationships", json!([{"id": "5", "type": 1, "since": "2020-01-02T00:00:00+00:00", "user": {"id": "5", "username": "sam"}}]));
    host.press_menu_row(&rows[0].key, None, Target::User, 5);
    discord.wait("get /users/@me/relationships");
    let start = Instant::now();
    while !discord.0.lock().unwrap().did.iter().any(|did| did.starts_with("choose Friends since | You and sam have been friends since 2 January 2020")) {
        assert!(start.elapsed() < Duration::from_secs(10), "{:#?}", discord.0.lock().unwrap().did);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn answers_while_it_waits_for_something() {
    let Some((host, discord)) = host(&["friends-since"], None) else { return };
    // An answer that never comes.
    discord.0.lock().unwrap().answers.insert("get /users/@me/relationships".into(), (0, String::new()));
    let rows = host.menu_rows(Target::User, 5);
    host.press_menu_row(&rows[0].key, None, Target::User, 5);
    discord.wait("get /users/@me/relationships");
    let begun = Instant::now();
    assert_eq!(host.menu_rows(Target::User, 5).len(), 1);
    assert!(begun.elapsed() < Duration::from_millis(200), "{:?}", begun.elapsed());
}

#[test]
fn draws_beside_names_and_messages() {
    let Some((host, discord)) = host(&["platform-indicators", "reply-timestamp"], None) else { return };
    assert!(host.drawn("member-name", 5).is_empty());
    host.gateway("PRESENCE_UPDATE", r#"{"user":{"id":"5"},"status":"idle","client_status":{"mobile":"idle"}}"#);
    let start = Instant::now();
    while host.drawn("member-name", 5).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(10));
    }
    discord.0.lock().unwrap().messages.insert(20, json!({
        "id": "20", "channel_id": "2", "author": {"id": "3"},
        "message_reference": {"message_id": "10"},
        "referenced_message": {"id": "10", "channel_id": "2", "author": {"id": "4"}, "timestamp": "2024-06-15T12:00:00.000000+00:00"}
    }));
    assert_eq!(host.drawn("message-content-markup", 20)[0].0, "↪ replying to a message from <t:1718452800:f>");
}

#[test]
fn keeps_settings_between_starts() {
    let dir = std::env::temp_dir().join(format!("oxide-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let frame = r#"{"status":"online","activities":[]}"#;
    {
        let Some((host, _)) = host(&["custom-rpc"], Some(dir.clone())) else { return };
        assert_eq!(host.gateway_out(3, frame), Change::Same);
        host.set("custom-rpc", "name", &json!("Blood Bank"));
        let sent = changed(host.gateway_out(3, frame));
        assert_eq!(sent["activities"][0]["name"], "Blood Bank");
        // The frames that carry the session's password are never shown to a plugin.
        assert_eq!(host.gateway_out(2, frame), Change::Same);
    }
    let (host, _) = host(&["custom-rpc"], Some(dir.clone())).unwrap();
    assert_eq!(changed(host.gateway_out(3, frame))["activities"][0]["name"], "Blood Bank");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A plugin that does `body` when it starts.
fn made(body: &str) -> Vec<u8> {
    wat::parse_str(format!(r#"
        (component
            (@custom "sunbird:manifest" "{{\"description\":\"test\"}}")
            (core module $code
                (memory (export "memory") 1)
                (func (export "init") (result i32) {body})
                (func (export "realloc") (param i32 i32 i32 i32) (result i32) i32.const 1024))
            (core instance $code (instantiate $code))
            (func $init (result (result (error string)))
                (canon lift (core func $code "init") (memory (core memory $code "memory")) (realloc (core func $code "realloc"))))
            (instance $lifecycle (export "init" (func $init)))
            (export "sunbird:plugin/lifecycle@0.1.0" (instance $lifecycle)))
    "#)).unwrap()
}

#[test]
fn a_bad_plugin_only_stops_itself() {
    let discord = Pretend::default();
    let host = Host::new(discord.clone(), None).unwrap();
    host.start("good", &made("i32.const 0")).unwrap();
    // One that crashes, one that never ends, and one that takes all the memory there is.
    let crash = host.start("crash", &made("unreachable")).unwrap_err().to_string();
    assert!(!crash.is_empty());
    let begun = Instant::now();
    host.start("hang", &made("(loop $again (br $again)) i32.const 0")).unwrap_err();
    assert!(begun.elapsed() < Duration::from_secs(25), "{:?}", begun.elapsed());
    host.start("greedy", &made("(if (i32.eq (memory.grow (i32.const 20000)) (i32.const -1)) (then unreachable)) i32.const 0")).unwrap_err();
    assert_eq!(host.status("good"), Some(Status::Running));
    assert!(matches!(host.status("hang"), Some(Status::Stopped(Some(_)))));
    assert!(host.start("../evil", &made("i32.const 0")).is_err());
    assert!(host.start("junk", b"not a plugin").is_err());
}

#[test]
fn keeps_a_plugin_asleep_until_it_is_its_turn() {
    let Some(dir) = std::env::var_os("OXIDE_PLUGINS").map(PathBuf::from) else { return };
    let bytes = std::fs::read(dir.join("one-ping-per-dm.wasm")).unwrap();
    let uses = oxide_host::uses(&bytes).unwrap();
    let mut needs = oxide_host::needs(&uses);
    needs.sort_unstable();
    assert_eq!(needs, ["gateway.[method]payload.json", "gateway.subscribe", "rewrite.intercept", "rewrite.set-raw-json"]);

    let kept = std::env::temp_dir().join(format!("oxide-kept-{}", std::process::id()));
    for _ in 0..2 {
        // The second time from what the first one kept.
        let mut host = Host::new(Pretend::default(), None).unwrap();
        host.keep_compiled(&kept);
        host.start_asleep("one-ping-per-dm", &bytes).unwrap();
        assert!(!host.wants("MESSAGE_CREATE"));
        assert!(host.wake("one-ping-per-dm"));
        assert!(host.wants("MESSAGE_CREATE"));
        assert!(!host.wake("nobody"));
    }
    let folder = std::fs::read_dir(&kept).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
    std::fs::remove_dir_all(kept).unwrap();
}
