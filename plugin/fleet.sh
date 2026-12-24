#!/bin/sh
set -eu

self=$(readlink "$0" || printf '%s' "$0")
root=${HERDR_PLUGIN_ROOT:-$(cd "$(dirname "$self")/.." && pwd)}

PATH="$PATH:/opt/homebrew/bin:/usr/local/bin"
export PATH

herdr=${HERDR_BIN_PATH:-herdr}
retired="fleet-board"
unset FLEET_SESSION_ID

# Every copy first, then the renames: a failed copy replaces nothing, and
# each binary is a new file, so a running copy keeps its own inode.
install_binaries() {
	mkdir -p "$root/bin"
	for name in $names; do
		cp "$1/$name" "$root/bin/.$name.new"
	done
	for name in $names; do
		mv -f "$root/bin/.$name.new" "$root/bin/$name"
	done
	# Binaries an older release installed and this one no longer ships.
	for name in $retired; do
		rm -f "$root/bin/$name"
	done
}

# The binaries published on origin's dist branch, extracted into $dist when
# they were built from this exact clean commit and run here; else $why says why.
dist_binaries() {
	if [ "${FLEET_BUILD:-}" = source ]; then why="FLEET_BUILD=source"; return 1; fi
	if ! commit=$(git -C "$root" rev-parse --verify --quiet HEAD 2>/dev/null); then why="$root is not a git checkout"; return 1; fi
	if [ -n "$(git -C "$root" status --porcelain --untracked-files=no 2>/dev/null)" ]; then why="$root has local changes"; return 1; fi
	if [ "$(uname)" != Darwin ]; then why="dist holds macOS binaries only"; return 1; fi
	# A build never waits on a prompt or a stalled transfer: it falls back instead.
	# git's own order: GIT_SSH_COMMAND, core.sshCommand, GIT_SSH, ssh.
	if [ -n "${GIT_SSH_COMMAND:-}" ]; then
		ssh=$GIT_SSH_COMMAND
	elif ! ssh=$(git -C "$root" config core.sshCommand); then
		ssh="'$(printf '%s' "${GIT_SSH:-ssh}" | sed "s/'/'\\\\''/g")'"
	fi
	if ! GIT_TERMINAL_PROMPT=0 GIT_ASKPASS=false GIT_SSH_COMMAND="$ssh -o BatchMode=yes -o ConnectTimeout=20" \
		git -C "$root" -c http.lowSpeedLimit=1000 -c http.lowSpeedTime=30 fetch --quiet --no-tags origin +refs/heads/dist:refs/fleet/dist 2>/dev/null; then
		why="cannot fetch dist from origin"
		return 1
	fi
	tmp=${TMPDIR:-/tmp}
	if ! dist=$(mktemp -d "${tmp%/}/fleet-dist.XXXXXX"); then why="cannot create a temporary folder"; return 1; fi
	trap 'rm -rf "$dist"' EXIT
	if ! git -C "$root" archive refs/fleet/dist COMMIT bin | tar -x -C "$dist"; then why="cannot extract dist"; return 1; fi
	built=$(cat "$dist/COMMIT" 2>/dev/null)
	if [ "$built" != "$commit" ]; then why="dist holds ${built:-nothing}, not $commit; it is not published for this commit yet"; return 1; fi
	for name in $names; do
		if [ ! -x "$dist/bin/$name" ]; then why="dist lacks $name"; return 1; fi
	done
	ran=0
	"$dist/bin/fleet" >/dev/null 2>&1 </dev/null || ran=$?
	if [ "$ran" != 2 ]; then why="the dist binaries do not run here"; return 1; fi
}

case "${1:-}" in
startup)
	ln -sfn "$root/plugin/fleet.sh" "$HERDR_PLUGIN_STATE_DIR/fleet.sh"
	exec "$root/bin/fleet-service" activate
	;;
pause | resume | jump | fresh | restart) exec "$root/bin/fleet" "$1" ;;
setup | remove-service | update)
	verb=$1
	title="fleet: $1"
	if [ "$1" = remove-service ]; then
		verb=remove
		title="fleet: remove service"
	fi
	if out=$("$root/bin/fleet-service" "$verb" 2>&1); then
		status=0
		sound=none
	else
		status=$?
		sound=request
	fi
	printf '%s\n' "$out"
	"$herdr" notification show "$title" --body "$(printf '%s\n' "$out" | tail -n 1)" --sound "$sound" >/dev/null 2>&1 || true
	exit "$status"
	;;
build)
	names="fleet fleet-daemon fleet-service fleet-context-size fleet-smoke-herdr"
	if dist_binaries; then
		install_binaries "$dist/bin"
		exit 0
	fi
	# cargo may live outside the PATH herdr gives a plugin.
	cargo=$(command -v cargo) || cargo=
	if [ -z "$cargo" ] && [ -n "${HOME:-}" ] && [ -x "$HOME/.cargo/bin/cargo" ]; then
		cargo=$HOME/.cargo/bin/cargo
	fi
	if [ -z "$cargo" ]; then
		echo "fleet build: no published binaries ($why) and cargo not found; retry once dist is published for this commit, or install Rust (https://rustup.rs)" >&2
		exit 1
	fi
	# The build tree stays out of the plugin root: activate copies the root.
	# Not in $TMPDIR when there is a home: its age cleaner deletes the files
	# cargo copies with their old dates, and the next build fails on them.
	if [ -n "${HERDR_PLUGIN_STATE_DIR:-}" ]; then
		target=$HERDR_PLUGIN_STATE_DIR/target
	elif [ -n "${HOME:-}" ]; then
		case "$(uname)" in
		Darwin) target=$HOME/Library/Caches/fleet/target ;;
		*) target=${XDG_CACHE_HOME:-$HOME/.cache}/fleet/target ;;
		esac
	else
		tmp=${TMPDIR:-/tmp}
		target=${tmp%/}/fleet-target
	fi
	cd "$root"
	CARGO_TARGET_DIR=$target "$cargo" build --release --locked
	install_binaries "$target/release"
	;;
*)
	echo "fleet.sh: unknown verb ${1:-}" >&2
	exit 2
	;;
esac
