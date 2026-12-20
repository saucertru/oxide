#!/usr/bin/env python3
"""Writes launcher/assets/test-package.br, a tiny stand-in for a Discord package."""
import io, pathlib, tarfile

import brotli

out = io.BytesIO()
with tarfile.open(fileobj=out, mode="w") as tar:
    for name, data in (("note.txt", b"no"), ("files/Discord.exe", b"MZ new"), ("files/discord_media.exe", b""), ("files/locales/en.txt", b"hi")):
        info = tarfile.TarInfo(name)
        info.size = len(data)
        tar.addfile(info, io.BytesIO(data))
path = pathlib.Path(__file__).resolve().parent.parent / "launcher/assets/test-package.br"
path.write_bytes(brotli.compress(out.getvalue()))
