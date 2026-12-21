use plugin_harness::{
   Api,
   Message,
   Method,
   scenario,
};
use serde_json::json;

scenario!(adds_the_emoji_to_a_server_you_manage, |app| {
   app.reply_with(
      Api::Other { method: Method::Get, path: "/users/@me/guilds".to_owned() },
      200,
      &json!([
         {"id": "10", "name": "Not mine", "owner": false, "permissions": "0"},
         {"id": "11", "name": "Saucer Games", "owner": false, "permissions": (1u64 << 30).to_string()}
      ]),
   );
   app.web("https://cdn.discordapp.com/emojis/123.png?size=128", 200, &"png");
   app.reply_with(Api::Other { method: Method::Post, path: "/guilds/11/emojis".to_owned() }, 201, &json!({}));
   app.pick(0);
   app.action().press(&Message::new(1).saying("<:pog:123>"));
   assert!(app.requests().iter().any(|request| matches!(
      request,
      Api::Other { method: Method::Post, path } if path == "/guilds/11/emojis"
   )));
   assert_eq!(app.toasts(), ["Added :pog: to Saucer Games"]);
});
