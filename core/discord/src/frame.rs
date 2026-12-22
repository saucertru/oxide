//! One message from Discord's gateway.

use std::borrow::Cow;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::etf;

/// A message's outer fields. Its data stays unread text: READY is megabytes, and
/// most messages interest nobody.
#[derive(Debug, Deserialize)]
pub struct Frame<'a> {
   pub op: u8,
   /// The event's name, as `MESSAGE_CREATE`, when it is an event.
   #[serde(borrow, default)]
   pub t:  Option<Cow<'a, str>>,
   #[serde(borrow, default)]
   pub d:  Option<&'a RawValue>,
}

/// `message` as JSON, whichever format it arrived in, or `None` when it is
/// neither.
#[must_use]
pub fn text(message: &[u8]) -> Option<Cow<'_, str>> {
   match message.first()? {
      &etf::VERSION => etf::to_json(message).map(Cow::Owned),
      _ => std::str::from_utf8(message).ok().map(Cow::Borrowed),
   }
}

/// `message` with another name for its event, or other data, in the format it
/// arrived in. What isn't changed stays as it was, byte for byte.
#[must_use]
pub fn change(message: &[u8], name: Option<&str>, data: Option<&str>) -> Option<Vec<u8>> {
   let text = text(message)?;
   let frame = read(&text)?;
   if message.first() == Some(&etf::VERSION) {
      let mut whole: serde_json::Value = serde_json::from_str(&text).ok()?;
      if let Some(name) = name {
         whole["t"] = name.into();
      }
      if let Some(data) = data {
         whole["d"] = serde_json::from_str(data).ok()?;
      }
      return etf::change(message, &whole);
   }
   // Where in the message the parts are, from the back so the others stay put.
   let at = |part: &str| {
      let start = part.as_ptr() as usize - text.as_ptr() as usize;
      start..start + part.len()
   };
   let raw: Raw<'_> = serde_json::from_str(&text).ok()?;
   let mut parts = Vec::new();
   if let Some(data) = data {
      parts.push((at(frame.d?.get()), data.to_owned()));
   }
   if let Some(name) = name {
      parts.push((at(raw.t?.get()), serde_json::to_string(name).ok()?));
   }
   parts.sort_by_key(|(place, _)| std::cmp::Reverse(place.start));
   let mut changed = text.into_owned();
   for (place, new) in parts {
      changed.replace_range(place, &new);
   }
   Some(changed.into_bytes())
}

/// An event of our own making, in the format `like` starts as. It has no number,
/// so Discord's count of what it has received stays right.
#[must_use]
pub fn event(like: &[u8], name: &str, data: &str) -> Option<Vec<u8>> {
   let data: &RawValue = serde_json::from_str(data).ok()?;
   if like.first() == Some(&etf::VERSION) {
      let data: serde_json::Value = serde_json::from_str(data.get()).ok()?;
      return etf::write(&serde_json::json!({ "t": name, "s": null, "op": 0, "d": data }));
   }
   Some(format!(r#"{{"t":{},"s":null,"op":0,"d":{}}}"#, serde_json::to_string(name).ok()?, data.get()).into_bytes())
}

/// The event's name as it is written, with its quotes.
#[derive(Deserialize)]
struct Raw<'a> {
   #[serde(borrow, default)]
   t: Option<&'a RawValue>,
}

/// Reads the outer fields of a message's JSON.
#[must_use]
pub fn read(text: &str) -> Option<Frame<'_>> {
   serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_an_event() {
      let text = text(br#"{"t":"MESSAGE_CREATE","s":4,"op":0,"d":{"content":"a \"t\":\"READY\" b"}}"#).unwrap();
      let frame = read(&text).unwrap();
      assert_eq!((frame.op, frame.t.as_deref()), (0, Some("MESSAGE_CREATE")));
      assert_eq!(frame.d.unwrap().get(), r#"{"content":"a \"t\":\"READY\" b"}"#);
   }

   #[test]
   fn changes_only_what_is_new() {
      let message = br#"{"t":"MESSAGE_CREATE","s":4,"op":0,"d":{"id":"5" , "n":1.0}}"#;
      let changed = |name, data| String::from_utf8(change(message, name, data).unwrap()).unwrap();
      assert_eq!(changed(None, Some("{}")), r#"{"t":"MESSAGE_CREATE","s":4,"op":0,"d":{}}"#);
      assert_eq!(changed(Some("X"), None), r#"{"t":"X","s":4,"op":0,"d":{"id":"5" , "n":1.0}}"#);
      assert_eq!(changed(Some("NOTHING_AT_ALL"), Some("[1]")), r#"{"t":"NOTHING_AT_ALL","s":4,"op":0,"d":[1]}"#);
      assert!(change(br#"{"op":11}"#, None, Some("1")).is_none());
   }

   #[test]
   fn makes_events_in_both_formats() {
      let made = event(b"{", "X", r#"{"id":175928847299117063}"#).unwrap();
      assert_eq!(made, br#"{"t":"X","s":null,"op":0,"d":{"id":175928847299117063}}"#);
      let made = event(&[etf::VERSION], "X", r#"{"id":"5"}"#).unwrap();
      assert_eq!(text(&made).unwrap(), r#"{"t":"X","s":null,"op":0,"d":{"id":"5"}}"#);
      assert!(event(b"{", "X", "{").is_none());
   }

   #[test]
   fn reads_what_is_no_event() {
      let frame = read(r#"{"t":null,"s":null,"op":11,"d":null}"#).unwrap();
      assert_eq!((frame.op, frame.t.is_none(), frame.d.is_none()), (11, true, true));
      assert!(read("{").is_none());
      assert!(text(&[]).is_none());
   }
}
