use phoenix_runtime::CommandOutcome;
use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(makes_and_lists_invites, |app| {
   app.reply_with(
      Api::Other {
         method: Method::Post,
         path:   "/users/@me/invites".to_owned(),
      },
      200,
      &json!({"code": "abc123"}),
   );
   assert_eq!(app.command("create-friend-invite", ""), CommandOutcome::Nothing);
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   "/users/@me/invites".to_owned(),
      },
      200,
      &json!([{"code": "abc123", "uses": 1, "max_uses": 5}]),
   );
   drop(app.command("view-friend-invites", ""));
   assert_eq!(app.toasts(), [
      "Your friend invite: https://discord.gg/abc123",
      "https://discord.gg/abc123, used 1 of 5 times",
   ]);
});
