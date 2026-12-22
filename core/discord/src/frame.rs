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
   fn reads_what_is_no_event() {
      let frame = read(r#"{"t":null,"s":null,"op":11,"d":null}"#).unwrap();
      assert_eq!((frame.op, frame.t.is_none(), frame.d.is_none()), (11, true, true));
      assert!(read("{").is_none());
      assert!(text(&[]).is_none());
   }
}
