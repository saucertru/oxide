# What's left to rewrite

Oxide started from Sunbird. This is everything of Sunbird's that Oxide still
runs or builds with, in the order it gets replaced. A box is ticked once our
version is written and tested. Line counts are Sunbird's, as a feel for size: ours are
usually far smaller.

## Already ours

- [x] Launcher, installer, updater and uninstaller
- [x] Loader (`oxide.dll`), the first of our code Discord runs
- [x] Scanner that finds places in Discord.exe
- [x] Hooking library
- [x] First hook: every message from Discord's gateway
- [x] 26 plugins, the logo, and the release and check scripts

## Quarter 1: the engine (about 14,000 lines): done

Our engine runs every plugin, and does everything that needs no hook in
Discord's screens. All 105 plugins start on it, and 11 tests put real plugins
through real situations with a pretend Discord. It isn't in Discord yet:
that is quarter 2, and Sunbird's engine does the work until then.

- [x] JSON values: read, change, write
- [x] Gateway events: subscribe, with filters by channel, server and author
- [x] Changing or dropping events before Discord sees them
- [x] Messages, users, attachments and embeds inside events
- [x] Request bodies: the same, for what Discord sends
- [x] Web requests, and which sites a plugin may reach
- [x] Patterns (regular expressions)
- [x] Slash commands: register, options, suggestions, running them
- [x] Changing a message as it is sent
- [x] Settings and saved data kept on disk
- [x] Timers, putting off work, time zone, who is signed in
- [x] Permissions: a plugin only gets what it asked for
- [x] One plugin crashing or hanging doesn't hurt the others

## Quarter 2: the engine inside Discord (about 45,000 lines)

- [x] Engine loaded by `oxide.dll`, beside Sunbird's at first
- [ ] Discord's own names for its endpoints, for plugins that watch requests
- [x] Handing each plugin over from Sunbird's engine to ours
- [x] Changing gateway events, not only listening
- [ ] Gateway messages Discord sends (status, activity)
- [ ] Discord's web requests: seeing, changing and answering them
- [ ] Making requests as the signed-in account
- [ ] Discord's saved data (its local database)
- [ ] Sending messages: text, stickers, emoji, attachments
- [ ] Built-in slash commands beside ours
- [ ] Marking as read, relationship and unread counts
- [ ] Installing, updating, turning on and removing plugins; plugin repositories
- [ ] Updating Oxide from inside Discord; Discord's own updates
- [x] Recovering when a start goes wrong (our hooks; Sunbird's own safe mode stays until its code goes)
- [x] Our own logs: sizes kept small, our mistakes noted without anyone's messages

Checked so far in Discord itself, under Wine with a pretend server: the real
`phoenix.dll` hands plugins over before sign-in finishes, and our engine takes
them over on a live connection. Not checked there yet: a plugin going back when it
stops on our side, turning one off or changing its settings while it is ours, and
anything past Discord's own access screen, which Oxide leaves alone.

## Quarter 3: what you see (about 50,000 lines)

Drawing with Discord's own interface toolkit (GPUI).

- [ ] Making and updating our own buttons, text, rows, lists and pictures
- [ ] Oxide Settings: General, Plugins, Themes, and each plugin's settings
- [ ] Settings sidebar section, search and page switching
- [ ] Windows, dialogs, toasts, notices and banners
- [ ] Menus on messages, people, channels and servers, with submenus
- [ ] Message toolbar buttons and double-click actions
- [ ] Drawing beside names: chat, member list, friends, DMs, profiles
- [ ] Drawing under and around messages
- [ ] Message box buttons, text insertion and autocomplete
- [ ] Panel by your name, and the call controls
- [ ] Server list: icons, folders, badges, tooltips, order
- [ ] Channel list, DM list, pinned DMs and channel toolbar
- [ ] Media viewer, avatar viewer and zoom
- [ ] GIF picker, GIF menu and favourites
- [ ] Themes, colours, fonts and code colouring
- [ ] Keyboard shortcuts
- [ ] Desktop notifications and imported sounds

## Quarter 4: the rest, then Sunbird's part goes (about 130,000 lines)

- [ ] About 30 tweaks: small switches in Discord, such as voice idle, stream
      quality, codec choice, link previews and hidden buttons
- [ ] Finders for the other 160-odd places in Discord (62,000 lines of
      Sunbird's are for this alone)
- [ ] JavaScript plugins (20 or so of Sunbird's files; decide whether Oxide
      keeps them)
- [ ] Plugin toolkit: what plugins are written with, and the packer
- [ ] Plugin test setup
- [ ] The plugin interface's own description, written from the plugins (the
      tool that reads it out of them is done: `engine/host/src/bin/interface.rs`)
- [ ] Delete `phoenix.dll` and Sunbird's source
- [ ] Choose a licence for Oxide's own code

## Kept as they are

- Sunbird's 80 or so plugins, which keep their authors' credit and licence.

## Separate: phones (about 35,000 lines)

- [ ] Android patcher, loader and screens
- [ ] iPhone, later

## What needs a real Discord on a real PC

Quarters 2 to 4. Each hook is checked against Discord.exe here first, but
whether it looks and behaves right can only be seen on a PC with Discord open.
