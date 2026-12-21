use phoenix_runtime::CommandOutcome;
use plugin_harness::scenario;

scenario!(sends_the_kaomoji_after_your_words, |app| {
   assert_eq!(app.command("flip", ""), CommandOutcome::Send("(╯°□°)╯︵ ┻━┻".to_owned()));
   assert_eq!(app.command("lenny", "sure"), CommandOutcome::Send("sure ( ͡° ͜ʖ ͡°)".to_owned()));
});
