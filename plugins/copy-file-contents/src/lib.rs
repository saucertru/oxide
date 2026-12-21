//! After Vencord's CopyFileContents by Obsidian: copies the text of a text file
//! someone sent, like a log or a script, without downloading it.

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   http::{
      Method,
      Request,
      fetch,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
      toast,
   },
};

const TEXT_ENDINGS: &[&str] = &[
   "txt", "log", "md", "json", "toml", "yaml", "yml", "xml", "csv", "ini", "cfg", "conf", "rs",
   "py", "js", "ts", "jsx", "tsx", "java", "kt", "c", "h", "cpp", "hpp", "cs", "go", "rb", "php",
   "lua", "sh", "bat", "ps1", "html", "css", "scss", "sql", "diff", "patch", "properties",
];

/// Bigger files are left to the browser.
const MOST: usize = 2 * 1024 * 1024;

fn text_file(message: &Message) -> Option<String> {
   message.attachments().into_iter().find_map(|file| {
      let kind = file.content_type().unwrap_or_default();
      let name = file.filename().unwrap_or_default().to_lowercase();
      let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_owned()).unwrap_or_default();
      (kind.starts_with("text/") || TEXT_ENDINGS.contains(&ending.as_str()))
         .then(|| file.url())
         .flatten()
   })
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct CopyFileContents;

#[sunbird_sdk::plugin(
   grants: [http],
   description: "Copies the text inside a text file someone sent",
   version: "1.0.0",
   author: "saucertru, after Vencord's CopyFileContents by Obsidian",
)]
impl Plugin for CopyFileContents {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Copy file contents".to_owned(),
            icon:   Some(Icon::Mana("AngleBrackets".to_owned())),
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
      text_file(message).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let Some(url) = text_file(message) else { return };
      let request = Request {
         method: Method::Get,
         url,
         headers: vec![],
         body: None,
      };
      let body = match fetch(request).await {
         Ok(response) if response.status == 200 => response.body,
         _ => return toast("Couldn't get the file"),
      };
      if body.len() > MOST {
         return toast("That file is over 2 MB; download it instead");
      }
      match String::from_utf8(body) {
         Ok(text) => {
            copy(&text);
            toast("File contents copied");
         },
         Err(_) => toast("That file isn't text"),
      }
   }
}
