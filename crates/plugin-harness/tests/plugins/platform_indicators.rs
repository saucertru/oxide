use phoenix_runtime::Decoration;
use plugin_harness::{
   Event,
   scenario,
};

scenario!(shows_each_platform_in_its_status_colour, |app| {
   let user = app.user();
   app.gateway_json(
      Event::PresenceUpdate,
      &format!(r#"{{"user":{{"id":"{}"}},"status":"online","client_status":{{"desktop":"online","mobile":"idle"}}}}"#, user.id()),
   );
   let drawn = app.decorations(Decoration::MemberName, user.id());
   let colours: Vec<Option<u32>> = drawn.iter().flat_map(|one| one.icons().map(|icon| icon.color)).collect();
   assert_eq!(colours, [Some(0xFF23_A55A), Some(0xFFF0_B232)]);

   app.gateway_json(
      Event::PresenceUpdate,
      &format!(r#"{{"user":{{"id":"{}"}},"status":"offline","client_status":{{}}}}"#, user.id()),
   );
   assert!(app.decorations(Decoration::MemberName, user.id()).is_empty());
});
