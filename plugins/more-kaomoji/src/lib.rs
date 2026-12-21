//! After Vencord's MoreKaomoji by JacobTm: slash commands that send a kaomoji,
//! with anything typed after it sent first, like Discord's own /shrug.

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   log,
   types::Place,
};

const KAOMOJI: &[(&str, &str, &str)] = &[
   ("dissatisfaction", "> ﹏ <", "Sends > ﹏ <"),
   ("smug", "ಠ_ಠ", "Sends ಠ_ಠ"),
   ("happy", "ヽ(´▽`)/", "Sends ヽ(´▽`)/"),
   ("crying", "ಥ_ಥ", "Sends ಥ_ಥ"),
   ("angry", "ヽ(｀Д´)ﾉ", "Sends ヽ(｀Д´)ﾉ"),
   ("anger", "ヽ(＃`Д´)ﾉ", "Sends ヽ(＃`Д´)ﾉ"),
   ("joy", "<( ￣︶￣)>", "Sends <( ￣︶￣)>"),
   ("blush", "૮ ˶ᵔ ᵕ ᵔ˶ ა", "Sends ૮ ˶ᵔ ᵕ ᵔ˶ ა"),
   ("confused", "(•ิ_•ิ)?", "Sends (•ิ_•ิ)?"),
   ("sleeping", "(ᴗ_ᴗ)", "Sends (ᴗ_ᴗ)"),
   ("laughing", "o(≧▽≦)o", "Sends o(≧▽≦)o"),
   ("lenny", "( ͡° ͜ʖ ͡°)", "Sends ( ͡° ͜ʖ ͡°)"),
   ("flip", "(╯°□°)╯︵ ┻━┻", "Flips a table"),
   ("unflip", "┬─┬ノ( º _ ºノ)", "Puts the table back"),
   ("disapproval", "ಠ_ಠ", "Sends ಠ_ಠ"),
   ("hug", "(づ｡◕‿‿◕｡)づ", "Sends a hug"),
   ("wave", "( ´ ▽ ` )ﾉ", "Waves"),
   ("bear", "ʕ•ᴥ•ʔ", "Sends a bear"),
   ("cat", "(=^･ω･^=)", "Sends a cat"),
   ("sparkles", "(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧", "Sends sparkles"),
];

/// What `/name args` sends: the words, then the kaomoji.
fn line(face: &str, args: &str) -> String {
   match args.trim() {
      "" => face.to_owned(),
      words => format!("{words} {face}"),
   }
}

thread_local! {
   static HELD: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

struct MoreKaomoji;

#[sunbird_sdk::plugin(
   grants: [],
   description: "Adds slash commands like /lenny and /flip that send a kaomoji",
   version: "1.0.0",
   author: "saucertru, after Vencord's MoreKaomoji by JacobTm",
)]
impl Plugin for MoreKaomoji {
   async fn init() -> Result<(), String> {
      let mut held = Vec::new();
      for (tag, (name, _, about)) in (0..).zip(KAOMOJI) {
         match register(tag, name, about, None) {
            Ok(command) => held.push(command),
            // Another plugin or Discord has it; the rest still work.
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
      KAOMOJI
         .get(tag as usize)
         .map_or(Outcome::None, |(_, face, _)| Outcome::Send(line(face, &args)))
   }
}
