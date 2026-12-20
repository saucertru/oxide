//! Rustcordia's first plugin, small enough to copy as a starting point: one
//! setting, one chat bar button, and one hook on the messages you send.

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "show_button",
      title = "Chat bar button",
      description = "Show the button that turns mock text on and off",
      default = true
   )]
   show_button: bool,
}

thread_local! {
   /// Whether messages are being mocked. Always off after a restart, so you
   /// never mock someone by accident.
   static ON: Cell<bool> = const { Cell::new(false) };
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   /// Dropping the hook gives sending back to Discord.
   static SEND: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

/// Alternates the case of letters. Links, mentions, emojis, commands and code
/// break when their case changes, so words that look like one stay as typed.
fn mock(text: &str) -> String {
   if text.contains('`') || text.starts_with('/') {
      return text.to_owned();
   }
   let mut upper = false;
   text
      .split_inclusive(char::is_whitespace)
      .map(|word| {
         let fixed = word.contains("://")
            || word.contains('<')
            || word.contains('>')
            || word.contains('@')
            || word.matches(':').count() > 1;
         if fixed {
            return word.to_owned();
         }
         word
            .chars()
            .map(|letter| {
               if !letter.is_alphabetic() {
                  return letter.to_string();
               }
               let out = if upper {
                  letter.to_uppercase().to_string()
               } else {
                  letter.to_lowercase().to_string()
               };
               upper = !upper;
               out
            })
            .collect()
      })
      .collect()
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Mock text (on)" } else { "Mock text (off)" }.to_owned(),
      icon:     Some(Icon::Mana("AngleBrackets".to_owned())),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn show_button() {
   let mounted = Node::create(0, &look(ON.get()))
      .and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted)));
   match mounted {
      Ok(button) => BUTTON.set(Some(button)),
      Err(err) => write(Level::Warn, &format!("no chat bar button: {}", err.name())),
   }
}

struct MockText;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Adds a chat bar button that sEnDs YoUr MeSsAgEs LiKe ThIs",
   version: "1.0.0",
   author: "saucertru",
)]
impl Plugin for MockText {
   async fn init() -> Result<(), String> {
      SEND.set(Some(hook_send(0)));
      if Options::load().show_button {
         show_button();
      }
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      if !ON.get() {
         return Verdict::Keep;
      }
      let mocked = mock(&text);
      if mocked == text {
         Verdict::Keep
      } else {
         Verdict::Replace(mocked)
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      if options.show_button {
         if BUTTON.with_borrow(Option::is_none) {
            show_button();
         }
      } else {
         // Without the button there is no way to turn it back off.
         ON.set(false);
         drop(BUTTON.take());
      }
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if !matches!(event, Event::Press) {
         return;
      }
      ON.set(!ON.get());
      BUTTON.with_borrow(|button| {
         if let Some((node, _)) = button {
            let _ = node.update(&look(ON.get()));
         }
      });
   }
}
