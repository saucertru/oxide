# Notice

Rustcordia is a modified version of [Sunbird](https://github.com/sunbird-tools/sunbird), copyright
its contributors, licensed under the EUPL-1.2 (see `LICENSE`). Rustcordia is released under the
same licence. `UPSTREAM.md` is Sunbird's own README. Rustcordia is not affiliated with Sunbird or
Discord, so please don't report its bugs to either.

Changed by saucertru from 21 December 2026, starting from Sunbird commit 40a3330:

- Renamed, with its own settings section, shortcuts and data folder.
- Updates, plugins and tested Discord builds come from Rustcordia's GitHub releases.
- The download installs without a network connection.
- Removed the early access gate and build expiry bypasses, and the Staff Unlock switch.
- Added the `mock-text` plugin.
- Replaced the launcher. `launcher/` is written from scratch for Rustcordia and shares no code with
  Sunbird's, which stays in `crates/inject` but is no longer built or shipped. Its font, Bricolage
  Grotesque, has its own licence in `launcher/assets`.
