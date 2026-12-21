//! Small slash commands Vencord users like to have: /coinflip, /roll, /choose,
//! /reverse, /upper, /lower, /spoilers and /clap.

use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   host,
   log,
   types::Place,
};

thread_local! {
   static HELD: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
   static SEED: Cell<u64> = const { Cell::new(0) };
}

/// A number below `below`, from a xorshift seeded by the clock.
fn random(below: u64) -> u64 {
   SEED.with(|seed| {
      let mut x = seed.get();
      if x == 0 {
         x = host::now() | 1;
      }
      x ^= x << 13;
      x ^= x >> 7;
      x ^= x << 17;
      seed.set(x);
      x % below.max(1)
   })
}

const COMMANDS: &[(&str, &str)] = &[
   ("coinflip", "Flips a coin"),
   ("roll", "Rolls dice, like /roll 2d6 (one six-sided die by default)"),
   ("choose", "Picks one of the things you list, split by commas"),
   ("reverse", "Sends your text backwards"),
   ("upper", "Sends your text in capitals"),
   ("lower", "Sends your text in small letters"),
   ("spoilers", "Hides each word of your text behind its own spoiler"),
   ("clap", "Puts 👏 between your words"),
];

/// `NdM`, `dM` or `N`, as counts and sides, at most 100 dice of 1000 sides.
fn dice(spec: &str) -> Option<(u64, u64)> {
   let spec = spec.trim().to_lowercase();
   if spec.is_empty() {
      return Some((1, 6));
   }
   let (count, sides) = match spec.split_once('d') {
      Some((count, sides)) => {
         (if count.is_empty() { 1 } else { count.parse().ok()? }, sides.parse().ok()?)
      },
      None => (1, spec.parse().ok()?),
   };
   ((1..=100).contains(&count) && (2..=1000).contains(&sides)).then_some((count, sides))
}

fn run(name: &str, args: &str) -> Outcome {
   let args = args.trim();
   let send = |text: String| Outcome::Send(text);
   match name {
      "coinflip" => send(if random(2) == 0 { "🪙 Heads" } else { "🪙 Tails" }.to_owned()),
      "roll" => {
         let Some((count, sides)) = dice(args) else {
            return Outcome::Reply("Try /roll 2d6: up to 100 dice of 2 to 1000 sides".into());
         };
         let rolls: Vec<u64> = (0..count).map(|_| random(sides) + 1).collect();
         let total: u64 = rolls.iter().sum();
         send(if count == 1 {
            format!("🎲 {total} (d{sides})")
         } else {
            let shown: Vec<String> = rolls.iter().map(u64::to_string).collect();
            format!("🎲 {total} ({count}d{sides}: {})", shown.join(" + "))
         })
      },
      "choose" => {
         let options: Vec<&str> =
            args.split(',').map(str::trim).filter(|option| !option.is_empty()).collect();
         if options.len() < 2 {
            return Outcome::Reply("List at least two things, like /choose pizza, tacos".into());
         }
         let pick = options[random(options.len() as u64) as usize];
         send(format!("I choose **{pick}**"))
      },
      _ if args.is_empty() => Outcome::Reply(format!("Type something after /{name}")),
      "reverse" => send(args.chars().rev().collect()),
      "upper" => send(args.to_uppercase()),
      "lower" => send(args.to_lowercase()),
      "spoilers" => {
         send(args.split_whitespace().map(|word| format!("||{word}||")).collect::<Vec<_>>().join(" "))
      },
      "clap" => send(args.split_whitespace().collect::<Vec<_>>().join(" 👏 ")),
      _ => Outcome::None,
   }
}

struct MoreCommands;

#[sunbird_sdk::plugin(
   grants: [],
   description: "Adds /coinflip, /roll, /choose, /reverse, /upper, /lower, /spoilers and /clap",
   version: "1.0.0",
   author: "saucertru",
)]
impl Plugin for MoreCommands {
   async fn init() -> Result<(), String> {
      let mut held = Vec::new();
      for (tag, (name, about)) in (0..).zip(COMMANDS) {
         match register(tag, name, about, None) {
            Ok(command) => held.push(command),
            Err(_) => log::write(log::Level::Warn, &format!("/{name} is taken")),
         }
      }
      if held.is_empty() {
         return Err("Commands are not available here".into());
      }
      HELD.set(held);
      Ok(())
   }

   async fn command(tag: u32, args: String, _place: Place) -> Outcome {
      COMMANDS.get(tag as usize).map_or(Outcome::None, |(name, _)| run(name, &args))
   }
}
