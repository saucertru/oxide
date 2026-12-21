# Vencord's popular plugins in Rustcordia

Where each of Vencord's well-known plugins stands. Rustcordia's plugins run inside
Discord's native client (Phoenix), not in a web page, so a plugin is possible only
when the plugin interface (`wit/`) offers what it needs.

## In Rustcordia now (75)

Made for Rustcordia: CopyEmojiMarkdown, CopyFileContents, CustomRPC, Dictionary,
EmoteCloner, iLoveSpam, OnePingPerDM, PermissionsViewer, PlatformIndicators,
ReplyTimestamp, ShowConnections, SpotifyShareCommands (`/track`, `/listening`),
FriendInvites (`friend-invites`), FriendsSince
(`friends-since`), MessageLogger (`message-history`), MoreCommands
(`more-commands`: /coinflip, /roll, /choose, /reverse, /upper, /lower,
/spoilers, /clap), MoreKaomoji (`more-kaomoji`), MutualGroupDMs
(`mutual-group-dms`), NormalizeMessageLinks (`normalize-message-links`),
PauseInvitesForever (`pause-invites-forever`), RelationshipNotifier
(`relationship-notifier`), ServerInfo (`server-info`), Unindent (`unindent`),
VoiceDownload (`voice-download`), Wikisearch (`wikisearch`).

Ported earlier, from Sunbird: AlwaysExpandRoles, AnonymiseFileNames,
BetterFolders, BiggerStreamPreview, BlurNSFW, CallTimer, ClearURLs, CopyUserURLs,
CtrlEnterSend, CustomIdle, Dearrow, DisableCallIdle, FakeProfileThemes,
FixYoutubeEmbeds and FixSpotifyEmbeds (`fix-embeds`), GameActivityToggle,
GifPaste, ImageZoom, MemberCount, MessageLatency, MessageTags, NewGuildSettings,
NoBlockedMessages, NoF1, NoPendingCount, NoProfileThemes, NoReplyMention, NoTrack
(`no-telemetry`), NotificationVolume, PinDMs, QuickMention,
ReadAllNotificationsButton (`read-all`), ReverseImageSearch, SendTimestamps,
ServerListIndicators, ShowMeYourName, ShowTimeoutDuration, SilentMessageToggle,
SilentTyping, SpotifyControls (partly, `spotify-tweaks`), TextReplace, Translate,
TypingIndicator, UnsuppressEmbeds, ValidUser, ViewIcons, ViewRaw,
VoiceChatDoubleClick (`double-click-voice-channel`), HideAttachments
(`hide-media`), MessageClickActions (`taptap` and `quick-delete`), BetterSessions
(`session-notifier`), ClientTheme (`desktop-themes`), plus Equicord-style extras
like BlockKeywords, Questify and MockText.

## Need more from the plugin interface first

- LastFMRichPresence: plugins can't send their own presence, only add to the
  one Discord sends (which is how CustomRPC works).
- petpet: plugins can't upload files.
- QuickReply: plugins can't start a reply on a chosen message.
- StreamerModeOnStream: plugins can't switch streamer mode.
- ShikiCodeblocks: plugins can't restyle code blocks in chat.
- ImageLink, NoServerEmojis, SortFriendRequests, VolumeBooster,
  PermissionFreeWill: they change parts of Discord's screen or checks that
  plugins can't reach.
- Decor, USRBG, MentionAvatars, RoleColorEverywhere, BetterRoleDot,
  WhoReacted, MoreUserTags: they draw on avatars, banners, mentions or
  reactions, where plugins can't draw yet. (Plugins can draw after names and
  under messages, which is how PlatformIndicators and ReplyTimestamp work.)
- Moyai, VcNarrator: need sounds or speech on demand.
- PictureInPicture, oneko, LoadingQuotes: need their own drawing on screen.

## Not planned

- FakeNitro, SpotifyCrack, NSFWGateBypass, Experiments: they get around paid
  features, age checks or staff-only tools.
- ShowHiddenChannels: shows channels server admins chose to hide.
- Plugins for Discord's web app only, which Phoenix doesn't use:
  ConsoleShortcuts, NoDevtoolsWarning, ReactErrorDecoder, WebKeybinds,
  WebScreenShareFixes, YoutubeAdblock, CrashHandler, StartupTimings.
