#!/bin/sh
# Put the cargo-nextest that CI runs next to cargo: one pinned release, checked by its SHA-256.
set -eu
version=0.9.154
case "$(uname -s) $(uname -m)" in
Darwin\ *)
	build=universal-apple-darwin
	sha=0418664e66de28e13d9e2cf8c3e0db947b2f59c6d5133c593538aef4e23f4ca8
	;;
'Linux x86_64')
	build=x86_64-unknown-linux-gnu
	sha=4168dffaa1d41dd9490c7027e4f59fe654d0a139cebcc96bf418d42c7c4b0e31
	;;
'Linux aarch64')
	build=aarch64-unknown-linux-gnu
	sha=991bd6d0abb41769429936b95e3ae3f925e61a6098cc205d73aca3b1bffabe80
	;;
*)
	echo "install-nextest: no pinned build for $(uname -s) $(uname -m). Install cargo-nextest yourself: https://nexte.st" >&2
	exit 1
	;;
esac

folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
curl -fsSL --retry 3 -o "$folder/nextest.tar.gz" \
	"https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-$version/cargo-nextest-$version-$build.tar.gz"
if ! echo "$sha  $folder/nextest.tar.gz" | shasum -a 256 -c - >/dev/null; then
	echo "install-nextest: the download is not the pinned cargo-nextest $version for $build. Nothing was installed. Run it again, and do not change the digest to make it pass" >&2
	exit 1
fi
tar -xzf "$folder/nextest.tar.gz" -C "$folder" cargo-nextest
bin="${CARGO_HOME:-$HOME/.cargo}/bin"
mkdir -p "$bin"
mv "$folder/cargo-nextest" "$bin/cargo-nextest"
echo "install-nextest: cargo-nextest $version is in $bin"
