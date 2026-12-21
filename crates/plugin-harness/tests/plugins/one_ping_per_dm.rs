use plugin_harness::{
   Event,
   scenario,
};

fn dm(id: u64, author: u64) -> String {
   format!(r#"{{"id":"{id}","channel_id":"50","content":"hey","flags":0,"author":{{"id":"{author}","username":"sam"}}}}"#)
}

fn silenced(left: Option<String>) -> bool {
   left.and_then(|left| serde_json::from_str::<serde_json::Value>(&left).ok())
      .and_then(|left| left["flags"].as_u64())
      .is_some_and(|flags| flags & (1 << 12) != 0)
}

scenario!(pings_once_until_read, |app| {
   assert!(!silenced(app.receive_raw(Event::MessageCreate, &dm(1, 7))));
   assert!(silenced(app.receive_raw(Event::MessageCreate, &dm(2, 7))));
   app.gateway_json(Event::MessageAck, r#"{"channel_id":"50","message_id":"2"}"#);
   assert!(!silenced(app.receive_raw(Event::MessageCreate, &dm(3, 7))));
});

scenario!(leaves_server_messages, |app| {
   let server = r#"{"id":"1","channel_id":"60","guild_id":"9","content":"x","flags":0,"author":{"id":"7"}}"#;
   assert!(!silenced(app.receive_raw(Event::MessageCreate, server)));
   assert!(!silenced(app.receive_raw(Event::MessageCreate, server)));
});
