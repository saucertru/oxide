//! After Vencord's ReplyTimestamp by Kyuuhachi: under a reply, when the message
//! it answers was sent, in your own time zone.

use std::cell::RefCell;

use sunbird::plugin::{
   stores::drawn_message,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year - era * 400;
   let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Unix seconds of a Discord timestamp like `2024-06-15T12:34:56.789000+00:00`.
pub fn seconds(stamp: &str) -> Option<i64> {
   let number = |range: std::ops::Range<usize>| stamp.get(range)?.parse::<i64>().ok();
   let days = days_from_civil(number(0..4)?, number(5..7)?, number(8..10)?);
   let mut at = days * 86_400 + number(11..13)? * 3600 + number(14..16)? * 60 + number(17..19)?;
   // An offset other than UTC, which Discord doesn't send today.
   if let Some(sign_at) = stamp.get(19..).and_then(|tail| tail.rfind(['+', '-'])).map(|at| at + 19) {
      let sign = if stamp.as_bytes()[sign_at] == b'-' { -1 } else { 1 };
      let hours = number(sign_at + 1..sign_at + 3).unwrap_or(0);
      let minutes = number(sign_at + 4..sign_at + 6).unwrap_or(0);
      at -= sign * (hours * 3600 + minutes * 60);
   }
   Some(at)
}

fn line(id: u64) -> Option<String> {
   let message = drawn_message(id)?;
   message.reply_to()?;
   let answered = message.referenced()?;
   let stamp = answered.json().get("timestamp")?.text()?;
   Some(format!("↪ replying to a message from <t:{}:f>", seconds(&stamp)?))
}

thread_local! {
   static HELD: RefCell<Option<Decorator>> = const { RefCell::new(None) };
}

struct ReplyTimestamp;

#[sunbird_sdk::plugin(
   grants: [gateway],
   description: "Shows under a reply when the message it answers was sent",
   version: "1.0.0",
   author: "saucertru, after Vencord's ReplyTimestamp by Kyuuhachi",
)]
impl Plugin for ReplyTimestamp {
   async fn init() -> Result<(), String> {
      HELD.set(Some(
         decorate(0, Decoration::MessageContentMarkup.name(), 0).map_err(|err| err.name())?,
      ));
      Ok(())
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      Some(Rendered {
         pieces: vec![Piece { text: line(id)?, color: Some(0xFF94_9BA4), icons: Vec::new() }],
         tint:   None,
      })
   }
}
