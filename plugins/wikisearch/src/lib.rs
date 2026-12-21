//! After Vencord's Wikisearch by Samwich: /wiki looks something up on Wikipedia
//! and shows you its summary and link, only to you.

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

/// `text` made safe inside a URL query or path.
fn encode(text: &str) -> String {
   text.bytes()
      .map(|byte| match byte {
         b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
            (byte as char).to_string()
         },
         b' ' => "_".to_owned(),
         other => format!("%{other:02X}"),
      })
      .collect()
}

async fn json(url: String) -> Option<Value> {
   let request = Request {
      method: Method::Get,
      url,
      headers: vec![("User-Agent".to_owned(), "Rustcordia-Wikisearch/1.0".to_owned())],
      body: None,
   };
   let response = fetch(request).await.ok().filter(|response| response.status == 200)?;
   Value::parse(&String::from_utf8_lossy(&response.body))
}

/// At most `most` characters of `text`, cut at a sentence or word with "…".
fn shorten(text: &str, most: usize) -> String {
   if text.chars().count() <= most {
      return text.to_owned();
   }
   let cut: String = text.chars().take(most).collect();
   let end = cut.rfind(". ").map(|at| at + 1).or_else(|| cut.rfind(' ')).unwrap_or(cut.len());
   format!("{}…", cut[..end].trim_end())
}

async fn look_up(query: &str) -> String {
   let search = format!(
      "https://en.wikipedia.org/w/api.php?action=query&list=search&srlimit=1&format=json&srsearch={}",
      encode(query).replace('_', "%20")
   );
   let Some(found) = json(search).await else {
      return "Couldn't reach Wikipedia".into();
   };
   let title = found
      .get("query")
      .and_then(|query| query.get("search"))
      .and_then(|hits| hits.items().into_iter().next())
      .and_then(|hit| hit.get("title")?.text());
   let Some(title) = title else {
      return format!("Wikipedia has nothing for “{query}”");
   };
   let page = format!("https://en.wikipedia.org/wiki/{}", encode(&title));
   let summary = json(format!("https://en.wikipedia.org/api/rest_v1/page/summary/{}", encode(&title)))
      .await
      .and_then(|summary| summary.get("extract")?.text())
      .unwrap_or_default();
   format!("**{title}**\n{}\n<{page}>", shorten(&summary, 400))
}

thread_local! {
   static HELD: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct Wikisearch;

#[sunbird_sdk::plugin(
   grants: [http],
   description: "Adds /wiki, which shows you a Wikipedia summary",
   version: "1.0.0",
   author: "saucertru, after Vencord's Wikisearch by Samwich",
)]
impl Plugin for Wikisearch {
   async fn init() -> Result<(), String> {
      let command = register(0, "wiki", "Looks something up on Wikipedia", None)
         .map_err(|_| "/wiki is taken")?;
      HELD.set(Some(command));
      Ok(())
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let query = args.trim();
      if query.is_empty() {
         return Outcome::Reply("Type what to look up, like /wiki rust language".into());
      }
      Outcome::Reply(look_up(query).await)
   }
}
