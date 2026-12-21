//! After Vencord's MutualGroupDMs by amia: right click someone to see the group
//! chats you are both in.

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      toast,
   },
};

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn person(user: &Value) -> Option<String> {
   user.get("global_name")
      .and_then(|name| name.text())
      .or_else(|| user.get("username")?.text())
}

/// The names of the group chats in `channels` that `user` is in, a chat without
/// a name called by its other people.
fn mutual(channels: &Value, user: u64) -> Vec<String> {
   channels
      .items()
      .into_iter()
      .filter(|channel| channel.get("type").and_then(|kind| kind.unsigned()) == Some(3))
      .filter_map(|channel| {
         let people = channel.get("recipients").map(|list| list.items()).unwrap_or_default();
         people
            .iter()
            .any(|person| person.get("id").as_ref().and_then(id_of) == Some(user))
            .then(|| {
               channel.get("name").and_then(|name| name.text()).filter(|name| !name.is_empty())
                  .unwrap_or_else(|| {
                     people.iter().filter_map(person).collect::<Vec<_>>().join(", ")
                  })
            })
      })
      .collect()
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct MutualGroupDms;

#[sunbird_sdk::plugin(
   grants: [discord_read],
   description: "Lists the group chats you share with someone, from the menu on them",
   version: "1.0.0",
   author: "saucertru, after Vencord's MutualGroupDMs by amia",
)]
impl Plugin for MutualGroupDms {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Mutual group chats".to_owned(),
            icon:   Some(Icon::Mana("At".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![],
      };
      HELD.set(Some(add_menu_action(0, MenuTarget::User, &row).map_err(|err| err.name())?));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let answer = get("/users/@me/channels".to_owned()).await;
      let Some(channels) = answer
         .ok()
         .filter(|response| response.status == 200)
         .and_then(|response| Value::parse(&response.body))
      else {
         toast("Couldn't get your group chats");
         return;
      };
      let groups = mutual(&channels, id);
      if groups.is_empty() {
         toast("No group chats in common");
         return;
      }
      let text = groups.iter().map(|name| format!("• {name}")).collect::<Vec<_>>().join("\n");
      choose(Some(format!("{} mutual group chats", groups.len())), Some(text), vec![]).await;
   }
}
