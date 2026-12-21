use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde_json::json;

scenario!(pauses_invites_after_asking, |app| {
   let server = app.server();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   format!("/guilds/{}", server.id()),
      },
      200,
      &json!({"features": ["COMMUNITY"]}),
   );
   app.reply_with(
      Api::Other {
         method: Method::Patch,
         path:   format!("/guilds/{}", server.id()),
      },
      200,
      &json!({}),
   );
   app.pick(0);
   app.server_actions()[0].press(server);
   assert_eq!(app.dialogs()[0].0.as_deref(), Some("Pause invites forever?"));
   assert!(app.requests().iter().any(|request| matches!(
      request,
      Api::Other { method: Method::Patch, path } if path == &format!("/guilds/{}", server.id())
   )));
   assert_eq!(app.toasts(), ["Invites paused"]);
});

scenario!(changes_nothing_when_cancelled, |app| {
   let server = app.server();
   app.reply_with(
      Api::Other {
         method: Method::Get,
         path:   format!("/guilds/{}", server.id()),
      },
      200,
      &json!({"features": ["INVITES_DISABLED"]}),
   );
   app.pick(1);
   app.server_actions()[0].press(server);
   assert_eq!(app.dialogs()[0].0.as_deref(), Some("Resume invites?"));
   assert!(!app.requests().iter().any(|request| matches!(request, Api::Other { method: Method::Patch, .. })));
   assert!(app.toasts().is_empty());
});
