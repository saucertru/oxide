#!/usr/bin/env python3
"""Fails when a merge from Sunbird undid something that makes this Rustcordia. Run after a merge."""
import pathlib, re, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
read = lambda name: (ROOT / name).read_text()
bad = []


def need(ok, what):
    if not ok:
        bad.append(what)


update = read("crates/runtime/src/update.rs")
constants = update[:update.index("/// Where `bundle-plugins.ts`")]
need("saucertru/rustcordia/releases" in constants and "sunbird.tools" not in constants,
     "update.rs: updates must come from Rustcordia's releases")
need(re.search(r"const ORIGINS: \[&str; 0\]", read("crates/runtime/src/plugin_registry.rs")), "plugin_registry.rs: no Sunbird registry")
desktop = read("crates/runtime-desktop/src/lib.rs")
for name in ("open_access_gate", "close_enforced", "remove_build_expiry"):
    need(name not in desktop, f"runtime-desktop/lib.rs: {name} is back")
need("ToggleStaff" not in read("crates/runtime-desktop/src/gpui.rs"), "gpui.rs: the staff switch is back")
need('c"Rustcordia Settings"' in read("crates/runtime-desktop/src/settings.rs"), "settings.rs: the settings section lost its name")
need('.join("rustcordia")' in read("crates/loader/src/lib.rs"), "loader: the data folder must be rustcordia")
need('run_command(&installed_launcher()?, " --")' in read("crates/ui-desktop/src/windows.rs"), "windows.rs: sign-in must skip the window")
need("discord.gg" not in read("crates/runtime-desktop/src/gpui/general.rs"), "general.rs: links to Sunbird's Discord server")
need("Based on Sunbird" in read("crates/runtime-desktop/src/gpui/general.rs"), "general.rs: the credit to Sunbird is gone")
if bad:
    sys.exit("Not Rustcordia any more:\n- " + "\n- ".join(bad))
print("Still Rustcordia.")
