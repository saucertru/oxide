use plugin_harness::{
   Message,
   scenario,
};

scenario!(copies_a_text_files_contents, |app| {
   let message = Message::new(7).file("notes.txt");
   let row = app.action();
   assert!(row.shown_on(&message));
   assert!(!row.shown_on(&Message::new(8).file("cat.png")));
   app.web("https://cdn.discordapp.com/attachments/7/1/notes.txt", 200, &"hello world");
   row.press(&message);
   // The answer is JSON, so the text arrives quoted.
   assert_eq!(app.copied(), ["\"hello world\""]);
   assert_eq!(app.toasts(), ["File contents copied"]);
});
