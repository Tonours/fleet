#!/bin/bash
set -euo pipefail
version=0.1.17
case "$(uname -s)-$(uname -m)" in
Darwin-arm64)
	target=macos-aarch64
	sha256=cedbd4d4d9ba1385588198dd4d3c67d2654478f33add5b6445d4d0eb9da5fcf3
	;;
Linux-x86_64)
	target=linux-x86_64
	sha256=82ec44043f6894bfdb716b979b87cda43fd7fa46b0104e7b7bd93e64d1a9b877
	;;
*)
	echo "hc-e2e: no pinned herdr-core for $(uname -s)-$(uname -m)" >&2
	exit 2
	;;
esac
repo=$(cd "$(dirname "$0")/.." && pwd -P)
cache_root="${HC_CACHE:-$repo/../.hc}"
[[ "$cache_root" = /* ]] || cache_root="$PWD/$cache_root"
cache="$cache_root/$version-$target"
hc="$cache/hc"

if [[ ! -x "$hc" ]]; then
	download=$(mktemp -d /tmp/hc-dl-XXXX)
	trap 'rm -rf "$download"' EXIT
	curl --fail --silent --show-error --location \
		--output "$download/hc.tar.gz" \
		"https://releases.herdr.dev/core/$version/herdr-core-$target.tar.gz"
	if command -v shasum >/dev/null 2>&1; then
		actual=$(shasum -a 256 "$download/hc.tar.gz" | cut -d' ' -f1)
	else
		actual=$(sha256sum "$download/hc.tar.gz" | cut -d' ' -f1)
	fi
	if [[ "$actual" != "$sha256" ]]; then
		echo "hc-e2e: checksum mismatch for herdr-core $version: $actual" >&2
		exit 1
	fi
	mkdir -p "$download/x"
	tar -xzf "$download/hc.tar.gz" -C "$download/x" herdr-core
	mkdir -p "$cache"
	install -m 755 "$download/x/herdr-core" "$cache/herdr-core"
	ln -sf herdr-core "$hc"
fi

"$hc" --version
cd "$repo"
FLEET_TEST_HC="$hc" cargo test -p fleet --test runtime_contract --test hc_isolation --test hc_e2e "$@"
