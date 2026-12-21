//! After Vencord's NormalizeMessageLinks by bb010g: links to messages you send
//! from PTB, Canary or the old discordapp.com point at discord.com, so they open
//! for everyone the same way.

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

const HOSTS: [&str; 6] = [
   "https://ptb.discord.com/",
   "https://canary.discord.com/",
   "https://discordapp.com/",
   "https://ptb.discordapp.com/",
   "https://canary.discordapp.com/",
   "https://www.discord.com/",
];

fn normalize(text: &str) -> Option<String> {
   let mut out = text.to_owned();
   for host in HOSTS {
      let mut from = 0;
      while let Some(at) = out[from..].find(host).map(|at| at + from) {
         let path = &out[at + host.len()..];
         // Only message, channel and server links: other pages differ by host.
         if path.starts_with("channels/") {
            out.replace_range(at..at + host.len(), "https://discord.com/");
            from = at + "https://discord.com/".len();
         } else {
            from = at + host.len();
         }
      }
   }
   (out != text).then_some(out)
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct NormalizeMessageLinks;

#[sunbird_sdk::plugin(
   grants: [messages],
   description: "Sends links to messages from PTB and Canary as plain discord.com links",
   version: "1.0.0",
   author: "saucertru, after Vencord's NormalizeMessageLinks by bb010g",
)]
impl Plugin for NormalizeMessageLinks {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      normalize(&text).map_or(Verdict::Keep, Verdict::Replace)
   }
}
