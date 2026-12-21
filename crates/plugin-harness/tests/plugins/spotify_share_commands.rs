use phoenix_runtime::CommandOutcome;
use plugin_harness::{
   Event,
   scenario,
};

scenario!(shares_the_song_playing, |app| {
   assert_eq!(app.command("track", ""), CommandOutcome::Nothing);
   assert_eq!(app.toasts(), ["Nothing is playing on Spotify"]);
   app.gateway_json(
      Event::SessionsReplace,
      r#"[{"session_id":"a","activities":[{"type":2,"name":"Spotify","sync_id":"4uLU6hMCjMI75M1A2tKUQC","details":"Never Gonna Give You Up","state":"Rick Astley","assets":{"large_text":"Whenever You Need Somebody"}}]}]"#,
   );
   assert_eq!(
      app.command("track", ""),
      CommandOutcome::Send("https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC".to_owned())
   );
   assert_eq!(
      app.command("listening", ""),
      CommandOutcome::Send("🎵 Never Gonna Give You Up by Rick Astley, from Whenever You Need Somebody".to_owned())
   );
});
