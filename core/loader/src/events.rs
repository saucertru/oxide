//! What we do with Discord's gateway messages for now: note in the core log
//! which kinds arrive, to see that our hook hears them. Only an event's name and
//! size are ever written down, never what is in it.

use std::{
   collections::HashSet,
   sync::mpsc::sync_channel,
};

use ox_discord::{
   etf,
   frame,
};

use crate::{
   log,
   state::State,
};

/// Messages waiting to be looked at. More than this at once are let go.
const WAITING: usize = 512;

/// Starts the thread that looks at messages, and answers what hands them to it.
pub fn start(mut state: State) -> Box<dyn Fn(&[u8]) + Send + Sync> {
   let (send, receive) = sync_channel::<Vec<u8>>(WAITING);
   let started = std::thread::Builder::new().name("oxide-events".into()).spawn(move || {
      let mut seen = HashSet::new();
      for message in receive {
         if seen.is_empty() {
            state.heard();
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
   Box::new(move |message| drop(send.try_send(message.to_vec())))
}
