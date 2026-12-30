#!/bin/sh
# apple-files.sh <folder>: on a Mac that has compiled the tests, keeps what Linux needs to compile them and cannot make: the notification app of
# build.rs, SQLite, ring, the version of the SDK, the system libraries that our programs link, and the symbols they take from each.
# scripts/macos-from-linux.sh reads them.
set -eu
newest() { find target/debug/build -path "$1" -print0 | xargs -0 ls -td | head -1; }
programs() { find target/debug -type f -perm -100 -exec "$@" {} + 2>/dev/null; }
app=$(newest '*/fleet/*/out/Fleet.app')
mkdir -p "$1"
cp "$app/Contents/MacOS/fleet-notify" "$app"/Contents/Resources/* "$app/Contents/_CodeSignature/CodeResources" "$1/"
cp "$(newest '*/libsqlite3-sys/*/out/libsqlite3.a')" "$(newest '*/ring/*/out/libring_core_*_.a')" "$1/"
otool -l target/debug/fleet | awk '$1 == "sdk" { print $2; exit }' >"$1/sdk-version"
programs otool -L | sed -nE 's#^[[:space:]]+((/usr/lib|/System/Library/Frameworks)/[^ ]+) \(.*#\1#p' | sort -u >"$1/libraries"
programs nm -m -u | sed -nE 's/.*external ([^ ]+) \(from ([^)]+)\)$/\2 \1/p' | sort -u >"$1/symbols"
for file in fleet-notify fleet.icns Glass.aiff Hero.aiff CodeResources libsqlite3.a sdk-version libraries symbols; do test -s "$1/$file"; done
test -s "$1"/libring_core_*_.a
