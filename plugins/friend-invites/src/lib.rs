//! After Vencord's FriendInvites by afn: /create-friend-invite makes a link
//! anyone can open to add you, /view-friend-invites lists yours and
//! /revoke-friend-invites ends them all.

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::Value,
   log,
   types::Place,
};

const COMMANDS: [(&str, &str); 3] = [
   ("create-friend-invite", "Makes a link that adds you as a friend"),
   ("view-friend-invites", "Lists your friend invite links"),
   ("revoke-friend-invites", "Ends all your friend invite links"),
];

fn link(invite: &Value) -> Option<String> {
   let code = invite.get("code")?.text()?;
   let uses = invite.get("uses").and_then(|uses| uses.unsigned()).unwrap_or(0);
   let most = invite.get("max_uses").and_then(|most| most.unsigned()).unwrap_or(0);
   Some(match most {
      0 => format!("https://discord.gg/{code}, used {uses} times"),
      _ => format!("https://discord.gg/{code}, used {uses} of {most} times"),
   })
}

async fn create() -> Outcome {
   let request = Write {
      method: WriteMethod::Post,
      path:   "/users/@me/invites".to_owned(),
      body:   Some("{}".to_owned()),
   };
   let made = match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => Value::parse(&response.body),
      _ => None,
   };
   match made.as_ref().and_then(|invite| invite.get("code")?.text()) {
      Some(code) => Outcome::Reply(format!("Your friend invite: https://discord.gg/{code}")),
      None => Outcome::Reply("Discord didn't make an invite".into()),
   }
}

async fn view() -> Outcome {
   let listed = match get("/users/@me/invites".to_owned()).await {
      Ok(response) if response.status == 200 => Value::parse(&response.body),
      _ => None,
   };
   let Some(listed) = listed else {
      return Outcome::Reply("Couldn't get your friend invites".into());
   };
   let lines: Vec<String> = listed.items().iter().filter_map(link).collect();
   Outcome::Reply(if lines.is_empty() {
      "You have no friend invites. Make one with /create-friend-invite".into()
   } else {
      lines.join("\n")
   })
}

async fn revoke() -> Outcome {
   let request = Write {
      method: WriteMethod::Delete,
      path:   "/users/@me/invites".to_owned(),
      body:   None,
   };
   Outcome::Reply(match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => "Your friend invites are revoked",
      _ => "Discord didn't revoke them",
   }
   .into())
}

thread_local! {
   static HELD: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

struct FriendInvites;

#[sunbird_sdk::plugin(
   grants: [discord_read, discord_write],
   description: "Adds /create-friend-invite, /view-friend-invites and /revoke-friend-invites",
   version: "1.0.0",
   author: "saucertru, after Vencord's FriendInvites by afn",
)]
impl Plugin for FriendInvites {
   async fn init() -> Result<(), String> {
      let mut held = Vec::new();
      for (tag, (name, about)) in (0..).zip(COMMANDS) {
         match register(tag, name, about, None) {
            Ok(command) => held.push(command),
            Err(_) => log::write(log::Level::Warn, &format!("/{name} is taken")),
         }
      }
      HELD.set(held);
      Ok(())
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      match tag {
         0 => create().await,
         1 => view().await,
         2 => revoke().await,
         _ => Outcome::None,
      }
   }
}
