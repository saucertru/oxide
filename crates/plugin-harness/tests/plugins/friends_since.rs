use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(shows_when_you_became_friends, |app| {
   let friend = app.user();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   "/users/@me/relationships".to_owned(),
      },
      200,
      &json!([{
         "id": friend.id().to_string(),
         "type": 1,
         "since": "2021-03-04T12:00:00.000000+00:00",
         "user": {"id": friend.id().to_string(), "username": "sam", "global_name": "Sam"}
      }]),
   );
   // Closing the dialog; answering it is also what the test waits on.
   app.pick(0);
   app.user_action().press(friend);
   let dialogs = app.dialogs();
   assert_eq!(dialogs.len(), 1);
   let text = dialogs[0].1.clone().unwrap();
   assert!(text.starts_with("You and Sam have been friends since 4 March 2021, "), "{text}");
});

scenario!(says_so_when_not_friends, |app| {
   let stranger = app.user();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   "/users/@me/relationships".to_owned(),
      },
      200,
      &json!([]),
   );
   app.user_action().press(stranger);
   assert_eq!(app.toasts(), ["You aren't friends"]);
});
