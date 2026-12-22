//! What happens with Discord's gateway messages: plugins hear and may change them,
//! and the core log notes which kinds arrive, to see that our hook works. Only an
//! event's name and size are ever written down, never what is in it.

use std::{
   collections::HashSet,
   sync::mpsc::{
      RecvTimeoutError,
      sync_channel,
   },
   time::{
      Duration,
      Instant,
   },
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

/// How long Discord must run after the first message for a start to count as good.
const STEADY: Duration = Duration::from_secs(20);

/// Starts the thread that notes messages down, and answers what sees each one.
pub fn start(mut state: State) -> Box<dyn Fn(&[u8]) -> Option<Vec<u8>> + Send + Sync> {
   let (send, receive) = sync_channel::<Vec<u8>>(WAITING);
   let started = std::thread::Builder::new().name("oxide-events".into()).spawn(move || {
      let mut seen = HashSet::new();
      let mut refused = false;
      let (mut first, mut steady) = (None::<Instant>, false);
      loop {
         let message = match receive.recv_timeout(STEADY) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
         };
         if !steady && first.is_some_and(|first| first.elapsed() >= STEADY) {
            steady = true;
            state.steady();
            log("this start went well");
         }
         let Some(message) = message else { continue };
         first.get_or_insert_with(Instant::now);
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
