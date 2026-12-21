use plugin_harness::{
   Message,
   scenario,
};

scenario!(copies_the_one_custom_emoji, |app| {
   let message = Message::new(1).saying("nice <:pog:123> :)");
   let row = app.action();
   assert!(row.shown_on(&message));
   assert!(!row.shown_on(&Message::new(2).saying("no emoji 😀 <b>")));
   row.press(&message);
   assert_eq!(app.copied(), ["<:pog:123>"]);
});

scenario!(asks_which_when_there_are_several, |app| {
   let message = Message::new(1).saying("<:pog:123> <a:dance:456>");
   app.pick(1);
   app.action().press(&message);
   assert_eq!(app.copied(), ["<a:dance:456>"]);
});
