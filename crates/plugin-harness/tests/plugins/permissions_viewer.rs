use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(lists_roles_and_permissions_in_the_open_server, |app| {
   let server = app.server();
   let channel = server.channel().open();
   let user = app.user();
   let (guild, member) = (server.id().to_string(), user.id().to_string());
   app.reply_with(
      Api::Other { method: Method::Get, path: format!("/channels/{}", channel.id()) },
      200,
      &json!({"id": channel.id().to_string(), "guild_id": guild}),
   );
   app.reply_with(
      Api::Other { method: Method::Get, path: format!("/guilds/{guild}") },
      200,
      &json!({"owner_id": "1", "roles": [
         {"id": guild, "name": "@everyone", "position": 0, "permissions": ((1u64 << 10) | (1 << 11)).to_string()},
         {"id": "500", "name": "Moderator", "position": 3, "permissions": ((1u64 << 13) | (1 << 40)).to_string()},
         {"id": "501", "name": "Unheld", "position": 4, "permissions": "8"}
      ]}),
   );
   app.reply_with(
      Api::Other { method: Method::Get, path: format!("/guilds/{guild}/members/{member}") },
      200,
      &json!({"nick": "Sammy", "roles": ["500"]}),
   );
   app.pick(0);
   app.user_actions().into_iter().find(|row| row.label() == "Permissions").unwrap().press(user);
   let (title, text) = app.dialogs().remove(0);
   assert_eq!(title.as_deref(), Some("Sammy's permissions"));
   assert_eq!(
      text.as_deref(),
      Some("Roles: Moderator, @everyone\n\nTime Out Members\nManage Messages\nView Channels\nSend Messages")
   );
});
