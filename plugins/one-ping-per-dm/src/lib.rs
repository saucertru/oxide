//! After Vencord's OnePingPerDM by ProffDea: a DM pings you once until you read
//! it; the messages after that arrive without a sound or popup.

use std::{
   cell::RefCell,
   collections::HashSet,
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   rewrite::{
      intercept,
      set_raw_json,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "groups", title = "Group chats too", description = "Also in group chats, not only DMs", default = true)]
   groups: bool,
}

const SUPPRESS_NOTIFICATIONS: u64 = 1 << 12;

const ARRIVED: u32 = 0;
const READ: u32 = 1;
const CHANNELS: u32 = 2;

#[derive(Default)]
struct State {
   /// DMs that pinged since you last read them.
   pinged: HashSet<u64>,
   /// Group chats, to tell them apart from one to one DMs.
   groups: HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn id_of(value: Option<Value>) -> Option<u64> {
   let value = value?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The flags a DM message arrives with: unchanged for the first since you read it,
/// silenced after that.
fn arrived(message: &Value, me: Option<u64>, groups_too: bool) -> Option<String> {
   if message.get("guild_id").is_some_and(|guild| guild.text().is_some()) {
      return None;
   }
   let channel = id_of(message.get("channel_id"))?;
   let author = message.get("author").and_then(|author| id_of(author.get("id")));
   if author.is_some() && author == me {
      // Answering counts as reading it.
      STATE.with_borrow_mut(|state| state.pinged.remove(&channel));
      return None;
   }
   STATE.with_borrow_mut(|state| {
      if state.groups.contains(&channel) && !groups_too {
         return None;
      }
      if state.pinged.insert(channel) {
         return None;
      }
      let flags = message.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0);
      message.set("flags", &(flags | SUPPRESS_NOTIFICATIONS).to_string());
      Some(message.to_text())
   })
}

struct OnePingPerDm;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, rewrite],
   description: "A DM pings you once until you read it, then stays quiet",
   version: "1.0.0",
   author: "saucertru, after Vencord's OnePingPerDM by ProffDea",
)]
impl Plugin for OnePingPerDm {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      HOOKS.set(vec![
         intercept(ARRIVED, Event::MessageCreate.name(), all()).map_err(|err| format!("MESSAGE_CREATE: {err:?}"))?,
         subscribe(READ, "MESSAGE_ACK", all()).map_err(|err| format!("MESSAGE_ACK: {err:?}"))?,
         subscribe(CHANNELS, Event::Ready.name(), all()).map_err(|err| format!("READY: {err:?}"))?,
         subscribe(CHANNELS, "CHANNEL_CREATE", all()).map_err(|err| format!("CHANNEL_CREATE: {err:?}"))?,
      ]);
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(json) = arrived(&payload.json(), current_user(), Options::load().groups) {
         let _ = set_raw_json(payload, &json);
      }
      Verdict::Keep
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READ => {
            if let Some(channel) = id_of(json.get("channel_id")) {
               STATE.with_borrow_mut(|state| state.pinged.remove(&channel));
            }
         },
         _ => {
            let channels = match json.get("private_channels") {
               Some(list) => list.items(),
               None => vec![json],
            };
            STATE.with_borrow_mut(|state| {
               for channel in channels {
                  if channel.get("type").and_then(|kind| kind.unsigned()) == Some(3) {
                     if let Some(id) = id_of(channel.get("id")) {
                        state.groups.insert(id);
                     }
                  }
               }
            });
         },
      }
   }
}
