use plugin_harness::{
   App,
   Event,
   scenario,
};

const READY: &str = r#"{
   "user": {"id": "1", "username": "me"},
   "users": [{"id": "5", "username": "sam", "global_name": "Sam"}, {"id": "6", "username": "riley"}],
   "relationships": [{"id": "5", "type": 1}, {"id": "6", "type": 3}],
   "guilds": [{"id": "70", "properties": {"name": "Saucer Games"}}],
   "private_channels": [{"id": "80", "type": 3, "name": "Weekend plans"}]
}"#;

fn ready(app: &App) {
   app.gateway_json(Event::Ready, READY);
}

fn bodies(app: &App) -> Vec<String> {
   app.banners().into_iter().map(|banner| format!("{}: {}", banner.title, banner.body)).collect()
}

scenario!(tells_when_a_friend_removes_you, |app| {
   ready(app);
   app.gateway_json(Event::RelationshipRemove, r#"{"id": "5", "type": 1}"#);
   assert_eq!(bodies(app), ["Friend removed: Sam is no longer your friend."]);
});

scenario!(stays_quiet_when_you_remove_them, |app| {
   ready(app);
   assert!(app.deletes("/users/@me/relationships/5"));
   app.gateway_json(Event::RelationshipRemove, r#"{"id": "5", "type": 1}"#);
   assert!(app.banners().is_empty());
});

scenario!(tells_when_removed_from_a_server_but_not_when_leaving, |app| {
   ready(app);
   app.gateway_json(Event::GuildCreate, r#"{"id": "71", "name": "Minecraft"}"#);
   assert!(app.deletes("/users/@me/guilds/71"));
   app.gateway_json(Event::GuildDelete, r#"{"id": "71"}"#);
   // An outage isn't a removal.
   app.gateway_json(Event::GuildDelete, r#"{"id": "70", "unavailable": true}"#);
   assert!(app.banners().is_empty());

   app.gateway_json(Event::GuildDelete, r#"{"id": "70"}"#);
   assert_eq!(bodies(app).len(), 1);
   assert!(bodies(app)[0].contains("Saucer Games"));
});

scenario!(tells_when_removed_from_a_group_chat, |app| {
   ready(app);
   app.gateway_json(Event::ChannelRecipientRemove, r#"{"channel_id": "80", "user": {"id": "5"}}"#);
   assert!(app.banners().is_empty(), "someone else leaving isn't news");
   app.gateway_json(Event::ChannelRecipientRemove, r#"{"channel_id": "80", "user": {"id": "1"}}"#);
   assert_eq!(bodies(app), ["Removed from a group chat: You're no longer in Weekend plans."]);
});

scenario!(requests_only_when_switched_on, |app| {
   ready(app);
   app.gateway_json(Event::RelationshipRemove, r#"{"id": "6", "type": 3}"#);
   assert!(app.banners().is_empty());
   app.gateway_json(Event::RelationshipAdd, r#"{"id": "6", "type": 3, "user": {"id": "6", "username": "riley"}}"#);
   app.setting("requests").switch(true);
   app.gateway_json(Event::RelationshipRemove, r#"{"id": "6", "type": 3}"#);
   assert_eq!(bodies(app), ["Friend request cancelled: riley took back their friend request."]);
});
