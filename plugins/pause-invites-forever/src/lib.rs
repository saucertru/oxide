//! After Vencord's PauseInvitesForever by Dolfies: servers you manage can pause
//! their invites with no end date, where Discord's own menu stops at 24 hours.

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      toast,
   },
};

const PAUSED: &str = "INVITES_DISABLED";

fn button(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

/// `features` with [`PAUSED`] added or taken out, as a JSON list.
fn switched(features: &[String], pause: bool) -> String {
   let mut kept: Vec<&str> =
      features.iter().map(String::as_str).filter(|feature| *feature != PAUSED).collect();
   if pause {
      kept.push(PAUSED);
   }
   let quoted: Vec<String> = kept.iter().map(|feature| format!("\"{feature}\"")).collect();
   format!("{{\"features\":[{}]}}", quoted.join(","))
}

async fn toggle(guild: u64) -> Result<&'static str, &'static str> {
   let response = get(format!("/guilds/{guild}")).await.map_err(|_| "Couldn't reach Discord")?;
   let info = (response.status == 200)
      .then(|| Value::parse(&response.body))
      .flatten()
      .ok_or("Couldn't get this server")?;
   let features: Vec<String> = info
      .get("features")
      .map(|list| list.items().iter().filter_map(Value::text).collect())
      .unwrap_or_default();
   let paused = features.iter().any(|feature| feature == PAUSED);
   let (title, text, go) = if paused {
      ("Resume invites?", "People will be able to join with this server's invites again.", "Resume")
   } else {
      (
         "Pause invites forever?",
         "No one can join with an invite until you resume them. Members already here stay.",
         "Pause",
      )
   };
   if choose(Some(title.to_owned()), Some(text.to_owned()), vec![button(go, !paused), button("Cancel", false)])
      .await
      != Some(0)
   {
      return Ok("");
   }
   let request = Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}"),
      body:   Some(switched(&features, !paused)),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {
         Ok(if paused { "Invites resumed" } else { "Invites paused" })
      },
      Ok(response) if response.status == 403 => Err("You need Manage Server for that"),
      _ => Err("Discord didn't change it"),
   }
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct PauseInvitesForever;

#[sunbird_sdk::plugin(
   grants: [discord_read, discord_write],
   description: "Pauses a server's invites with no end date, from the menu on the server",
   version: "1.0.0",
   author: "saucertru, after Vencord's PauseInvitesForever by Dolfies",
)]
impl Plugin for PauseInvitesForever {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Pause or resume invites".to_owned(),
            icon:   Some(Icon::Mana("BrowserLink".to_owned())),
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
      match toggle(id).await {
         Ok("") => {},
         Ok(done) | Err(done) => toast(done),
      }
   }
}
