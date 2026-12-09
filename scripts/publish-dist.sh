#!/bin/sh
# Builds the release binaries on this Mac and publishes them on `dist`, so
# `fleet: update` installs them instead of compiling from source (ADR 0013).
# Usage: sh scripts/publish-dist.sh [commit]   (default: origin/main)
set -eu
unset GREP_OPTIONS
: "${HOME:?publish-dist: HOME is not set}"

remote=${FLEET_DIST_REMOTE:-https://github.com/Tonours/fleet.git}
cache=${FLEET_DIST_CACHE:-$HOME/Library/Caches/fleet}
src=$cache/dist-src
target=$cache/dist-target
names="fleet fleet-daemon fleet-service fleet-context-size fleet-smoke-herdr"
deny=${FLEET_DIST_DENY:-$cache/deny}
allow=${FLEET_DIST_ALLOW:-$cache/allow}
email=${FLEET_DIST_EMAIL:-$cache/email}

stage=$(mktemp -d "${TMPDIR:-/tmp}/fleet-dist.XXXXXX")
trap 'rm -rf "$stage"' EXIT
if [ -r "$deny" ]; then
	sed '/^[[:space:]]*$/d' "$deny" >"$stage/deny"
fi
if [ ! -s "$stage/deny" ]; then
	echo "publish-dist: no deny term in $deny (FLEET_DIST_DENY); list the private terms there, one per line, before publishing" >&2
	exit 1
fi
if [ -e "$allow" ]; then
	cp "$allow" "$stage/allow"
else
	: >"$stage/allow"
fi

# Addresses the binaries may hold: one extended regular expression per line,
# matched without case. Any other address stops the release.
if [ -r "$email" ]; then
	awk '{ sub(/\r$/, "") } NF' <"$email" >"$stage/email"
else
	: >"$stage/email"
fi
printf '%s\n' '@example\.(invalid|com|org)$' '^git@github\.com$' >>"$stage/email"

# A fixed clone keeps cargo's cache warm from one release to the next.
if [ ! -d "$src/.git" ]; then
	git clone --quiet "$remote" "$src"
fi
git -C "$src" fetch --quiet origin main
commit=$(git -C "$src" rev-parse --verify "${1:-origin/main}^{commit}")
ci_green=$(cd "$(dirname "$0")" && pwd)/main-ci-green.sh
sh "$ci_green" "$commit"
git -C "$src" checkout --quiet --detach "$commit"
git -C "$src" clean --quiet -fdx
(cd "$src" && CARGO_TARGET_DIR=$target RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release --locked --bins)

mkdir "$stage/bin"
for name in $names; do
	cp "$target/release/$name" "$stage/bin/$name"
done
printf '%s\n' "$commit" >"$stage/COMMIT"
ran=0
"$stage/bin/fleet" >/dev/null 2>&1 </dev/null || ran=$?
if [ "$ran" != 2 ]; then
	echo "publish-dist: bin/fleet did not run here (exit $ran)" >&2
	exit 1
fi

drop_allowed() {
	awk -v allow="$stage/allow" '
	BEGIN {
		while ((getline line < allow) > 0) {
			if (line ~ /^[[:space:]]*$/) continue
			if (line !~ /^[0-9]+\t./) { print "publish-dist: bad allow line: " line > "/dev/stderr"; exit 2 }
			tab = index(line, "\t")
			k++
			left[k] = substr(line, 1, tab - 1) + 0
			text[k] = substr(line, tab + 1)
		}
	}
	{
		for (i = 1; i <= k; i++) {
			while (left[i] > 0 && (at = index($0, text[i])) > 0) {
				$0 = substr($0, 1, at - 1) "\n" substr($0, at + length(text[i]))
				left[i]--
			}
		}
		print
	}'
}
scan() {
	strings -a "$1" >"$stage/raw"
	grep -F -o -e "$HOME" -e "/$(id -un)/" -e /Users/ "$stage/raw" || [ $? = 1 ]
	drop_allowed <"$stage/raw" >"$stage/strings"
	grep -i -o -E -f "$stage/deny" "$stage/strings" || [ $? = 1 ]
	grep -o -E '[^[:space:]]+@[^[:space:]]+' "$stage/raw" >"$stage/addr" || [ $? = 1 ]
	grep -v -i -E -f "$stage/email" "$stage/addr" || [ $? = 1 ]
}
for name in $names; do
	scan "$stage/bin/$name" >"$stage/found"
	if [ -s "$stage/found" ]; then
		echo "publish-dist: bin/$name holds private strings: $(sort -u "$stage/found" | tr '\n' ' ')" >&2
		exit 1
	fi
done

# One orphan commit, as the former CI job published it: dist never grows.
index=$stage/index
GIT_INDEX_FILE=$index git -C "$src" --work-tree="$stage" add -f COMMIT bin
tree=$(GIT_INDEX_FILE=$index git -C "$src" write-tree)
author() {
	git -C "$src" log -1 --format="$1" "$commit"
}
dist=$(
	GIT_AUTHOR_NAME=$(author %an) GIT_AUTHOR_EMAIL=$(author %ae) \
		GIT_COMMITTER_NAME=$(author %cn) GIT_COMMITTER_EMAIL=$(author %ce) \
		git -C "$src" commit-tree "$tree" -m "dist $commit"
)
sh "$ci_green" "$commit"
git -C "$src" push --force origin "$dist:refs/heads/dist"
echo "publish-dist: dist $dist holds $commit"
