//! After Vencord's VoiceDownload by puv: a message menu row that downloads a
//! voice message, or any other audio file, through the browser.

use std::cell::RefCell;

use sunbird::plugin::{
   entities::{
      Message,
      MessageFlags,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      open_url,
      toast,
   },
};

/// The link of the message's first audio file.
fn audio(message: &Message) -> Option<String> {
   let voice = message.flags().contains(MessageFlags::IS_VOICE_MESSAGE);
   message.attachments().into_iter().find_map(|file| {
      let kind = file.content_type().unwrap_or_default();
      let named = file.filename().unwrap_or_default().to_lowercase();
      let sound = kind.starts_with("audio/")
         || [".ogg", ".mp3", ".wav", ".m4a", ".flac", ".opus"].iter().any(|end| named.ends_with(end));
      (voice || sound).then(|| file.url()).flatten()
   })
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct VoiceDownload;

#[sunbird_sdk::plugin(
   grants: [],
   description: "Adds Download audio to the menu on voice messages and audio files",
   version: "1.0.0",
   author: "saucertru, after Vencord's VoiceDownload by puv",
)]
impl Plugin for VoiceDownload {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Download audio".to_owned(),
            icon:   Some(Icon::Mana("BrowserLink".to_owned())),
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
      audio(message).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      if let Some(url) = audio(message) {
         if open_url(&url).is_err() {
            toast("Couldn't open the file");
         }
      }
   }
}
