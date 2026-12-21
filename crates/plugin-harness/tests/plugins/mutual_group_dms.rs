use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(lists_the_group_chats_you_share, |app| {
   let friend = app.user();
   let id = friend.id().to_string();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   "/users/@me/channels".to_owned(),
      },
      200,
      &json!([
         {"id": "1", "type": 3, "name": "Weekend plans", "recipients": [{"id": id, "username": "sam"}]},
         {"id": "2", "type": 3, "name": "", "recipients": [{"id": id, "username": "sam"}, {"id": "9", "username": "riley"}]},
         {"id": "3", "type": 3, "name": "Not them", "recipients": [{"id": "9", "username": "riley"}]},
         {"id": "4", "type": 1, "recipients": [{"id": id, "username": "sam"}]}
      ]),
   );
   // Closing the dialog; answering it is also what the test waits on.
   app.pick(0);
   app.user_action().press(friend);
   let (title, text) = app.dialogs().remove(0);
   assert_eq!(title.as_deref(), Some("2 mutual group chats"));
   assert_eq!(text.as_deref(), Some("• Weekend plans\n• sam, riley"));
});
