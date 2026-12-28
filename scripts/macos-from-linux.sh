#!/bin/sh
# Lets Cargo check, compile and link for macOS on a Linux runner. It prints the environment of the steps that follow:
#
#   sh scripts/macos-from-linux.sh [folder] >> "$GITHUB_ENV"
#
# build.rs and SQLite's build call Apple's tools. A placeholder answers with the file of the same name that a Mac left in the folder
# (scripts/apple-files.sh), or else with an empty one, which is enough for clippy. The linker is the one that comes with rustc. The SDK here
# only names, from the same folder, the system libraries that the Mac linked and the symbols it took from each: the link refuses any other, and
# ci.yml then lets the Macs compile. A program also carries the versions of the native build, since macOS changes its behavior for an older SDK.
set -eu
if [ "${GITHUB_ACTIONS:-} $(uname -s)" != 'true Linux' ]; then
	echo "macos-from-linux: this writes to /usr/bin and /System, so it only runs on a Linux runner of GitHub Actions. On a Mac, use cargo directly" >&2
	exit 1
fi
files=$(cd "${1:-/var/empty}" 2>/dev/null && pwd || echo /nonexistent)
tools=$RUNNER_TEMP/apple-tools sdk=$RUNNER_TEMP/apple-sdk
mkdir -p "$tools"

cat >"$tools/cc" <<'TOOL'
#!/bin/sh
set -eu
leave() {
	if [ -e "$APPLE_FILES/$(basename "$1")" ]; then cp "$APPLE_FILES/$(basename "$1")" "$1"; else printf '%b' "${2:-}" >"$1"; fi
}
case "$(basename "$0") $*" in
*--show-sdk-path*) echo "$SDKROOT" && exit ;;
*--version* | *' -E '*) echo 'placeholder clang version 17.0.0' && exit ;;
esac
previous=
for argument in "$@"; do
	case $previous in -o | --out | --output) leave "$argument" ;; esac
	case $argument in
	*.a) [ -e "$argument" ] || leave "$argument" '!<arch>\n' ;;
	*/Fleet.app) mkdir -p "$argument/Contents/_CodeSignature" && leave "$argument/Contents/_CodeSignature/CodeResources" ;;
	esac
	previous=$argument
done
TOOL
chmod 755 "$tools/cc"
cp "$tools/cc" "$tools/ar"
for tool in xcrun sips iconutil codesign; do sudo install -m 755 "$tools/cc" "/usr/bin/$tool"; done
sudo mkdir -p /System/Library/Sounds
for sound in Glass.aiff Hero.aiff; do
	if [ -e "$files/$sound" ]; then sudo cp "$files/$sound" /System/Library/Sounds/; else sudo touch "/System/Library/Sounds/$sound"; fi
done

mkdir -p "$sdk"
if [ -s "$files/libraries" ]; then
	while read -r library; do
		name=$(basename "$library" | cut -d. -f1)
		case $library in
		*/Frameworks/*) stub=$sdk/System/Library/Frameworks/$name.framework/$name.tbd ;;
		*) stub=$sdk/usr/lib/$name.tbd ;;
		esac
		mkdir -p "$(dirname "$stub")"
		printf -- '--- !tapi-tbd\ntbd-version: 4\ntargets: [ arm64-macos ]\ninstall-name: %s\nexports:\n  - targets: [ arm64-macos ]\n    symbols: [ %s ]\n...\n' \
			"$library" "$(sed -n "s/^$name //p" "$files/symbols" | paste -sd, -)" >"$stub"
	done <"$files/libraries"
	# rustc also asks for these two by name. Both are part of libSystem.
	for name in c m; do cp "$sdk/usr/lib/libSystem.tbd" "$sdk/usr/lib/lib$name.tbd"; done
fi

oldest=$(rustc --print deployment-target --target aarch64-apple-darwin | cut -d= -f2)
version=$(cat "$files/sdk-version" 2>/dev/null || echo "$oldest")
flags='-C linker-flavor=ld64.lld'
for flag in -platform_version macos "$oldest" "$version"; do flags="$flags -C link-arg=$flag"; done
cat <<ENVIRONMENT
APPLE_FILES=$files
SDKROOT=$sdk
CC_aarch64_apple_darwin=$tools/cc
AR_aarch64_apple_darwin=$tools/ar
CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=rust-lld
CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS=$flags
ENVIRONMENT
