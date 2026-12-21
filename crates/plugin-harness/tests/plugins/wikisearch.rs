use phoenix_runtime::CommandOutcome;
use plugin_harness::scenario;
use serde_json::json;

scenario!(shows_a_summary_only_to_you, |app| {
   app.web(
      "https://en.wikipedia.org/w/api.php?action=query&list=search&srlimit=1&format=json&srsearch=rust%20language",
      200,
      &json!({"query": {"search": [{"title": "Rust (programming language)"}]}}),
   );
   app.web(
      "https://en.wikipedia.org/api/rest_v1/page/summary/Rust_%28programming_language%29",
      200,
      &json!({"extract": "Rust is a general-purpose programming language."}),
   );
   assert_eq!(app.command("wiki", "rust language"), CommandOutcome::Nothing);
   assert_eq!(app.toasts(), [
      "**Rust (programming language)**\nRust is a general-purpose programming language.\n<https://en.wikipedia.org/wiki/Rust_%28programming_language%29>"
   ]);
});
