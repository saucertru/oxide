use phoenix_runtime::Decoration;
use plugin_harness::scenario;

scenario!(shows_when_the_answered_message_was_sent, |app| {
   app.draw_json(
      20,
      r#"{"id":"20","channel_id":"2","content":"yes!","author":{"id":"3"},"timestamp":"2024-06-15T13:00:00+00:00",
         "message_reference":{"message_id":"10","channel_id":"2"},
         "referenced_message":{"id":"10","channel_id":"2","content":"lunch?","author":{"id":"4"},"timestamp":"2024-06-15T12:00:00.000000+00:00"}}"#,
   );
   let drawn = app.decorations(Decoration::MessageContentMarkup, 20);
   assert_eq!(drawn.len(), 1);
   assert_eq!(drawn[0].text(), "↪ replying to a message from <t:1718452800:f>");
});

scenario!(draws_nothing_under_a_message_that_isnt_a_reply, |app| {
   app.draw_json(21, r#"{"id":"21","channel_id":"2","content":"hi","author":{"id":"3"},"timestamp":"2024-06-15T13:00:00+00:00"}"#);
   assert!(app.decorations(Decoration::MessageContentMarkup, 21).is_empty());
});
