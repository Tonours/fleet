#!/bin/sh
# Read the package with Debian's own tool: it must hold the desktop command and no other.
set -eu
cd "$(dirname "$0")/.."
commands=$(dpkg-deb --fsys-tarfile src-tauri/target/release/bundle/deb/*.deb |
	tar tf - | sed 's|^\./||' | grep '^usr/bin/.')
test "$commands" = usr/bin/fleet-desktop
