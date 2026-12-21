//! After Vencord's SpotifyShareCommands by katlyn: /track sends the song you're
//! playing on Spotify, and /listening says what it is.

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   log,
   types::Place,
};
use sunbird_sdk::Event;

#[derive(Clone)]
struct Playing {
   track:   String,
   song:    String,
   artists: String,
   album:   Option<String>,
}

thread_local! {
   static NOW: RefCell<Option<Playing>> = const { RefCell::new(None) };
   static HELD: RefCell<(Vec<Command>, Vec<Subscription>)> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// The Spotify song among the account's sessions' activities.
fn playing(sessions: &Value) -> Option<Playing> {
   sessions.items().into_iter().find_map(|session| {
      session.get("activities")?.items().into_iter().find_map(|activity| {
         let spotify = activity.get("name").and_then(|name| name.text()).as_deref() == Some("Spotify")
            && activity.get("type").and_then(|kind| kind.unsigned()) == Some(2);
         if !spotify {
            return None;
         }
         Some(Playing {
            track:   activity.get("sync_id")?.text()?,
            song:    activity.get("details").and_then(|song| song.text()).unwrap_or_default(),
            artists: activity.get("state").and_then(|who| who.text()).unwrap_or_default(),
            album:   activity.get("assets").and_then(|art| art.get("large_text")?.text()),
         })
      })
   })
}

fn run(tag: u32) -> Outcome {
   let Some(now) = NOW.with_borrow(Clone::clone) else {
      return Outcome::Reply("Nothing is playing on Spotify".into());
   };
   match tag {
      0 => Outcome::Send(format!("https://open.spotify.com/track/{}", now.track)),
      _ => {
         let artists = now.artists.replace("; ", ", ");
         Outcome::Send(match now.album {
            Some(album) if album != now.song => format!("🎵 {} by {artists}, from {album}", now.song),
            _ => format!("🎵 {} by {artists}", now.song),
         })
      },
   }
}

struct SpotifyShareCommands;

#[sunbird_sdk::plugin(
   grants: [gateway],
   description: "Adds /track and /listening to share what you play on Spotify",
   version: "1.0.0",
   author: "saucertru, after Vencord's SpotifyShareCommands by katlyn",
)]
impl Plugin for SpotifyShareCommands {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut commands = Vec::new();
      for (tag, name, about) in [
         (0, "track", "Sends the Spotify song you're playing"),
         (1, "listening", "Says which Spotify song you're playing"),
      ] {
         match register(tag, name, about, None) {
            Ok(command) => commands.push(command),
            Err(_) => log::write(log::Level::Warn, &format!("/{name} is taken")),
         }
      }
      let hooks = vec![
         subscribe(0, Event::Ready.name(), all()).map_err(|err| format!("READY: {err:?}"))?,
         subscribe(1, "SESSIONS_REPLACE", all()).map_err(|err| format!("SESSIONS_REPLACE: {err:?}"))?,
      ];
      HELD.set((commands, hooks));
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      let sessions = if tag == 0 { json.get("sessions") } else { Some(json) };
      if let Some(sessions) = sessions {
         NOW.set(playing(&sessions));
      }
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      run(tag)
   }
}
