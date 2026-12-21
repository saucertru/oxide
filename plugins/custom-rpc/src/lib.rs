//! After Vencord's CustomRPC by captain, AutumnVN and nin0dev: show any
//! activity you like on your profile, like "Playing Blood Bank" or "Watching
//! the stars", with your own details and state lines.

use std::cell::RefCell;

use exports::sunbird::plugin::gateway_send_handler::Verdict;
use sunbird::plugin::{
   gateway_send::{
      SendHook,
      intercept,
   },
   json::Value,
};

#[derive(Clone, Copy, Default, PartialEq, Eq, sunbird_sdk::Choice)]
enum Kind {
   #[default]
   #[choice(value = "playing", label = "Playing")]
   Playing,
   #[choice(value = "listening", label = "Listening to")]
   Listening,
   #[choice(value = "watching", label = "Watching")]
   Watching,
   #[choice(value = "competing", label = "Competing in")]
   Competing,
}

impl Kind {
   fn code(self) -> u32 {
      match self {
         Self::Playing => 0,
         Self::Listening => 2,
         Self::Watching => 3,
         Self::Competing => 5,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "kind", title = "Kind", default = Kind::Playing)]
   kind:    Kind,
   #[setting(key = "name", title = "Name", description = "What you're playing, watching or listening to", default = "")]
   name:    String,
   #[setting(key = "details", title = "Details", description = "The first line under it", default = "")]
   details: String,
   #[setting(key = "state", title = "State", description = "The second line under it", default = "")]
   state:   String,
}

/// Presence Update, the frame Discord sends when your status or games change.
const PRESENCE: u32 = 3;

fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The activity as JSON, or `None` with no name set.
fn activity(options: &Options) -> Option<String> {
   let name = options.name.trim();
   if name.is_empty() {
      return None;
   }
   let mut fields = vec![format!("\"type\":{}", options.kind.code()), format!("\"name\":{}", quote(name))];
   for (key, value) in [("details", &options.details), ("state", &options.state)] {
      if !value.trim().is_empty() {
         fields.push(format!("\"{key}\":{}", quote(value.trim())));
      }
   }
   Some(format!("{{{}}}", fields.join(",")))
}

/// `d` with our activity first among its activities.
pub fn with_activity(d: &str, ours: &str, name: &str) -> Option<String> {
   let presence = Value::parse(d)?;
   let mut listed = vec![ours.to_owned()];
   for kept in presence.get("activities").map(|list| list.items()).unwrap_or_default() {
      // Our own from an earlier frame; a custom status (type 4) and games stay.
      if kept.get("name").and_then(|kept| kept.text()).as_deref() != Some(name) {
         listed.push(kept.to_text());
      }
   }
   presence.set("activities", &format!("[{}]", listed.join(",")));
   Some(presence.to_text())
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct CustomRpc;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway_send],
   description: "Shows an activity of your choice on your profile. It appears the next time your \
                 status changes",
   version: "1.0.0",
   author: "saucertru, after Vencord's CustomRPC by captain, AutumnVN and nin0dev",
)]
impl Plugin for CustomRpc {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(intercept(0, PRESENCE).map_err(|err| format!("{err:?}"))?));
      Ok(())
   }

   fn gateway_send(_tag: u32, op: u32, d: String) -> Verdict {
      let options = Options::load();
      if op != PRESENCE {
         return Verdict::Keep;
      }
      activity(&options)
         .and_then(|ours| with_activity(&d, &ours, options.name.trim()))
         .map_or(Verdict::Keep, Verdict::Replace)
   }
}
