use plugin_harness::{
   Event,
   Message,
   scenario,
};

scenario!(keeps_a_deleted_message_marked, |app| {
   let message = Message::new(900).saying("see you soon");
   app.draw_message(&message);

   assert!(app.receive(Event::MessageDelete, &message).is_none(), "Discord still deleted it");

   let shown = app.edited().expect("the message comes back");
   assert_eq!(shown.content(), "see you soon\n-# (deleted)");
});

scenario!(shows_what_an_edit_replaced_newest_first, |app| {
   let first = Message::new(900).saying("hello");
   app.draw_message(&first);
   let second = app.receive(Event::MessageUpdate, &Message::new(900).saying("hello there")).unwrap();
   assert_eq!(second.content(), "hello there\n-# was: hello");

   app.draw_message(&Message::new(900).saying(second.content()));
   let third = app.receive(Event::MessageUpdate, &Message::new(900).saying("hi")).unwrap();
   assert_eq!(third.content(), "hi\n-# was: hello there\n-# was: hello");
});

scenario!(leaves_a_message_it_never_saw, |app| {
   assert!(app.receive(Event::MessageDelete, &Message::new(901)).is_some());
});

scenario!(leaves_my_own_messages_unless_asked, |app| {
   let mine = Message::new(902).by(1).saying("oops");
   app.draw_message(&mine);
   assert!(app.receive(Event::MessageDelete, &mine).is_some());

   app.setting("mine").switch(true);
   app.draw_message(&mine);
   assert!(app.receive(Event::MessageDelete, &mine).is_none());
});

scenario!(does_nothing_when_switched_off, |app| {
   app.setting("deleted").switch(false);
   app.setting("edits").switch(false);
   let message = Message::new(903).saying("hello");
   app.draw_message(&message);

   assert!(app.receive(Event::MessageDelete, &message).is_some());
   let edit = app.receive(Event::MessageUpdate, &Message::new(903).saying("bye")).unwrap();
   assert_eq!(edit.content(), "bye");
});
