//! What happens with Discord's gateway messages: plugins hear and may change them,
//! and the core log notes which kinds arrive, to see that our hook works. Only an
//! event's name and size are ever written down, never what is in it.

use std::{
   collections::HashSet,
   sync::mpsc::sync_channel,
};

use ox_discord::{
   etf,
   frame,
   gateway,
};

use crate::{
   log,
   plugins,
   state::State,
};

/// Messages waiting to be looked at. More than this at once are let go.
const WAITING: usize = 512;

/// Starts the thread that notes messages down, and answers what sees each one.
pub fn start(mut state: State) -> Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync> {
   let (send, receive) = sync_channel::<Vec<u8>>(WAITING);
   let started = std::thread::Builder::new().name("oxide-events".into()).spawn(move || {
      let mut seen = HashSet::new();
      let mut refused = false;
      for message in receive {
         if seen.is_empty() {
            state.heard();
         }
         if gateway::refused() && !refused {
            refused = true;
            log("gateway: Discord couldn't read a message of ours, so it only gets its own from here on");
         }
         let format = if message.first() == Some(&etf::VERSION) { "etf" } else { "json" };
         let name = match frame::text(&message).as_deref().and_then(frame::read) {
            Some(frame::Frame { t: Some(name), .. }) => name.into_owned(),
            Some(frame) => format!("op {}", frame.op),
            None => "something unreadable".into(),
         };
         if seen.insert(name.clone()) {
            log(&format!("gateway: first {name} ({format}, {} bytes)", message.len()));
         }
      }
   });
   if let Err(err) = started {
      log(&format!("couldn't start the events thread: {err}"));
   }
   // Copied, so Discord's own thread isn't kept waiting.
   Box::new(move |message| {
      let _ = send.try_send(message.to_vec());
      plugins::message(message)
   })
}
