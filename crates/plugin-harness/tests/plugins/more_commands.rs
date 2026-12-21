use phoenix_runtime::CommandOutcome;
use plugin_harness::scenario;

fn sent(outcome: CommandOutcome) -> String {
   match outcome {
      CommandOutcome::Send(text) => text,
      CommandOutcome::Nothing => panic!("nothing was sent"),
   }
}

scenario!(flips_rolls_and_chooses, |app| {
   let coin = sent(app.command("coinflip", ""));
   assert!(coin == "🪙 Heads" || coin == "🪙 Tails", "{coin}");

   let roll = sent(app.command("roll", "3d6"));
   let total: u64 = roll.trim_start_matches("🎲 ").split(' ').next().unwrap().parse().unwrap();
   assert!((3..=18).contains(&total), "{roll}");
   assert!(roll.contains("(3d6: "), "{roll}");

   let pick = sent(app.command("choose", "pizza, tacos"));
   assert!(pick == "I choose **pizza**" || pick == "I choose **tacos**", "{pick}");
});

scenario!(changes_text, |app| {
   assert_eq!(sent(app.command("reverse", "abc")), "cba");
   assert_eq!(sent(app.command("upper", "hi there")), "HI THERE");
   assert_eq!(sent(app.command("clap", "this is it")), "this 👏 is 👏 it");
   assert_eq!(sent(app.command("spoilers", "a b")), "||a|| ||b||");
});

scenario!(explains_a_bad_roll_only_to_you, |app| {
   assert_eq!(app.command("roll", "0d0"), CommandOutcome::Nothing);
   assert_eq!(app.toasts(), ["Try /roll 2d6: up to 100 dice of 2 to 1000 sides"]);
});
