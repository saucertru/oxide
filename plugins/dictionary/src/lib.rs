//! After Vencord's Dictionary by Ven: /define shows you what an English word
//! means, from the Free Dictionary API.

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
};

fn encode(text: &str) -> String {
   text.bytes()
      .map(|byte| match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            (byte as char).to_string()
         },
         other => format!("%{other:02X}"),
      })
      .collect()
}

/// Up to three meanings, each with its first two definitions.
fn describe(word: &str, entries: &Value) -> Option<String> {
   let entry = entries.items().into_iter().next()?;
   let mut lines = vec![format!("**{word}**")];
   if let Some(sound) = entry.get("phonetic").and_then(|sound| sound.text()) {
      lines[0].push_str(&format!(" {sound}"));
   }
   for meaning in entry.get("meanings")?.items().into_iter().take(3) {
      let part = meaning.get("partOfSpeech").and_then(|part| part.text()).unwrap_or_default();
      lines.push(format!("*{part}*"));
      let definitions = meaning.get("definitions").map(|list| list.items()).unwrap_or_default();
      for (at, definition) in definitions.iter().take(2).enumerate() {
         if let Some(text) = definition.get("definition").and_then(|text| text.text()) {
            lines.push(format!("{}. {text}", at + 1));
         }
      }
   }
   (lines.len() > 1).then(|| lines.join("\n"))
}

async fn define(word: &str) -> String {
   let request = Request {
      method: Method::Get,
      url: format!("https://api.dictionaryapi.dev/api/v2/entries/en/{}", encode(word)),
      headers: vec![],
      body: None,
   };
   match fetch(request).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&String::from_utf8_lossy(&response.body))
            .and_then(|entries| describe(word, &entries))
            .unwrap_or_else(|| format!("No definition for “{word}”"))
      },
      Ok(response) if response.status == 404 => format!("No definition for “{word}”"),
      _ => "Couldn't reach the dictionary".to_owned(),
   }
}

thread_local! {
   static HELD: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct Dictionary;

#[sunbird_sdk::plugin(
   grants: [http],
   description: "Adds /define, which shows you what an English word means",
   version: "1.0.0",
   author: "saucertru, after Vencord's Dictionary by Ven",
)]
impl Plugin for Dictionary {
   async fn init() -> Result<(), String> {
      HELD.set(Some(
         register(0, "define", "Shows what an English word means", None)
            .map_err(|_| "/define is taken")?,
      ));
      Ok(())
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let word = args.trim().to_lowercase();
      if word.is_empty() {
         return Outcome::Reply("Type a word after /define".into());
      }
      Outcome::Reply(define(&word).await)
   }
}
