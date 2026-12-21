//! After Vencord's PlatformIndicators by kemo: small icons after people's names
//! saying whether they're on a computer, a phone or the web, coloured by status.

use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "messages", title = "In messages", description = "After names in chat", default = true)]
   messages: bool,
   #[setting(key = "members", title = "In the member list", description = "After names in the member and DM lists", default = true)]
   members:  bool,
}

const DESKTOP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 4h16a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-6v2h3v2H7v-2h3v-2H4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z"/></svg>"#;
const MOBILE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M8 2h8a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2zm4 16.5a1.2 1.2 0 1 0 0 2.4a1.2 1.2 0 1 0 0-2.4z"/></svg>"#;
const WEB: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20zm6.9 9h-3a15 15 0 0 0-1.3-5.6A8 8 0 0 1 18.9 11zM12 4.1c.9 1.3 1.8 3.6 2 6.9h-4c.2-3.3 1.1-5.6 2-6.9zM9.4 5.4A15 15 0 0 0 8.1 11h-3a8 8 0 0 1 4.3-5.6zM5.1 13h3a15 15 0 0 0 1.3 5.6A8 8 0 0 1 5.1 13zm6.9 6.9c-.9-1.3-1.8-3.6-2-6.9h4c-.2 3.3-1.1 5.6-2 6.9zm2.6-1.3a15 15 0 0 0 1.3-5.6h3a8 8 0 0 1-4.3 5.6z"/></svg>"#;

fn color(status: &str) -> Option<u32> {
   Some(match status {
      "online" => 0xFF23_A55A,
      "idle" => 0xFFF0_B232,
      "dnd" => 0xFFF2_3F43,
      _ => return None,
   })
}

/// Which platforms someone is on, as (svg, status) in a fixed order.
type Platforms = Vec<(&'static str, String)>;

fn platforms(client_status: &Value) -> Platforms {
   [("desktop", DESKTOP), ("mobile", MOBILE), ("web", WEB)]
      .into_iter()
      .filter_map(|(key, svg)| Some((svg, client_status.get(key)?.text()?)))
      .filter(|(_, status)| color(status).is_some())
      .collect()
}

fn id_of(value: Option<Value>) -> Option<u64> {
   let value = value?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

#[derive(Default)]
struct State {
   seen:       HashMap<u64, Platforms>,
   decorators: Vec<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

/// Learns one presence: `{user: {id}, client_status}` or `{user_id, client_status}`.
fn learn(presence: &Value, changed: &mut Vec<u64>) {
   let Some(user) = id_of(presence.get("user_id")).or_else(|| id_of(presence.get("user")?.get("id"))) else {
      return;
   };
   let now = presence.get("client_status").map(|status| platforms(&status)).unwrap_or_default();
   STATE.with_borrow_mut(|state| {
      if state.seen.get(&user) != Some(&now) {
         if now.is_empty() {
            state.seen.remove(&user);
         } else {
            state.seen.insert(user, now);
         }
         changed.push(user);
      }
   });
}

/// Every presence list in a gateway event.
fn presences(json: &Value) -> Vec<Value> {
   let mut all = Vec::new();
   for key in ["presences"] {
      all.extend(json.get(key).map(|list| list.items()).unwrap_or_default());
   }
   if let Some(merged) = json.get("merged_presences") {
      all.extend(merged.get("friends").map(|list| list.items()).unwrap_or_default());
      for guild in merged.get("guilds").map(|list| list.items()).unwrap_or_default() {
         all.extend(guild.items());
      }
   }
   // PRESENCES_REPLACE is a bare list.
   all.extend(json.items());
   all
}

fn redraw(options: &Options) {
   let mut decorators = Vec::new();
   for (on, place) in [(options.messages, Decoration::AuthorName), (options.members, Decoration::MemberName)] {
      if let (true, Ok(decorator)) = (on, decorate(0, place.name(), 0)) {
         decorators.push(decorator);
      }
   }
   STATE.with_borrow_mut(|state| state.decorators = decorators);
}

struct PlatformIndicators;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Shows whether people are on a computer, phone or the web, after their names",
   version: "1.0.0",
   author: "saucertru, after Vencord's PlatformIndicators by kemo",
)]
impl Plugin for PlatformIndicators {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for event in [
         Event::PresenceUpdate.name(),
         "READY_SUPPLEMENTAL",
         "PRESENCES_REPLACE",
         Event::GuildCreate.name(),
      ] {
         hooks.push(subscribe(0, event, all()).map_err(|err| format!("{event}: {err:?}"))?);
      }
      HOOKS.set(hooks);
      redraw(&Options::load());
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let mut changed = Vec::new();
      let json = payload.json();
      if json.get("client_status").is_some() {
         learn(&json, &mut changed);
      }
      for presence in presences(&json) {
         learn(&presence, &mut changed);
      }
      STATE.with_borrow(|state| {
         for user in changed {
            for decorator in &state.decorators {
               decorator.invalidate(Some(user));
            }
         }
      });
   }

   fn render(_tag: u32, user: u64) -> Option<Rendered> {
      let pieces = STATE.with_borrow(|state| {
         state.seen.get(&user).map(|platforms| {
            platforms
               .iter()
               .map(|(svg, status)| Piece {
                  text:  String::new(),
                  color: None,
                  icons: vec![Glyph {
                     art:   GlyphArt::Svg((*svg).to_owned()),
                     color: color(status),
                     uri:   None,
                  }],
               })
               .collect::<Vec<_>>()
         })
      })?;
      Some(Rendered { pieces, tint: None })
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      redraw(&options);
   }
}
