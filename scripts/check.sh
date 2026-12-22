#!/bin/sh
# Run on this checkout what CI runs, cheapest first, and stop at the first failure.
set -eu
# An exported CDPATH would send the relative folders below to another project.
unset CDPATH
# The demo and the restart test look for the binaries where Cargo puts them by default.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR
cd "$(dirname "$0")/.."

refuse() {
	echo "check: $1" >&2
	echo "check: $2" >&2
	exit 1
}

step() {
	echo
	echo "== $2 (in $1)"
	(cd "$1" && sh -c "$2") || refuse "failed: $2" "fix it, then run it alone: (cd $1 && $2)"
}

command -v cargo >/dev/null 2>&1 || refuse "cargo is missing" "install stable Rust: https://rustup.rs"
command -v node >/dev/null 2>&1 || refuse "node is missing" "install Node 24: https://nodejs.org"
command -v npm >/dev/null 2>&1 || refuse "npm is missing" "install it: it comes with Node 24 from https://nodejs.org, and is a package of its own on some Linux systems"
# Without it the tests of main-ci-green.sh are skipped, and nothing says so.
command -v jq >/dev/null 2>&1 || refuse "jq is missing" "install it: https://jqlang.org/download"
major=$(node -p 'process.versions.node.split(".")[0]')
[ "$major" = 24 ] || refuse "node $major is not the version CI runs" "install Node 24: https://nodejs.org"
mac=false
if [ "$(uname -s)" = Darwin ]; then
	mac=true
	version=$(sw_vers -productVersion)
	[ "${version%%.*}" -ge 14 ] || refuse "macOS $version has no Chromium for the desktop tests" "run it on macOS 14 or later"
	xcrun --find swiftc >/dev/null 2>&1 || refuse "the Command Line Tools are missing" "run: xcode-select --install"
fi

step . 'cargo fmt --check'
step ./app/desktop/src-tauri 'cargo fmt --check'
step . 'npm ci --ignore-scripts --no-fund --no-audit --prefix scripts/daily-improvement'
step . 'node --test scripts/*.test.mjs scripts/daily-improvement/*.test.mjs'
# Alone, the library compiles without the features that only the tests turn on.
step . 'cargo check --locked -p fleet --lib'
step . 'cargo clippy --locked --all-targets -- -D warnings'
step ./app/desktop 'npm ci --no-fund --no-audit'
step ./app/desktop 'npm run check'
step ./app/desktop 'npx playwright install --only-shell chromium'
step ./app/desktop 'npm run test:components'
step ./app/desktop 'npm run test:flows'

if [ "$mac" = false ]; then
	step . 'cargo test --locked --test architecture --test ci'
	step . 'cargo test --locked --test docs'
fi

window=true
[ "$mac" = true ] || pkg-config --exists webkit2gtk-4.1 ayatana-appindicator3-0.1 librsvg-2.0 2>/dev/null || window=false
debian=true
[ "$mac" = false ] || debian=false
command -v dpkg-deb >/dev/null 2>&1 || debian=false
if [ "$window" = true ]; then
	[ "$mac" = false ] || step ./app/desktop 'swift tests/layout.swift'
	step ./app/desktop/src-tauri 'cargo clippy --locked --all-targets -- -D warnings'
	step ./app/desktop/src-tauri 'cargo test --locked'
	step ./app/desktop/src-tauri 'cargo build --locked --bins'
	step ./app/desktop 'node tests/demo.mjs --check'
	if [ "$mac" = true ]; then
		step ./app/desktop 'cargo build --manifest-path ../../Cargo.toml --locked --bin fleet-daemon --bin fleet'
		step ./app/desktop 'node tests/restart.mjs'
	fi
	step ./app/desktop 'npm run package'
	[ "$debian" = false ] || step ./app/desktop 'sh tests/deb.sh'
fi
if [ "$mac" = true ]; then
	step . 'cargo build --config .github/cargo.toml --locked --examples'
	step . 'cargo test --config .github/cargo.toml --locked --no-fail-fast --doc'
	# Without a target Cargo would run its own selection: an empty list is a failure.
	step . 'targets="$(node scripts/test-shard.mjs 1 1)" && test -n "$targets" && cargo test --config .github/cargo.toml --locked --no-fail-fast $targets'
fi

echo
echo "check: passed, with what this machine can run"
if [ "$mac" = true ]; then
	echo "check: left to CI, which has Linux: the check of the library there and the build of the desktop app"
else
	echo "check: left to CI, which has macOS: the daemon suite, the examples, the doc tests, the layout in WKWebView and the daemon restart"
fi
echo "check: left to CI on every machine: the secret scan and the visual comparison"
if [ "$window" = false ]; then
	echo "check: not run: the native window, its demo and its package. Install the packages that .github/workflows/desktop.yml lists"
elif [ "$mac" = false ] && [ "$debian" = false ]; then
	echo "check: not run: the reading of the package by dpkg-deb, which is missing here"
fi
