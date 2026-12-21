use phoenix_runtime::CommandOutcome;
use plugin_harness::scenario;
use serde_json::json;

scenario!(defines_a_word_only_to_you, |app| {
   app.web(
      "https://api.dictionaryapi.dev/api/v2/entries/en/saucer",
      200,
      &json!([{"word": "saucer", "phonetic": "/ˈsɔːsə/", "meanings": [
         {"partOfSpeech": "noun", "definitions": [
            {"definition": "A small dish for a cup."},
            {"definition": "A flying saucer."},
            {"definition": "not shown"}
         ]}
      ]}]),
   );
   assert_eq!(app.command("define", "Saucer"), CommandOutcome::Nothing);
   assert_eq!(app.toasts(), ["**saucer** /ˈsɔːsə/\n*noun*\n1. A small dish for a cup.\n2. A flying saucer."]);
});
