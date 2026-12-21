//! After Vencord's iLoveSpam by botato and Animal: shows messages from accounts
//! Discord marked as likely spammers like any other, without the warning.

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   json::Value,
   rewrite::{
      intercept,
      set_raw_json,
   },
};
use sunbird_sdk::Event;

/// Discord's "likely spammer" user flag.
const SPAMMER: u64 = 1 << 20;

/// `message` with the spammer flag taken off its author, if it had it.
fn cleared(message: &Value) -> Option<String> {
   let author = message.get("author")?;
   let mut changed = false;
   for key in ["public_flags", "flags"] {
      if let Some(flags) = author.get(key).and_then(|flags| flags.unsigned()) {
         if flags & SPAMMER != 0 {
            author.set(key, &(flags & !SPAMMER).to_string());
            changed = true;
         }
      }
   }
   changed.then(|| {
      message.set("author", &author.to_text());
      message.to_text()
   })
}

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

struct ILoveSpam;

#[sunbird_sdk::plugin(
   grants: [gateway, rewrite],
   description: "Shows messages from accounts marked as likely spammers without hiding them",
   version: "1.0.0",
   author: "saucertru, after Vencord's iLoveSpam by botato and Animal",
)]
impl Plugin for ILoveSpam {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      HOOKS.set(vec![
         intercept(0, Event::MessageCreate.name(), all()).map_err(|err| format!("{err:?}"))?,
         intercept(1, Event::MessageUpdate.name(), all()).map_err(|err| format!("{err:?}"))?,
      ]);
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      if let Some(json) = cleared(&payload.json()) {
         let _ = set_raw_json(payload, &json);
      }
      Verdict::Keep
   }
}
