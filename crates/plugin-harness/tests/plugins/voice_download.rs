use plugin_harness::{
   Message,
   scenario,
};

scenario!(downloads_audio_only, |app| {
   let voice = Message::new(1).file("voice-message.ogg");
   let picture = Message::new(2).file("cat.png");
   let row = app.action();
   assert!(row.shown_on(&voice));
   assert!(!row.shown_on(&picture));
   row.press(&voice);
   assert_eq!(app.opened().len(), 1);
   assert!(app.opened()[0].ends_with("/voice-message.ogg"));
});
