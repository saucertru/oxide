use plugin_harness::{
   Event,
   scenario,
};

scenario!(takes_the_spammer_flag_off, |app| {
   let left = app
      .receive_raw(
         Event::MessageCreate,
         r#"{"id":"1","channel_id":"2","content":"hi","author":{"id":"3","username":"x","public_flags":1048577}}"#,
      )
      .expect("the message goes on to Discord");
   let left: serde_json::Value = serde_json::from_str(&left).unwrap();
   assert_eq!(left["author"]["public_flags"], 1);
});
