use plugin_harness::{
   Api,
   scenario,
};
use serde_json::json;

scenario!(opens_a_connected_account, |app| {
   let user = app.user();
   app.reply_with(
      Api::Profile { user: user.id() },
      200,
      &json!({"connected_accounts": [
         {"type": "github", "name": "saucertru", "id": "1", "verified": true},
         {"type": "xbox", "name": "Saucer", "id": "2", "verified": false}
      ]}),
   );
   app.pick(0);
   app.user_actions().into_iter().find(|row| row.label() == "Connections").unwrap().press(user);
   assert_eq!(app.opened(), ["https://github.com/saucertru"]);
});
