#!/usr/bin/env python3
"""Renames what people see from Sunbird to Rustcordia, inside Rust string literals only.

Code identifiers, comments, element ids, the `sunbird:plugin` interface and the SDK keep their
names, so Sunbird's plugins still load and upstream merges stay small. Safe to run again after a
merge:  python3 scripts/rebrand.py
"""
import pathlib, re, sys
ROOT = pathlib.Path(__file__).resolve().parent.parent if len(sys.argv) < 2 else pathlib.Path(sys.argv[1])
DIRS = ["crates/inject", "crates/loader", "crates/runtime/src", "crates/runtime-desktop/src", "crates/ui-desktop/src"]
TOKEN = re.compile(r'''
  (?P<line>//[^\n]*) | (?P<block>/\*.*?\*/)
 |(?P<raw>\b(?:b|c)?r(?P<h>\#*)".*?"(?P=h))
 |(?P<str>(?:\b[bc])?"(?:\\.|[^"\\])*")
 |(?P<chr>'(?:\\[^\n]*?|[^\\'\n])')
''', re.X | re.S)
def words(s):
    # Build inputs and the plugin format keep their names.
    s = re.sub(r"SUNBIRD_(?!VERSION|PRERELEASE|STAND_IN|EVENTS|PLUGINS\b)", "RUSTCORDIA_", s)
    s = re.sub(r"(?<![A-Za-z_/.-])sunbird\.exe", "rustcordia.exe", s)
    s = s.replace("sunbird-windows-", "rustcordia-windows-")
    s = s.replace("app.sunbird-install", "app.rustcordia-install").replace(".sunbird-old", ".rustcordia-old")
    s = s.replace("Sunbird", "Rustcordia")
    if s in ('"sunbird"',): s = '"rustcordia"'
    return s
KEEP = ("Based on Sunbird",)
n = 0
for d in DIRS:
    for p in sorted((ROOT / d).rglob("*.rs")):
        src = p.read_text()
        def sub(m):
            t = m.group(0)
            if m.lastgroup in ("line", "block", "chr") or t.startswith(("//", "/*")) or any(k in t for k in KEEP): return t
            return words(t)
        out = TOKEN.sub(sub, src)
        if out != src: p.write_text(out); n += 1
print(n, "files changed")
