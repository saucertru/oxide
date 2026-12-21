use plugin_harness::scenario;

scenario!(takes_the_shared_indent_off_a_code_block, |app| {
   let sent = app.send("look:\n```rs\n    fn main() {\n        go();\n    }\n```");
   assert_eq!(sent.as_deref(), Some("look:\n```rs\nfn main() {\n    go();\n}\n```"));
});

scenario!(leaves_text_outside_code_blocks, |app| {
   assert_eq!(app.send("   indented chat").as_deref(), Some("   indented chat"));
   assert_eq!(app.send("``` inline ```").as_deref(), Some("``` inline ```"));
});
