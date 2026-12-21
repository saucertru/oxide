//! After Vencord's EmoteCloner by Ven and Nuckyz: adds a custom emoji from a
//! message to one of your servers that lets you manage its emoji.

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      toast,
   },
};

/// A custom emoji in a message.
struct Emoji {
   name:     String,
   id:       u64,
   animated: bool,
}

fn emoji(text: &str) -> Vec<Emoji> {
   let mut found: Vec<Emoji> = Vec::new();
   let mut rest = text;
   while let Some(open) = rest.find('<') {
      rest = &rest[open + 1..];
      let Some(close) = rest.find('>') else { break };
      if let [kind @ ("" | "a"), name, id] = rest[..close].split(':').collect::<Vec<_>>()[..] {
         let named = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
         if let (true, Ok(id)) = (named, id.parse()) {
            if !found.iter().any(|seen| seen.id == id) {
               found.push(Emoji { name: name.to_owned(), id, animated: kind == "a" });
            }
         }
      }
   }
   found
}

fn row(label: String) -> Choice {
   Choice { label, icon: None, danger: false }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let n = (u32::from(chunk[0]) << 16)
         | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
         | u32::from(*chunk.get(2).unwrap_or(&0));
      for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
         out.push(if at <= chunk.len() { BASE64[(n >> shift & 63) as usize] as char } else { '=' });
      }
   }
   out
}

const ADMINISTRATOR: u64 = 1 << 3;
const MANAGE_EXPRESSIONS: u64 = 1 << 30;

/// The servers where the account may add emoji, as (id, name).
async fn servers() -> Option<Vec<(u64, String)>> {
   let response = get("/users/@me/guilds".to_owned()).await.ok().filter(|got| got.status == 200)?;
   let list = Value::parse(&response.body)?;
   Some(
      list.items()
         .into_iter()
         .filter_map(|guild| {
            let rights = guild.get("permissions").and_then(|rights| {
               rights.unsigned().or_else(|| rights.text()?.parse().ok())
            })?;
            let owner = guild.get("owner").and_then(|owner| owner.boolean()) == Some(true);
            (owner || rights & (ADMINISTRATOR | MANAGE_EXPRESSIONS) != 0).then(|| {
               let id = guild.get("id")?.text()?.parse().ok()?;
               Some((id, guild.get("name")?.text()?))
            })?
         })
         .collect(),
   )
}

async fn clone(emoji: &Emoji, guild: u64) -> Result<(), &'static str> {
   let ending = if emoji.animated { "gif" } else { "png" };
   let request = Request {
      method: Method::Get,
      url: format!("https://cdn.discordapp.com/emojis/{}.{ending}?size=128", emoji.id),
      headers: vec![],
      body: None,
   };
   let picture = match fetch(request).await {
      Ok(response) if response.status == 200 => response.body,
      _ => return Err("Couldn't get the emoji's picture"),
   };
   let body = format!(
      r#"{{"name":"{}","image":"data:image/{ending};base64,{}"}}"#,
      emoji.name,
      base64(&picture)
   );
   let made = Write { method: WriteMethod::Post, path: format!("/guilds/{guild}/emojis"), body: Some(body) };
   match send(made).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) if response.status == 403 => Err("You can't add emoji there"),
      Ok(response) if response.status == 400 => Err("That server has no emoji slots left"),
      _ => Err("Discord didn't add it"),
   }
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct EmoteCloner;

#[sunbird_sdk::plugin(
   grants: [discord_read, discord_write, http],
   description: "Adds a message's custom emoji to one of your servers",
   version: "1.0.0",
   author: "saucertru, after Vencord's EmoteCloner by Ven and Nuckyz",
)]
impl Plugin for EmoteCloner {
   async fn init() -> Result<(), String> {
      let action = MessageAction {
         row:         Choice {
            label:  "Clone emoji".to_owned(),
            icon:   Some(Icon::Mana("EmojiGrinningFaceWithBigEyes".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    vec![],
      };
      HELD.set(Some(add_message_action(0, &action).map_err(|err| err.name())?));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !emoji(&message.content().unwrap_or_default()).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let found = emoji(&message.content().unwrap_or_default());
      let picked = match found.len() {
         0 => return,
         1 => &found[0],
         _ => {
            let rows = found.iter().map(|one| row(format!(":{}:", one.name))).collect();
            match choose(Some("Clone which emoji?".to_owned()), None, rows).await {
               Some(at) => &found[at as usize],
               None => return,
            }
         },
      };
      let Some(places) = servers().await else {
         return toast("Couldn't get your servers");
      };
      if places.is_empty() {
         return toast("You don't manage emoji in any server");
      }
      let rows = places.iter().map(|(_, name)| row(name.clone())).collect();
      let Some(at) = choose(Some(format!("Add :{}: to", picked.name)), None, rows).await else {
         return;
      };
      let (guild, name) = &places[at as usize];
      match clone(picked, *guild).await {
         Ok(()) => toast(&format!("Added :{}: to {name}", picked.name)),
         Err(why) => toast(why),
      }
   }
}
