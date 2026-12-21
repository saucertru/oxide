#!/usr/bin/env python3
"""Turns built files into what a release holds.

    python3 scripts/release.py <loader dll> <launcher exe> <plugins dir> <plugins.jsonl> <out dir>

`plugins.jsonl` is what `plugin-pack` prints. <out dir> gets the files the launcher and the in-app
updater download, all flat, plus RustcordiaSetup.exe (needs `pip install brotli`) and
Rustcordia-windows.zip for people to install from.
"""
import hashlib, io, json, pathlib, re, shutil, struct, sys, tarfile, zipfile, zlib

import brotli

ROOT = pathlib.Path(__file__).resolve().parent.parent
DLL, EXE = "phoenix-windows-x86_64.dll", "rustcordia-windows-x86_64.exe"
STARTER = ["mock-text"]  # installed on first start; the rest wait in the catalog

README = """RUSTCORDIA FOR WINDOWS

1. You need Discord Phoenix first (Discord's new app, Settings > Phoenix).
2. Extract this whole zip. Don't run it from inside the zip.
3. Quit Discord fully, including the tray icon.
4. Run rustcordia.exe. Windows may warn that it doesn't know the app.
5. Pick a Discord marked "Supported" and press Start Discord. If you don't
   have one, the window can get it for you.
6. In Discord, open User Settings and look for "Rustcordia Settings".

For more plugins, press More plugins in the window. Install one in Discord with
Rustcordia Settings > Plugins > install from a file.

Client mods are against Discord's Terms of Service. Try it on an alt first.

The mod (phoenix.dll) and plugins are based on Sunbird,
https://github.com/sunbird-tools/sunbird, licensed under the EUPL-1.2. Not affiliated with Discord or Sunbird. Source code:
https://github.com/saucertru/rustcordia
"""


def main(dll, exe, plugins, listed, out):
    out, plugins = pathlib.Path(out), pathlib.Path(plugins)
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    crc = lambda path: zlib.crc32(path.read_bytes())

    shutil.copy(dll, out / DLL)
    shutil.copy(exe, out / EXE)
    found = re.search(rb"phoenix-version:([\w.-]+);", (out / DLL).read_bytes())
    if not found or found[1] == b"0":
        sys.exit("the loader has no version, build it inside the git checkout")

    index, crcs, versions, oldest = [], {}, {}, {}
    for line in pathlib.Path(listed).read_text().splitlines():
        if not line.startswith("{"):
            continue
        packed = json.loads(line)
        name, info = packed["name"], packed["manifest"]
        if info.get("unlisted"):
            continue
        shutil.copy(plugins / f"{name}.wasm", out)
        crcs[name], versions[name] = crc(out / f"{name}.wasm"), info["version"]
        if "min-discord" in info:
            oldest[name] = info["min-discord"]
        keep = ("description", "version", "platform", "warning")
        index.append({"name": name, **{k: info[k] for k in keep if info.get(k)}, "format": "wasm"})

    write = lambda name, data: (out / name).write_text(json.dumps(data, indent=2) + "\n")
    write("index.json", sorted(index, key=lambda plugin: plugin["name"]))
    # The launcher reads the first "loader" and every "<file>": <crc> line.
    write("version.json", {
        "loader": found[1].decode(),
        "loader_crcs": {DLL: crc(out / DLL)},
        "launcher_crcs": {EXE: crc(out / EXE)},
        "plugins": {},
        "wasm_plugins": crcs,
        "plugin_versions": versions,
        "plugin_min_discord": oldest,
        "discord_loaders": {},
        # What the launcher checks its downloads against.
        "sha256": {file: hashlib.sha256((out / file).read_bytes()).hexdigest() for file in (DLL, EXE)},
    })
    shutil.copy(ROOT / "web/discord.json", out)

    with zipfile.ZipFile(out / "Rustcordia-windows.zip", "w", zipfile.ZIP_DEFLATED) as z:
        top = "Rustcordia/"
        z.write(out / EXE, top + "rustcordia.exe")
        z.write(out / DLL, top + "phoenix.dll")
        z.writestr(top + "README.txt", README.replace("\n", "\r\n"))
        z.write(ROOT / "LICENSE", top + "LICENSE.txt")
        for name in sorted(crcs):
            folder = "plugins/" if name in STARTER else "more-plugins/"
            z.write(out / f"{name}.wasm", top + folder + f"{name}.wasm")

    # RustcordiaSetup.exe: the launcher with the download folder packed onto its end (launcher/src/setup.rs).
    packed = io.BytesIO()
    with zipfile.ZipFile(out / "Rustcordia-windows.zip") as z, tarfile.open(fileobj=packed, mode="w") as tar:
        for info in z.infolist():
            if info.is_dir():
                continue
            data = z.read(info)
            entry = tarfile.TarInfo(info.filename.split("/", 1)[1])
            entry.size = len(data)
            tar.addfile(entry, io.BytesIO(data))
    packed = brotli.compress(packed.getvalue(), quality=11, lgwin=24)
    (out / "RustcordiaSetup.exe").write_bytes((out / EXE).read_bytes() + packed + struct.pack("<Q", len(packed)) + b"RCSETUP1")

    print(f"Rustcordia {found[1].decode()} with {len(index)} plugins in {out}")


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    main(*sys.argv[1:])
