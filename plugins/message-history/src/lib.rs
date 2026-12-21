//! Message History, Rustcordia's take on Vencord's MessageLogger: a deleted message stays in chat, marked deleted,
//! and an edited one shows what it said before. Everything stays on this device and is gone when
//! Discord reloads the chat.

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   rewrite::{
      enqueue_update,
      intercept,
      set_content,
   },
   stores::drawn_message,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "deleted",
      title = "Keep deleted messages",
      description = "Leave deleted messages in chat, marked as deleted",
      default = true
   )]
   deleted: bool,
   #[setting(
      key = "edits",
      title = "Show edit history",
      description = "Show what an edited message said before, under the new text",
      default = true
   )]
   edits: bool,
   #[setting(
      key = "bots",
      title = "Include bots",
      description = "Also keep bots' deleted and edited messages",
      default = false
   )]
   bots: bool,
   #[setting(
      key = "mine",
      title = "Include my own messages",
      description = "Also keep messages you deleted or edited yourself",
      default = false
   )]
   mine: bool,
}

/// What the plugin adds to a message, each on its own small line.
const DELETED: &str = "\n-# (deleted)";
const WAS: &str = "\n-# was: ";

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

/// A message's own words, without the lines this plugin added.
fn own_words(content: &str) -> &str {
   let ends = [content.find(WAS), content.find(DELETED)];
   let end = ends.into_iter().flatten().min().unwrap_or(content.len());
   &content[..end]
}

/// The edit history lines already under a message.
fn history(content: &str) -> &str {
   match content.find(WAS) {
      Some(start) => content[start..].trim_end_matches(DELETED),
      None => "",
   }
}

/// One history line. A small line holds one line of text, so line breaks become ` / `.
fn was_line(words: &str) -> String {
   let flat: Vec<&str> = words.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
   format!("{WAS}{}", flat.join(" / "))
}

/// The message as it now reads: `new` words, then what it said before, newest first.
fn with_history(new: &str, old: &str) -> String {
   if own_words(old).trim().is_empty() {
      return new.to_owned();
   }
   format!("{new}{}{}", was_line(own_words(old)), history(old))
}

fn deleted(content: &str) -> String {
   if content.ends_with(DELETED) { content.to_owned() } else { format!("{content}{DELETED}") }
}

/// Whether the plugin looks after messages by this author.
fn watched(author_id: Option<u64>, bot: bool, options: &Options) -> bool {
   if bot && !options.bots {
      return false;
   }
   options.mine || author_id.is_none() || author_id != current_user()
}

struct MessageLogger;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, rewrite],
   description: "Keeps deleted messages in chat and shows the edit history of messages. Nothing \
                 leaves this device, and it's gone when Discord reloads the chat.",
   version: "1.0.0",
   author: "saucertru",
)]
impl Plugin for MessageLogger {
   async fn init() -> Result<(), String> {
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      HOOKS.set(vec![
         intercept(0, Event::MessageDelete.name(), all()).map_err(|err| format!("{err:?}"))?,
         intercept(1, Event::MessageUpdate.name(), all()).map_err(|err| format!("{err:?}"))?,
      ]);
      Ok(())
   }

   fn rewrite(tag: u32, payload: &Payload) -> Verdict {
      let options = Options::load();
      // Discord only knows what it drew, so a message never on screen goes as usual.
      let Some(shown) = payload.id().and_then(drawn_message) else {
         return Verdict::Keep;
      };
      let author = shown.author();
      let (author_id, bot) = (author.as_ref().and_then(|user| user.id()), author.is_some_and(|user| user.bot()));
      if !watched(author_id, bot, &options) {
         return Verdict::Keep;
      }
      let old = shown.content().unwrap_or_default();
      match tag {
         0 if options.deleted => {
            // Kept off Discord's handler, then shown again as it was, marked.
            let Ok(kept) = shown.detach() else { return Verdict::Keep };
            if kept.set_content(&deleted(&old)).is_err() || enqueue_update(&kept).is_err() {
               return Verdict::Keep;
            }
            Verdict::Drop
         }
         1 if options.edits => {
            // An embed loading in also updates a message, with no new words.
            if let Some(new) = payload.content()
               && own_words(&old) != new
            {
               let _ = set_content(payload, &with_history(&new, &old));
            }
            Verdict::Keep
         }
         _ => Verdict::Keep,
      }
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keeps_every_earlier_version_newest_first() {
      let once = with_history("hello there", "hello");
      assert_eq!(once, "hello there\n-# was: hello");
      let twice = with_history("hi", &once);
      assert_eq!(twice, "hi\n-# was: hello there\n-# was: hello");
      assert_eq!(own_words(&twice), "hi");
   }

   #[test]
   fn flattens_lines_and_marks_deletes_once() {
      assert_eq!(was_line("one\n\ntwo"), "\n-# was: one / two");
      assert_eq!(deleted(&deleted("bye")), "bye\n-# (deleted)");
      assert_eq!(with_history("new", ""), "new");
   }
}
