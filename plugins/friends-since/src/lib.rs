//! After Vencord's FriendsSince by Elvyra: right click a friend to see the day
//! you became friends and how long ago that was.

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   host,
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      toast,
   },
};

const MONTHS: [&str; 12] = [
   "January", "February", "March", "April", "May", "June", "July", "August", "September",
   "October", "November", "December",
];

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year - era * 400;
   let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// The date of an ISO 8601 stamp like `2021-03-04T12:34:56.789+00:00`.
fn date(stamp: &str) -> Option<(i64, i64, i64)> {
   let mut parts = stamp.get(..10)?.split('-');
   let year = parts.next()?.parse().ok()?;
   let month = parts.next()?.parse().ok()?;
   let day = parts.next()?.parse().ok()?;
   ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some((year, month, day))
}

/// "4 March 2021, 3 years and 2 months ago".
fn describe(stamp: &str, now_ms: u64) -> Option<String> {
   let (year, month, day) = date(stamp)?;
   let today = i64::try_from(now_ms / 86_400_000).ok()?;
   let days = today - days_from_civil(year, month, day);
   let name = MONTHS[usize::try_from(month - 1).ok()?];
   let ago = match days {
      ..=0 => "today".to_owned(),
      1 => "yesterday".to_owned(),
      2..=30 => format!("{days} days ago"),
      _ => {
         let months = days * 12 / 365;
         let (years, months) = (months / 12, months % 12);
         let plural = |n: i64, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
         match (years, months) {
            (0, months) => format!("{} ago", plural(months.max(1), "month")),
            (years, 0) => format!("{} ago", plural(years, "year")),
            (years, months) => {
               format!("{} and {} ago", plural(years, "year"), plural(months, "month"))
            },
         }
      },
   };
   Some(format!("{day} {name} {year}, {ago}"))
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The friendship with `user`: their name and when it started.
async fn friendship(user: u64) -> Result<(String, String), &'static str> {
   let response = get("/users/@me/relationships".to_owned())
      .await
      .map_err(|_| "Couldn't reach Discord")?;
   let list = (response.status == 200)
      .then(|| Value::parse(&response.body))
      .flatten()
      .ok_or("Discord didn't answer")?;
   let found = list
      .items()
      .into_iter()
      .find(|row| row.get("id").as_ref().and_then(id_of) == Some(user))
      .ok_or("You aren't friends")?;
   if found.get("type").and_then(|kind| kind.unsigned()) != Some(1) {
      return Err("You aren't friends");
   }
   let since = found.get("since").and_then(|since| since.text()).ok_or("Discord didn't say")?;
   let name = found
      .get("user")
      .and_then(|person| {
         person
            .get("global_name")
            .and_then(|name| name.text())
            .or_else(|| person.get("username")?.text())
      })
      .unwrap_or_else(|| "them".to_owned());
   Ok((name, since))
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct FriendsSince;

#[sunbird_sdk::plugin(
   grants: [discord_read],
   description: "Shows when you became friends with someone, from the menu on them",
   version: "1.0.0",
   author: "saucertru, after Vencord's FriendsSince by Elvyra",
)]
impl Plugin for FriendsSince {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Friends since".to_owned(),
            icon:   Some(Icon::Mana("Id".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![],
      };
      HELD.set(Some(add_menu_action(0, MenuTarget::User, &row).map_err(|err| err.name())?));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match friendship(id).await {
         Ok((name, since)) => {
            let when = describe(&since, host::now()).unwrap_or(since);
            let text = format!("You and {name} have been friends since {when}.");
            choose(Some("Friends since".to_owned()), Some(text), vec![]).await;
         },
         Err(why) => toast(why),
      }
   }
}

