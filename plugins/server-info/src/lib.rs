//! After Vencord's ServerInfo by Nuckyz: right click a server for its details:
//! owner, when it was made, members, boosts, emoji and its verification level.

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      copy,
      toast,
   },
};

/// Discord's epoch, 2015-01-01, in Unix milliseconds.
const EPOCH: u64 = 1_420_070_400_000;

/// The UTC date `id` was made, as `2021-03-04`.
fn created(id: u64) -> String {
   let days = i64::try_from(((id >> 22) + EPOCH) / 86_400_000).unwrap_or(0);
   // Howard Hinnant's civil_from_days.
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!("{year}-{month:02}-{day:02}")
}

fn number(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn count(json: &Value, key: &str) -> usize {
   json.get(key).map_or(0, |list| list.items().len())
}

const LEVELS: [&str; 5] = ["None", "Low", "Medium", "High", "Highest"];

/// The details of `guild` as Discord answers `/guilds/{id}?with_counts=true`.
fn describe(id: u64, guild: &Value) -> (String, String) {
   let name = guild.get("name").and_then(|name| name.text()).unwrap_or_else(|| "Server".into());
   let mut lines = vec![format!("Created: {}", created(id))];
   if let Some(owner) = guild.get("owner_id").and_then(|owner| owner.text()) {
      lines.push(format!("Owner: <@{owner}>"));
   }
   if let Some(members) = number(guild, "approximate_member_count") {
      let online = number(guild, "approximate_presence_count").unwrap_or(0);
      lines.push(format!("Members: {members} ({online} online)"));
   }
   let boosts = number(guild, "premium_subscription_count").unwrap_or(0);
   let tier = number(guild, "premium_tier").unwrap_or(0);
   lines.push(format!("Boosts: {boosts} (level {tier})"));
   lines.push(format!(
      "Roles: {}  ·  Emoji: {}  ·  Stickers: {}",
      count(guild, "roles"),
      count(guild, "emojis"),
      count(guild, "stickers")
   ));
   if let Some(level) = number(guild, "verification_level") {
      let level = usize::try_from(level).ok().and_then(|level| LEVELS.get(level)).unwrap_or(&"?");
      lines.push(format!("Verification: {level}"));
   }
   if let Some(code) = guild.get("vanity_url_code").and_then(|code| code.text()) {
      lines.push(format!("Invite: discord.gg/{code}"));
   }
   if let Some(about) = guild.get("description").and_then(|about| about.text()) {
      lines.push(String::new());
      lines.push(about);
   }
   lines.push(String::new());
   lines.push(format!("ID: {id}"));
   (name, lines.join("\n"))
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct ServerInfo;

#[sunbird_sdk::plugin(
   grants: [discord_read],
   description: "Shows a server's details from the menu on it",
   version: "1.0.0",
   author: "saucertru, after Vencord's ServerInfo by Nuckyz",
)]
impl Plugin for ServerInfo {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Server info".to_owned(),
            icon:   Some(Icon::Mana("Id".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![],
      };
      HELD.set(Some(add_menu_action(0, MenuTarget::Guild, &row).map_err(|err| err.name())?));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let answer = get(format!("/guilds/{id}?with_counts=true")).await;
      let Some(guild) = answer
         .ok()
         .filter(|response| response.status == 200)
         .and_then(|response| Value::parse(&response.body))
      else {
         toast("Couldn't get this server's details");
         return;
      };
      let (name, text) = describe(id, &guild);
      let copy_id = Choice {
         label:  "Copy ID".to_owned(),
         icon:   None,
         danger: false,
      };
      let close = Choice {
         label:  "Close".to_owned(),
         icon:   None,
         danger: false,
      };
      if choose(Some(name), Some(text), vec![close, copy_id]).await == Some(1) {
         copy(&id.to_string());
         toast("ID copied");
      }
   }
}

