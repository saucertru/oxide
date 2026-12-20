use phoenix_runtime::MountSlot;
use plugin_harness::scenario;

scenario!(leaves_messages_alone_until_pressed, |app| {
   assert_eq!(app.send("Hello there").as_deref(), Some("Hello there"));
});

scenario!(mocks_once_pressed_and_stops_when_pressed_again, |app| {
   let button = || app.button(MountSlot::ComposerActions);
   button().press();

   assert_eq!(button().label(), "Mock text (on)");
   assert_eq!(app.send("Hello there").as_deref(), Some("hElLo ThErE"));

   button().press();

   assert_eq!(button().label(), "Mock text (off)");
   assert_eq!(app.send("Hello there").as_deref(), Some("Hello there"));
});

scenario!(keeps_links_mentions_emojis_and_code, |app| {
   app.button(MountSlot::ComposerActions).press();

   assert_eq!(
      app.send("look https://Example.com/AbC <@123> :Pog: ok").as_deref(),
      Some("lOoK https://Example.com/AbC <@123> :Pog: oK")
   );
   assert_eq!(app.send("run `Cargo Test`").as_deref(), Some("run `Cargo Test`"));
});

scenario!(hiding_the_button_turns_it_off, |app| {
   app.button(MountSlot::ComposerActions).press();

   app.setting("show_button").switch(false);

   assert_eq!(app.send("Hello there").as_deref(), Some("Hello there"));
});

scenario!(starts_off_after_a_restart, |app| {
   app.button(MountSlot::ComposerActions).press();

   app.restart();

   assert_eq!(app.send("Hello there").as_deref(), Some("Hello there"));
});
