use plugin_harness::scenario;

scenario!(adds_the_activity_to_presence_updates, |app| {
   let frame = r#"{"op":3,"d":{"status":"online","since":0,"afk":false,"activities":[{"type":4,"name":"Custom Status","state":"hi"}]}}"#;
   assert_eq!(app.gateway_out(frame), None, "nothing to add without a name");

   app.setting("name").text("Blood Bank");
   app.setting("details").text("Testing level 3");
   let sent = app.gateway_out(frame).expect("the frame changes");
   let sent: serde_json::Value = serde_json::from_str(&sent).unwrap();
   let activities = sent["d"]["activities"].as_array().unwrap();
   assert_eq!(activities.len(), 2);
   assert_eq!(activities[0]["name"], "Blood Bank");
   assert_eq!(activities[0]["type"], 0);
   assert_eq!(activities[0]["details"], "Testing level 3");
   assert_eq!(activities[1]["type"], 4);
});
