//! After Vencord's CopyEmojiMarkdown by HappyEnderman: copies a message's custom
//! emoji as the `<:name:id>` text that sends it, for pasting into bots or notes.

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      toast,
   },
};

/// Each distinct custom emoji in `text`, as written: `<:name:id>` or `<a:name:id>`.
pub fn emoji(text: &str) -> Vec<String> {
   let mut found = Vec::new();
   let mut rest = text;
   while let Some(open) = rest.find('<') {
      rest = &rest[open..];
      let Some(close) = rest.find('>') else { break };
      let inner = &rest[1..close];
      let parts: Vec<&str> = inner.split(':').collect();
      let valid = matches!(parts.as_slice(), ["" | "a", name, id]
         if !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !id.is_empty()
            && id.chars().all(|c| c.is_ascii_digit()));
      let whole = &rest[..=close];
      if valid && !found.iter().any(|seen| seen == whole) {
         found.push(whole.to_owned());
      }
      rest = &rest[1..];
   }
   found
}

fn listed(message: &Message) -> Vec<String> {
   emoji(&message.content().unwrap_or_default())
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct CopyEmojiMarkdown;

#[sunbird_sdk::plugin(
   grants: [],
   description: "Copies a message's custom emoji as <:name:id> text",
   version: "1.0.0",
   author: "saucertru, after Vencord's CopyEmojiMarkdown by HappyEnderman",
)]
impl Plugin for CopyEmojiMarkdown {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Copy emoji markdown".to_owned(),
            icon:   Some(Icon::Mana("EmojiGrinningFaceWithBigEyes".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    vec![],
      };
      HELD.set(Some(add_message_action(0, &row).map_err(|err| err.name())?));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !listed(message).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let found = listed(message);
      let picked = match found.len() {
         0 => return,
         1 => found[0].clone(),
         _ => {
            let mut rows: Vec<Choice> = found
               .iter()
               .map(|one| Choice {
                  label:  one.split(':').nth(1).unwrap_or(one).to_owned(),
                  icon:   None,
                  danger: false,
               })
               .collect();
            rows.push(Choice {
               label:  "All of them".to_owned(),
               icon:   None,
               danger: false,
            });
            match choose(Some("Copy which emoji?".to_owned()), None, rows).await {
               Some(at) if (at as usize) < found.len() => found[at as usize].clone(),
               Some(_) => found.join(" "),
               None => return,
            }
         },
      };
      copy(&picked);
      toast("Emoji markdown copied");
   }
}
