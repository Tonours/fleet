#!/bin/sh
# Run on this checkout what CI runs, cheapest first, and stop at the first failure.
set -eu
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
major=$(node -p 'process.versions.node.split(".")[0]')
[ "$major" = 24 ] || refuse "node $major is not the version CI runs" "install Node 24: https://nodejs.org"
mac=false
if [ "$(uname -s)" = Darwin ]; then
	mac=true
	xcrun --find swiftc >/dev/null 2>&1 || refuse "the Command Line Tools are missing" "run: xcode-select --install"
fi

step . 'cargo fmt --check'
step app/desktop/src-tauri 'cargo fmt --check'
step . 'npm ci --ignore-scripts --no-fund --no-audit --prefix scripts/daily-improvement'
step . 'node --test scripts/*.test.mjs scripts/daily-improvement/*.test.mjs'
step . 'cargo clippy --locked --all-targets -- -D warnings'
step app/desktop 'npm ci --no-fund --no-audit'
step app/desktop 'npm run check'
step app/desktop 'npx playwright install --only-shell chromium'
step app/desktop 'npm test'

if [ "$mac" = false ]; then
	step . 'cargo test --locked --test architecture --test ci --test docs'
	echo
	echo "check: passed, without the daemon suite and the native window: they need macOS, and CI runs them on your pull request"
	exit 0
fi

step app/desktop/src-tauri 'cargo clippy --locked --all-targets -- -D warnings'
step app/desktop/src-tauri 'cargo test --locked'
step . 'cargo test --locked --no-fail-fast'
echo
echo "check: passed"
