//! Relationship Notifier, Rustcordia's take on Vencord's plugin of the same name: a notification
//! when a friend removes you, or you're removed from a server or group chat. What you do yourself
//! isn't announced.

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   ui::notify,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "friends", title = "Friends", description = "When a friend removes you", default = true)]
   friends: bool,
   #[setting(
      key = "servers",
      title = "Servers",
      description = "When you're kicked or banned from a server, or it's deleted",
      default = true
   )]
   servers: bool,
   #[setting(key = "groups", title = "Group chats", description = "When you're removed from a group chat", default = true)]
   groups: bool,
   #[setting(
      key = "requests",
      title = "Friend requests",
      description = "When someone takes back a friend request they sent you",
      default = false
   )]
   requests: bool,
}

const READY: u32 = 0;
const FRIEND_ADDED: u32 = 1;
const FRIEND_REMOVED: u32 = 2;
const SERVER_ADDED: u32 = 3;
const SERVER_REMOVED: u32 = 4;
const GROUP_ADDED: u32 = 5;
const GROUP_LEFT: u32 = 6;
const MY_REQUEST: u32 = 7;

/// Discord's relationship types.
const FRIEND: u64 = 1;
const INCOMING: u64 = 3;

/// How long after you remove someone, or leave, the event that follows is still yours.
const MINE_FOR_MS: u64 = 60_000;

#[derive(Default)]
struct Known {
   /// User id to name, for friends and people who sent requests.
   people: HashMap<u64, (String, u64)>,
   servers: HashMap<u64, String>,
   groups: HashMap<u64, String>,
   /// Ids you removed or left yourself, and when.
   mine: HashMap<u64, u64>,
}

thread_local! {
   static KNOWN: RefCell<Known> = RefCell::new(Known::default());
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static REQUESTS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
}

fn id(value: Option<Value>) -> Option<u64> {
   id_of(&value?)
}

/// Discord sends ids as text, and the harness sometimes as numbers.
fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text().filter(|text| !text.is_empty())
}

/// What to call a user: their display name, else their username.
fn person(user: &Value) -> Option<String> {
   text(user, "global_name").or_else(|| text(user, "username"))
}

fn server_name(server: &Value) -> Option<String> {
   text(server, "name").or_else(|| text(&server.get("properties")?, "name"))
}

fn group_name(group: &Value, people: &HashMap<u64, (String, u64)>) -> Option<String> {
   if group.get("type")?.unsigned()? != 3 {
      return None;
   }
   if let Some(name) = text(group, "name") {
      return Some(name);
   }
   let names: Vec<String> = group
      .get("recipients")
      .map(|users| users.items().iter().filter_map(person).collect())
      .unwrap_or_default();
   let names = if names.is_empty() {
      group
         .get("recipient_ids")
         .map(|ids| ids.items().iter().filter_map(|user| people.get(&id_of(user)?).map(|(name, _)| name.clone())).collect())
         .unwrap_or_default()
   } else {
      names
   };
   Some(if names.is_empty() { "a group chat".to_owned() } else { names.join(", ") })
}

impl Known {
   fn learn_person(&mut self, relationship: &Value, users: &HashMap<u64, String>) {
      let Some(who) = id(relationship.get("id")).or_else(|| id(relationship.get("user_id"))) else { return };
      let kind = relationship.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0);
      let name = relationship.get("user").as_ref().and_then(person).or_else(|| users.get(&who).cloned());
      self.people.insert(who, (name.unwrap_or_else(|| format!("User {who}")), kind));
   }

   fn learn_ready(&mut self, ready: &Value) {
      let users: HashMap<u64, String> = ready
         .get("users")
         .map(|users| users.items().iter().filter_map(|user| Some((id(user.get("id"))?, person(user)?))).collect())
         .unwrap_or_default();
      for relationship in ready.get("relationships").map(|list| list.items()).unwrap_or_default() {
         self.learn_person(&relationship, &users);
      }
      for server in ready.get("guilds").map(|list| list.items()).unwrap_or_default() {
         if let (Some(key), Some(name)) = (id(server.get("id")), server_name(&server)) {
            self.servers.insert(key, name);
         }
      }
      for group in ready.get("private_channels").map(|list| list.items()).unwrap_or_default() {
         if let (Some(key), Some(name)) = (id(group.get("id")), group_name(&group, &self.people)) {
            self.groups.insert(key, name);
         }
      }
   }

   /// Whether `key` was removed by you a moment ago, forgetting it either way.
   fn was_mine(&mut self, key: u64) -> bool {
      self.mine.retain(|_, at| now().saturating_sub(*at) < MINE_FOR_MS);
      self.mine.remove(&key).is_some()
   }
}

/// The notification an event calls for, if any.
fn announce(tag: u32, json: &Value, options: &Options) -> Option<(String, String)> {
   KNOWN.with_borrow_mut(|known| match tag {
      FRIEND_REMOVED => {
         let who = id(json.get("id")).or_else(|| id(json.get("user_id")))?;
         let (name, kind) = known.people.remove(&who)?;
         let kind = json.get("type").and_then(|kind| kind.unsigned()).unwrap_or(kind);
         if known.was_mine(who) {
            return None;
         }
         match kind {
            FRIEND if options.friends => Some(("Friend removed".into(), format!("{name} is no longer your friend."))),
            INCOMING if options.requests => Some(("Friend request cancelled".into(), format!("{name} took back their friend request."))),
            _ => None,
         }
      }
      SERVER_REMOVED => {
         let key = id(json.get("id"))?;
         // A server that's down for a while comes back on its own.
         if json.get("unavailable").and_then(|value| value.boolean()) == Some(true) {
            return None;
         }
         let name = known.servers.remove(&key)?;
         (!known.was_mine(key) && options.servers)
            .then(|| ("Removed from a server".into(), format!("You're no longer in {name}. You were kicked or banned, or it was deleted.")))
      }
      GROUP_LEFT => {
         let user = id(json.get("user").and_then(|user| user.get("id")))?;
         let key = id(json.get("channel_id"))?;
         if Some(user) != current_user() {
            return None;
         }
         let name = known.groups.remove(&key)?;
         (!known.was_mine(key) && options.groups).then(|| ("Removed from a group chat".into(), format!("You're no longer in {name}.")))
      }
      _ => None,
   })
}

/// What changed, before any notification.
fn learn(tag: u32, json: &Value) {
   KNOWN.with_borrow_mut(|known| match tag {
      READY => known.learn_ready(json),
      FRIEND_ADDED => known.learn_person(json, &HashMap::new()),
      SERVER_ADDED => {
         if let (Some(key), Some(name)) = (id(json.get("id")), server_name(json)) {
            known.servers.insert(key, name);
         }
      }
      GROUP_ADDED => {
         let name = group_name(json, &known.people);
         if let (Some(key), Some(name)) = (id(json.get("id")), name) {
            known.groups.insert(key, name);
         }
      }
      _ => {}
   });
}

/// The id a request to remove a friend or leave something names: its path's last part.
fn removed_id(path: &str) -> Option<u64> {
   path.split('?').next()?.trim_end_matches('/').rsplit('/').next()?.parse().ok()
}

struct RelationshipNotifier;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   description: "Tells you when a friend removes you, or you're removed from a server or group \
                 chat. Things you do yourself aren't announced.",
   version: "1.0.0",
   author: "saucertru",
)]
impl Plugin for RelationshipNotifier {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (tag, event) in [
         (READY, Event::Ready.name()),
         (FRIEND_ADDED, "RELATIONSHIP_ADD"),
         (FRIEND_REMOVED, "RELATIONSHIP_REMOVE"),
         (SERVER_ADDED, "GUILD_CREATE"),
         (SERVER_REMOVED, "GUILD_DELETE"),
         (GROUP_ADDED, "CHANNEL_CREATE"),
         (GROUP_LEFT, "CHANNEL_RECIPIENT_REMOVE"),
      ] {
         hooks.push(subscribe(tag, event, all()).map_err(|err| format!("{event}: {err:?}"))?);
      }
      HOOKS.set(hooks);
      let leaving = |prefix: &str| Route {
         method:   Some(Method::Delete),
         endpoint: Endpoint::Path(Pattern { prefix: prefix.to_owned(), suffix: None }),
      };
      REQUESTS.set(vec![
         intercept_requests(MY_REQUEST, &leaving("/users/@me/relationships/")),
         intercept_requests(MY_REQUEST, &leaving("/users/@me/guilds/")),
         intercept_requests(MY_REQUEST, &leaving("/channels/")),
      ]);
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      if let Some((title, body)) = announce(tag, &json, &Options::load()) {
         notify(&title, Some(&body), false);
      }
      learn(tag, &json);
   }

   fn discord_request(_tag: u32, request: Request, _body: &Body) -> RequestVerdict {
      if let Some(key) = removed_id(&request.path) {
         KNOWN.with_borrow_mut(|known| known.mine.insert(key, now()));
      }
      RequestVerdict::Keep
   }
}
