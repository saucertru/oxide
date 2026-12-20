#!/bin/sh
# Brings in Sunbird's newest changes, then checks that the result is still Rustcordia.
set -e
cd "$(dirname "$0")/.."
git remote get-url upstream >/dev/null 2>&1 || git remote add upstream https://github.com/sunbird-tools/sunbird
git fetch upstream main
git merge --no-commit --no-ff upstream/main || true
# Their README is kept as UPSTREAM.md.
git checkout HEAD -- README.md
git show upstream/main:README.md > UPSTREAM.md
git add README.md UPSTREAM.md
if git diff --name-only --diff-filter=U | grep .; then
  echo "Sort out the files above, then run: python3 scripts/rebrand.py && python3 scripts/check.py"
  exit 1
fi
python3 scripts/rebrand.py
python3 scripts/check.py
git add -A
git commit -m "Merge Sunbird $(git rev-parse --short upstream/main)"
