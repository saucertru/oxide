//! After Vencord's ShowConnections by TheKodeToad: right click someone to list
//! the accounts they connected to Discord, and open one.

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
      copy,
      open_url,
      toast,
   },
};

/// The service's name and the account's page, when it has one on the web.
fn page(kind: &str, name: &str, id: &str) -> (String, Option<String>) {
   let (label, url) = match kind {
      "github" => ("GitHub", Some(format!("https://github.com/{name}"))),
      "twitch" => ("Twitch", Some(format!("https://twitch.tv/{name}"))),
      "youtube" => ("YouTube", Some(format!("https://youtube.com/channel/{id}"))),
      "reddit" => ("Reddit", Some(format!("https://reddit.com/u/{name}"))),
      "steam" => ("Steam", Some(format!("https://steamcommunity.com/profiles/{id}"))),
      "spotify" => ("Spotify", Some(format!("https://open.spotify.com/user/{id}"))),
      "twitter" => ("X", Some(format!("https://x.com/{name}"))),
      "tiktok" => ("TikTok", Some(format!("https://tiktok.com/@{name}"))),
      "instagram" => ("Instagram", Some(format!("https://instagram.com/{name}"))),
      "bluesky" => ("Bluesky", Some(format!("https://bsky.app/profile/{name}"))),
      "roblox" => ("Roblox", Some(format!("https://www.roblox.com/users/{id}/profile"))),
      "domain" => ("Website", Some(format!("https://{name}"))),
      "mastodon" => ("Mastodon", None),
      "xbox" => ("Xbox", None),
      "playstation" => ("PlayStation", None),
      "battlenet" => ("Battle.net", None),
      "epicgames" => ("Epic Games", None),
      "riotgames" => ("Riot Games", None),
      "leagueoflegends" => ("League of Legends", None),
      other => (other, None),
   };
   (label.to_owned(), url)
}

/// Each account as its menu row's text and its page, if any.
pub fn accounts(profile: &Value) -> Vec<(String, Option<String>, String)> {
   profile
      .get("connected_accounts")
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|account| {
         let kind = account.get("type")?.text()?;
         let name = account.get("name")?.text()?;
         let id = account.get("id").and_then(|id| id.text()).unwrap_or_default();
         let (service, url) = page(&kind, &name, &id);
         let tick = if account.get("verified").and_then(|seen| seen.boolean()) == Some(true) { " ✓" } else { "" };
         Some((format!("{service}: {name}{tick}"), url, name))
      })
      .collect()
}

thread_local! {
   static HELD: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct ShowConnections;

#[sunbird_sdk::plugin(
   grants: [discord_read, http],
   description: "Lists the accounts someone connected, like GitHub or Steam, from the menu on them",
   version: "1.0.0",
   author: "saucertru, after Vencord's ShowConnections by TheKodeToad",
)]
impl Plugin for ShowConnections {
   async fn init() -> Result<(), String> {
      let row = MenuAction {
         row:         Choice {
            label:  "Connections".to_owned(),
            icon:   Some(Icon::Mana("BrowserLink".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![],
      };
      HELD.set(Some(add_menu_action(0, MenuTarget::User, &row).map_err(|err| err.name())?));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, user: u64) {
      let profile = match get(format!("/users/{user}/profile")).await {
         Ok(response) if response.status == 200 => Value::parse(&response.body),
         _ => None,
      };
      let Some(profile) = profile else {
         return toast("Couldn't get their profile");
      };
      let listed = accounts(&profile);
      if listed.is_empty() {
         return toast("No connected accounts");
      }
      let rows = listed
         .iter()
         .map(|(label, url, _)| Choice {
            label:  label.clone(),
            icon:   Some(Icon::Mana(if url.is_some() { "BrowserLink" } else { "Id" }.to_owned())),
            danger: false,
         })
         .collect();
      let Some(at) = choose(Some("Connections".to_owned()), None, rows).await else { return };
      let (_, url, name) = &listed[at as usize];
      match url {
         Some(url) => {
            let _ = open_url(url);
         },
         None => {
            copy(name);
            toast("Name copied");
         },
      }
   }
}
