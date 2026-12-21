//! After Vencord's PermissionsViewer by Nuckyz and Ven: right click someone in a
//! server to see their roles and every server permission those roles give them.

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
      current_place,
      toast,
   },
};

const NAMES: &[(u32, &str)] = &[
   (3, "Administrator"),
   (5, "Manage Server"),
   (28, "Manage Roles"),
   (4, "Manage Channels"),
   (1, "Kick Members"),
   (2, "Ban Members"),
   (40, "Time Out Members"),
   (13, "Manage Messages"),
   (27, "Manage Nicknames"),
   (30, "Manage Expressions"),
   (29, "Manage Webhooks"),
   (33, "Manage Events"),
   (34, "Manage Threads"),
   (7, "View Audit Log"),
   (19, "View Server Insights"),
   (17, "Mention @everyone and Roles"),
   (22, "Mute Members"),
   (23, "Deafen Members"),
   (24, "Move Members"),
   (8, "Priority Speaker"),
   (0, "Create Invite"),
   (26, "Change Nickname"),
   (10, "View Channels"),
   (11, "Send Messages"),
   (38, "Send Messages in Threads"),
   (35, "Create Public Threads"),
   (36, "Create Private Threads"),
   (14, "Embed Links"),
   (15, "Attach Files"),
   (6, "Add Reactions"),
   (18, "Use External Emoji"),
   (37, "Use External Stickers"),
   (16, "Read Message History"),
   (12, "Send Text-to-Speech Messages"),
   (46, "Send Voice Messages"),
   (49, "Create Polls"),
   (31, "Use Application Commands"),
   (50, "Use External Apps"),
   (39, "Use Activities"),
   (20, "Connect"),
   (21, "Speak"),
   (9, "Video"),
   (25, "Use Voice Activity"),
   (42, "Use Soundboard"),
   (45, "Use External Sounds"),
   (32, "Request to Speak"),
   (43, "Create Expressions"),
   (44, "Create Events"),
];

const ADMINISTRATOR: u64 = 1 << 3;

fn number(value: Option<Value>) -> Option<u64> {
   let value = value?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The member's role names, highest first, and the permission names they add up to.
pub fn permissions(guild: &Value, member: &Value, user: u64, server: u64) -> (Vec<String>, Vec<&'static str>) {
   let held: Vec<u64> = member
      .get("roles")
      .map(|roles| roles.items().into_iter().filter_map(|role| number(Some(role))).collect())
      .unwrap_or_default();
   let mut roles: Vec<(u64, String, u64)> = guild
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|role| {
         let id = number(role.get("id"))?;
         (id == server || held.contains(&id)).then(|| {
            let name = role.get("name").and_then(|name| name.text()).unwrap_or_default();
            let position = number(role.get("position")).unwrap_or(0);
            (position, name, number(role.get("permissions")).unwrap_or(0))
         })
      })
      .collect();
   roles.sort_by(|a, b| b.0.cmp(&a.0));
   let mut bits = roles.iter().fold(0, |bits, role| bits | role.2);
   let owner = number(guild.get("owner_id")) == Some(user);
   if owner || bits & ADMINISTRATOR != 0 {
      bits = u64::MAX;
   }
   let names = NAMES.iter().filter(|(bit, _)| bits & (1 << bit) != 0).map(|(_, name)| *name).collect();
   let mut shown: Vec<String> = roles.into_iter().map(|role| role.1).collect();
   if owner {
      shown.insert(0, "Server owner".to_owned());
   }
   (shown, names)
}

async fn json(path: String) -> Option<Value> {
   let response = get(path).await.ok().filter(|response| response.status == 200)?;
   Value::parse(&response.body)
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct PermissionsViewer;

#[sunbird_sdk::plugin(
   grants: [discord_read],
   description: "Shows someone's roles and server permissions, from the menu on them",
   version: "1.0.0",
   author: "saucertru, after Vencord's PermissionsViewer by Nuckyz and Ven",
)]
impl Plugin for PermissionsViewer {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Permissions".to_owned(),
            icon:   Some(Icon::Mana("Id".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![],
      };
      HELD.set(Some(add_menu_action(0, MenuTarget::User, &row).map_err(|err| err.name())?));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, user: u64) {
      let here = current_place();
      let server = match (here.guild, here.channel) {
         (Some(guild), _) => Some(guild),
         (None, Some(channel)) => {
            json(format!("/channels/{channel}")).await.and_then(|channel| number(channel.get("guild_id")))
         },
         (None, None) => None,
      };
      let Some(server) = server else {
         return toast("Open a server to see someone's permissions there");
      };
      let (Some(guild), Some(member)) = (
         json(format!("/guilds/{server}")).await,
         json(format!("/guilds/{server}/members/{user}")).await,
      ) else {
         return toast("Couldn't get their roles in this server");
      };
      let (roles, names) = permissions(&guild, &member, user, server);
      let who = member
         .get("nick")
         .and_then(|nick| nick.text())
         .or_else(|| member.get("user")?.get("global_name")?.text())
         .or_else(|| member.get("user")?.get("username")?.text())
         .unwrap_or_else(|| "Their".to_owned());
      let text = format!(
         "Roles: {}\n\n{}",
         roles.join(", "),
         if names.is_empty() { "No permissions".to_owned() } else { names.join("\n") }
      );
      choose(Some(format!("{who}'s permissions")), Some(text), vec![]).await;
   }
}
