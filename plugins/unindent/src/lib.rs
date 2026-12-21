//! After Vencord's Unindent by Vendicated: takes the shared indent off code blocks
//! in messages you send, so code pasted from an editor isn't pushed to the right.

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

/// `code` with the indent every nonblank line shares taken off. Tabs and spaces
/// count alike, one character each.
fn dedent(code: &str) -> String {
   let shared = code
      .lines()
      .filter(|line| !line.trim().is_empty())
      .map(|line| line.len() - line.trim_start_matches([' ', '\t']).len())
      .min()
      .unwrap_or(0);
   code
      .split('\n')
      .map(|line| line.get(shared..).unwrap_or_else(|| line.trim_start_matches([' ', '\t'])))
      .collect::<Vec<_>>()
      .join("\n")
}

/// `text` with every ``` block dedented, or `None` when nothing changes.
fn unindent(text: &str) -> Option<String> {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(open) = rest.find("```") {
      out.push_str(&rest[..open + 3]);
      let body = &rest[open + 3..];
      let Some(close) = body.find("```") else {
         rest = body;
         break;
      };
      let block = &body[..close];
      // The language name, if any, stays on the opening line.
      let (head, code) = block.split_once('\n').unwrap_or(("", block));
      if block.contains('\n') {
         out.push_str(head);
         out.push('\n');
         out.push_str(&dedent(code));
      } else {
         out.push_str(block);
      }
      out.push_str("```");
      rest = &body[close + 3..];
   }
   out.push_str(rest);
   (out != text).then_some(out)
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

struct Unindent;

#[sunbird_sdk::plugin(
   grants: [messages],
   description: "Takes the extra indent off code blocks in messages you send",
   version: "1.0.0",
   author: "saucertru, after Vencord's Unindent by Vendicated",
)]
impl Plugin for Unindent {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      unindent(&text).map_or(Verdict::Keep, Verdict::Replace)
   }
}
