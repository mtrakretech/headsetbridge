#!/usr/bin/env bash
# Usage: tools/release.sh 0.3.12
# Bumps every version number, commits to main, tags vX.Y.Z and pushes; CI builds the release.
set -euo pipefail
v="${1:?usage: tools/release.sh X.Y.Z}"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "version must look like 1.2.3"; exit 1; }
cd "$(dirname "$0")/.."
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "run on main"; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "commit or stash your changes first"; exit 1; }
git pull --ff-only
echo "$v" > VERSION
sed -i "0,/^version = \".*\"/s//version = \"$v\"/" desktop/Cargo.toml
cargo update -p hb-desktop --offline >/dev/null
cargo test --workspace --quiet
git add -A
git commit -m "Release $v"
git push origin main
git tag "v$v"
git push origin "v$v"
echo "Tagged v$v. Watch: gh run list --workflow Release --limit 1"
