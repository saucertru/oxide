//! What the loader remembers between starts, in `core.txt` in Oxide's folder.

use std::{
   fs,
   path::PathBuf,
};

use ox_discord::places;
use ox_scan::{
   Function,
   Image,
};

/// How many starts in a row may end early before one goes without our hooks.
const TRIES: u32 = 3;

/// One line: the Discord build and our version, how many starts in a row ended
/// early, and where the gateway is. Another build or version starts afresh.
pub struct State {
   path:  Option<PathBuf>,
   key:   String,
   tries: u32,
   place: Option<Function>,
}

impl State {
   pub fn load(build: &str) -> Self {
      let path = crate::home().map(|home| home.join("core.txt"));
      let key = format!("{build}/{}", env!("CARGO_PKG_VERSION"));
      let text = path.as_ref().and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
      let mut words = text.split_whitespace();
      let known = words.next() == Some(&key);
      let mut number = || words.next().filter(|_| known)?.parse::<u32>().ok();
      let tries = number().unwrap_or(0);
      let place = number().zip(number()).map(|(start, end)| Function { start, end });
      Self { path, key, tries, place }
   }

   fn save(&self) {
      if let (Some(path), Some(place)) = (&self.path, self.place) {
         let _ = fs::write(path, format!("{} {} {} {}\n", self.key, self.tries, place.start, place.end));
      }
   }

   /// Where the gateway is, looked for only the first time.
   pub fn place(&mut self, image: &Image<'_>) -> Option<Function> {
      self.place = self.place.filter(|place| image.function_at(place.start) == Some(*place)).or_else(|| places::gateway_message(image));
      self.place
   }

   /// Whether to hook this time. Counts it as a start that ended early until
   /// [`State::steady`]. After too many, one start goes without, and the next
   /// tries again: at worst, every other start works.
   pub fn may_try(&mut self) -> bool {
      let may = self.tries < TRIES;
      self.tries = if may { self.tries + 1 } else { TRIES - 1 };
      self.save();
      may
   }

   /// Discord has run well with our hooks for a while.
   pub fn steady(&mut self) {
      self.tries = 0;
      self.save();
   }
}
