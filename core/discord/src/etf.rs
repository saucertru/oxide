//! Erlang's external term format, which Discord's gateway can speak instead of
//! JSON, turned into the JSON the gateway would have sent.

use std::fmt::Write;

use serde_json::Value;

/// The byte every message in this format starts with.
pub const VERSION: u8 = 0x83;

/// Deeper than anything Discord sends, and shallow enough for any stack.
const DEEPEST: usize = 128;

/// The largest whole number JSON readers keep exact. Discord's JSON has
/// anything larger, meaning IDs, as text.
const EXACT: u128 = 1 << 53;

/// `None` when `message` isn't one whole term, or has one Discord never sends.
#[must_use]
pub fn to_json(message: &[u8]) -> Option<String> {
   let [VERSION, rest @ ..] = message else { return None };
   let mut reader = Reader { rest, out: String::with_capacity(message.len() * 5 / 4) };
   reader.term(DEEPEST)?;
   reader.rest.is_empty().then_some(reader.out)
}

struct Reader<'a> {
   rest: &'a [u8],
   out:  String,
}

impl<'a> Reader<'a> {
   fn take(&mut self, count: usize) -> Option<&'a [u8]> {
      let (taken, rest) = self.rest.split_at_checked(count)?;
      self.rest = rest;
      Some(taken)
   }

   /// A big-endian number of `N` bytes.
   fn number<const N: usize>(&mut self) -> Option<usize> {
      Some(self.take(N)?.iter().fold(0, |number, &byte| number << 8 | usize::from(byte)))
   }

   fn term(&mut self, depth: usize) -> Option<()> {
      let depth = depth.checked_sub(1)?;
      match self.number::<1>()? {
         // Small and plain integers.
         97 => {
            let number = self.number::<1>()?;
            write!(self.out, "{number}").ok()
         },
         98 => {
            let number = i32::from_be_bytes(self.take(4)?.try_into().ok()?);
            write!(self.out, "{number}").ok()
         },
         // Big integers: a length, a sign, then the lowest byte first.
         110 => {
            let len = self.number::<1>()?;
            let negative = self.number::<1>()? != 0;
            let bytes = self.take(len).filter(|_| len <= 16)?;
            let number = bytes.iter().rev().fold(0_u128, |number, &byte| number << 8 | u128::from(byte));
            let sign = if negative { "-" } else { "" };
            if number > EXACT { write!(self.out, "\"{sign}{number}\"") } else { write!(self.out, "{sign}{number}") }.ok()
         },
         // A 64-bit float, and the old one written out in 31 characters.
         70 => {
            let number = f64::from_be_bytes(self.take(8)?.try_into().ok()?);
            self.float(number)
         },
         99 => {
            let text = std::str::from_utf8(self.take(31)?).ok()?;
            self.float(text.trim_end_matches('\0').trim().parse().ok()?)
         },
         // Atoms, by how long their length is.
         115 | 119 => {
            let len = self.number::<1>()?;
            self.atom(len)
         },
         100 | 118 => {
            let len = self.number::<2>()?;
            self.atom(len)
         },
         // Binaries, which hold text.
         109 => {
            let len = self.number::<4>()?;
            self.text(len)
         },
         // A list of small numbers packed as bytes.
         107 => {
            let len = self.number::<2>()?;
            let bytes = self.take(len)?;
            self.list(bytes.iter(), |reader, byte| write!(reader.out, "{byte}").ok())
         },
         // The empty list, a list with its end, and tuples.
         106 => {
            self.out.push_str("[]");
            Some(())
         },
         108 => {
            let len = self.number::<4>()?;
            self.terms(len, depth)?;
            (self.number::<1>()? == 106).then_some(())
         },
         104 => {
            let len = self.number::<1>()?;
            self.terms(len, depth)
         },
         105 => {
            let len = self.number::<4>()?;
            self.terms(len, depth)
         },
         116 => {
            let len = self.number::<4>()?;
            self.out.push('{');
            for index in 0..len {
               if index > 0 {
                  self.out.push(',');
               }
               self.key()?;
               self.out.push(':');
               self.term(depth)?;
            }
            self.out.push('}');
            Some(())
         },
         _ => None,
      }
   }

   fn terms(&mut self, len: usize, depth: usize) -> Option<()> {
      self.list(0..len, |reader, _| reader.term(depth))
   }

   fn list<T>(&mut self, items: impl Iterator<Item = T>, mut each: impl FnMut(&mut Self, T) -> Option<()>) -> Option<()> {
      self.out.push('[');
      for (index, item) in items.enumerate() {
         if index > 0 {
            self.out.push(',');
         }
         each(self, item)?;
      }
      self.out.push(']');
      Some(())
   }

   fn float(&mut self, number: f64) -> Option<()> {
      number.is_finite().then(|| write!(self.out, "{number:?}").ok()).flatten()
   }

   fn atom(&mut self, len: usize) -> Option<()> {
      let word = match self.rest.get(..len)? {
         b"nil" | b"null" => "null",
         b"true" => "true",
         b"false" => "false",
         _ => return self.text(len),
      };
      self.rest = &self.rest[len..];
      self.out.push_str(word);
      Some(())
   }

   fn text(&mut self, len: usize) -> Option<()> {
      let text = String::from_utf8_lossy(self.take(len)?);
      self.out.push_str(&serde_json::to_string(&text).ok()?);
      Some(())
   }

   /// A map's key, which JSON only has as text.
   fn key(&mut self) -> Option<()> {
      let start = self.out.len();
      // The names `nil` and `true` are text too, where they are keys.
      let tag = *self.rest.first()?;
      match tag {
         115 | 119 => {
            self.take(1)?;
            let len = self.number::<1>()?;
            self.text(len)
         },
         100 | 118 => {
            self.take(1)?;
            let len = self.number::<2>()?;
            self.text(len)
         },
         97 | 98 | 109 | 110 => {
            self.term(2)?;
            if !self.out[start..].starts_with('"') {
               self.out.insert(start, '"');
               self.out.push('"');
            }
            Some(())
         },
         _ => None,
      }
   }
}

/// `message` made to say `new`, given as [`to_json`] would write it. Every part
/// that is the same keeps its bytes, so IDs stay the numbers they were.
#[must_use]
pub fn change(message: &[u8], new: &Value) -> Option<Vec<u8>> {
   to_json(message)?;
   let mut out = Vec::with_capacity(message.len());
   out.push(VERSION);
   rewrite(&message[1..], new, &mut out)?;
   Some(out)
}

/// `new` as a whole message.
#[must_use]
pub fn write(new: &Value) -> Option<Vec<u8>> {
   let mut out = vec![VERSION];
   fresh(new, &mut out)?;
   Some(out)
}

/// Splits a term off the front of `bytes`, which are known to be sound.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
   let mut reader = Reader { rest: bytes, out: String::new() };
   reader.term(DEEPEST)?;
   Some(bytes.split_at(bytes.len() - reader.rest.len()))
}

fn value(term: &[u8]) -> Option<Value> {
   let mut reader = Reader { rest: term, out: String::new() };
   reader.term(DEEPEST)?;
   serde_json::from_str(&reader.out).ok()
}

/// The parts of a list or tuple, in order.
fn items(term: &[u8]) -> Option<Vec<&[u8]>> {
   let count = |bytes: &[u8]| bytes.iter().fold(0, |number, &byte| number << 8 | usize::from(byte));
   let (count, mut rest) = match term.first()? {
      108 | 105 => (count(term.get(1..5)?), term.get(5..)?),
      104 => (count(term.get(1..2)?), term.get(2..)?),
      _ => return None,
   };
   let mut items = Vec::new();
   for _ in 0..count {
      let (item, after) = split(rest)?;
      items.push(item);
      rest = after;
   }
   Some(items)
}

/// Writes `new` where `old` was.
fn rewrite(old: &[u8], new: &Value, out: &mut Vec<u8>) -> Option<()> {
   match new {
      Value::Object(new) if old.first() == Some(&116) => {
         out.push(116);
         out.extend(u32::try_from(new.len()).ok()?.to_be_bytes());
         let count = u32::from_be_bytes(old.get(1..5)?.try_into().ok()?);
         let mut rest = old.get(5..)?;
         let mut before = std::collections::HashMap::new();
         for _ in 0..count {
            let mut reader = Reader { rest, out: String::new() };
            reader.key()?;
            let (key, after) = rest.split_at(rest.len() - reader.rest.len());
            let (term, after) = split(after)?;
            before.insert(serde_json::from_str::<String>(&reader.out).ok()?, (key, term));
            rest = after;
         }
         for (name, new) in new {
            if let Some((key, term)) = before.get(name) {
               out.extend(*key);
               rewrite(term, new, out)?;
            } else {
               text(name, out)?;
               fresh(new, out)?;
            }
         }
         Some(())
      },
      Value::Array(new) if !new.is_empty() && items(old).is_some() => {
         let old = items(old)?;
         let values = old.iter().map(|item| value(item)).collect::<Option<Vec<_>>>()?;
         out.push(108);
         out.extend(u32::try_from(new.len()).ok()?.to_be_bytes());
         let mut next = 0;
         for (index, new) in new.iter().enumerate() {
            // The same one, further on if some before it are gone, or else the
            // one in the same place.
            if let Some(ahead) = values[next..].iter().position(|value| value == new) {
               out.extend(old[next + ahead]);
               next += ahead + 1;
            } else if let Some(old) = old.get(index) {
               rewrite(old, new, out)?;
            } else {
               fresh(new, out)?;
            }
         }
         out.push(106);
         Some(())
      },
      _ if value(old).as_ref() == Some(new) => {
         out.extend(old);
         Some(())
      },
      _ => fresh(new, out),
   }
}

fn text(text: &str, out: &mut Vec<u8>) -> Option<()> {
   out.push(109);
   out.extend(u32::try_from(text.len()).ok()?.to_be_bytes());
   out.extend(text.as_bytes());
   Some(())
}

/// Writes `new`, where nothing was before.
fn fresh(new: &Value, out: &mut Vec<u8>) -> Option<()> {
   let mut atom = |name: &str| {
      out.extend([100, 0, name.len() as u8]);
      out.extend(name.as_bytes());
   };
   match new {
      Value::Null => atom("nil"),
      Value::Bool(true) => atom("true"),
      Value::Bool(false) => atom("false"),
      Value::Number(number) => {
         let whole = number.as_i64().map(i128::from).or_else(|| number.as_u64().map(i128::from));
         if let Some(small) = whole.and_then(|whole| u8::try_from(whole).ok()) {
            out.extend([97, small]);
         } else if let Some(plain) = whole.and_then(|whole| i32::try_from(whole).ok()) {
            out.push(98);
            out.extend(plain.to_be_bytes());
         } else if let Some(whole) = whole {
            out.extend([110, 8, u8::from(whole < 0)]);
            out.extend(u64::try_from(whole.unsigned_abs()).ok()?.to_le_bytes());
         } else {
            out.push(70);
            out.extend(number.as_f64()?.to_be_bytes());
         }
      },
      Value::String(new) => text(new, out)?,
      Value::Array(new) => {
         if !new.is_empty() {
            out.push(108);
            out.extend(u32::try_from(new.len()).ok()?.to_be_bytes());
            for item in new {
               fresh(item, out)?;
            }
         }
         out.push(106);
      },
      Value::Object(new) => {
         out.push(116);
         out.extend(u32::try_from(new.len()).ok()?.to_be_bytes());
         for (name, item) in new {
            text(name, out)?;
            fresh(item, out)?;
         }
      },
   }
   Some(())
}

#[cfg(test)]
mod tests {
   use super::*;

   fn text(text: &str) -> Vec<u8> {
      [&[109], &(text.len() as u32).to_be_bytes()[..], text.as_bytes()].concat()
   }

   #[test]
   fn turns_an_event_into_json() {
      let id = 175_928_847_299_117_063_u64;
      let mut message = vec![VERSION, 116, 0, 0, 0, 3];
      message.extend([100, 0, 2]);
      message.extend(b"op");
      message.extend([97, 0, 119, 1, b't']);
      message.extend(text("READY"));
      message.extend([100, 0, 1, b'd', 116, 0, 0, 0, 4]);
      message.extend(text("id"));
      message.extend([110, 8, 0]);
      message.extend(id.to_le_bytes());
      message.extend(text("ok"));
      message.extend([100, 0, 4]);
      message.extend(b"true");
      message.extend(text("nick"));
      message.extend([115, 3]);
      message.extend(b"nil");
      message.extend(text("list"));
      message.extend([108, 0, 0, 0, 3, 98, 0xff, 0xff, 0xff, 0xff, 70]);
      message.extend(1.5_f64.to_be_bytes());
      message.extend(text("a \"quote\"\n"));
      message.push(106);
      assert_eq!(to_json(&message).unwrap(), r#"{"op":0,"t":"READY","d":{"id":"175928847299117063","ok":true,"nick":null,"list":[-1,1.5,"a \"quote\"\n"]}}"#);
      // Any part of it is refused, not guessed at.
      assert!((0..message.len()).all(|end| to_json(&message[..end]).is_none()));
   }

   #[test]
   fn refuses_nesting_without_end() {
      let mut message = vec![VERSION];
      message.extend([104, 1].repeat(10_000));
      assert!(to_json(&message).is_none());
   }

   #[test]
   fn a_change_leaves_the_rest_alone() {
      let id = 175_928_847_299_117_063_u64;
      let mut number = vec![110, 8, 0];
      number.extend(id.to_le_bytes());
      let pair = |key: &str, term: &[u8]| [&text(key)[..], term].concat();
      let map = |pairs: &[Vec<u8>]| [&[116, 0, 0, 0, pairs.len() as u8][..], &pairs.concat()].concat();
      let list = |items: &[Vec<u8>]| [&[108, 0, 0, 0, items.len() as u8][..], &items.concat(), &[106]].concat();
      let whole = |term: Vec<u8>| [&[VERSION][..], &term].concat();
      let person = |name: &str| map(&[pair("id", &number), pair("name", &text(name))]);
      let old = whole(map(&[pair("id", &number), pair("n", &[97, 5]), pair("who", &list(&[person("a"), person("b"), person("c")]))]));
      let read = |message: &[u8]| serde_json::from_str::<Value>(&to_json(message).unwrap()).unwrap();

      let same = read(&old);
      assert_eq!(change(&old, &same).unwrap(), old);

      let mut new = same.clone();
      new["who"].as_array_mut().unwrap().remove(0);
      new["who"][1]["name"] = "d".into();
      new["n"] = (-7).into();
      new["more"] = serde_json::json!([true, null, 1.5, {"a": []}, 5_000_000_000_u64]);
      let changed = change(&old, &new).unwrap();
      assert_eq!(read(&changed), new);
      // Both people left still have their ID as the number it was.
      let ids = changed.windows(number.len()).filter(|bytes| *bytes == number).count();
      assert_eq!(ids, 3);
   }
}
