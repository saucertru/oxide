# Rustcordia

Plugins and themes for Discord Phoenix, Discord's new Rust app, in their own section of Discord's
settings. Windows only for now. Based on [Sunbird](https://github.com/sunbird-tools/sunbird).

> Client mods are against Discord's Terms of Service. Try it on an alt first.

## Install

Quit Discord, then run `RustcordiaSetup.exe` from [Releases](../../releases/latest). You need access to Phoenix on your account; Rustcordia doesn't unlock it.

## Where things are

- `launcher/`: the window that finds, updates and starts Discord. Our own code.
- `engine/`: our own replacement for the mod, being built. It runs Sunbird's plugins.
- `crates/`: the mod in use today, from Sunbird, until `engine/` replaces it.
- `plugins/`: `mock-text` is ours, the rest are Sunbird's.

## Make a plugin

Copy `plugins/mock-text`, rename it in its `Cargo.toml`, and add it to `plugins/Cargo.toml`. Then:

```sh
cargo run --release -p plugin-pack -- --dev plugins/my-plugin --out built
```

That needs `wasm-opt` (`npm install -g binaryen`). Install the `.wasm` in Discord from a file.
JavaScript plugins work too: the API is in `crates/runtime/phoenix.d.ts`.

## Release

```sh
git tag v0.1.0 && git push origin v0.1.0
```

GitHub builds it and publishes the release, and installed copies update on their next start.

## Pull in Sunbird's fixes

```sh
./scripts/merge-sunbird.sh
```

Discord's early builds expire after two weeks, and new ones often break mods, so do this when Sunbird
supports a new Discord, then make a release. The script stops if the merge undid something that makes
this Rustcordia. `web/discord.json` holds the Discord build each release is made for.

EUPL-1.2. See [NOTICE.md](NOTICE.md).
