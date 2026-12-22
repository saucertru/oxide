# Oxide

Plugins and themes for Discord Phoenix, Discord's new Rust app, in their own section of Discord's
settings. Windows only for now. Based on [Sunbird](https://github.com/sunbird-tools/sunbird).

> Client mods are against Discord's Terms of Service.

## Install

Quit Discord, then run `OxideSetup.exe` from [Releases](../../releases/latest). You need access to Phoenix on your account; Oxide doesn't unlock it.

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

this Rustcordia. `web/discord.json` holds the Discord build each release is made for.

EUPL-1.2. See [NOTICE.md](NOTICE.md).
