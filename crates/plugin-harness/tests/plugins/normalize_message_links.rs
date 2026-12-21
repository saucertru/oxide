use plugin_harness::scenario;

scenario!(points_message_links_at_discord_com, |app| {
   assert_eq!(
      app.send("see https://canary.discord.com/channels/1/2/3 and https://ptb.discordapp.com/channels/@me/4")
         .as_deref(),
      Some("see https://discord.com/channels/1/2/3 and https://discord.com/channels/@me/4")
   );
});

scenario!(leaves_other_pages, |app| {
   let text = "https://canary.discord.com/download";
   assert_eq!(app.send(text).as_deref(), Some(text));
});
