use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(shows_a_servers_details, |app| {
   let server = app.server();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   format!("/guilds/{}?with_counts=true", server.id()),
      },
      200,
      &json!({
         "name": "Saucer Games",
         "owner_id": "42",
         "approximate_member_count": 120,
         "approximate_presence_count": 30,
         "premium_subscription_count": 7,
         "premium_tier": 2,
         "verification_level": 1,
         "roles": [{}, {}],
         "emojis": [{}],
         "stickers": []
      }),
   );
   let actions = app.server_actions();
   assert_eq!(actions[0].label(), "Server info");
   // Closing the dialog; answering it is also what the test waits on.
   app.pick(0);
   actions[0].press(server);
   let (title, text) = app.dialogs().remove(0);
   assert_eq!(title.as_deref(), Some("Saucer Games"));
   let text = text.unwrap();
   for line in ["Created: ", "Owner: <@42>", "Members: 120 (30 online)", "Boosts: 7 (level 2)", "Roles: 2", "Verification: Low"] {
      assert!(text.contains(line), "{line} missing from\n{text}");
   }
});
