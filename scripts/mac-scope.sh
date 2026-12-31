#!/bin/sh
# Prints what a change needs a Mac for: the daemon, the window, both or neither.
# A path that no line names needs both, and so does every push to main.
set -eu
files=
if [ "$GITHUB_EVENT_NAME" = pull_request ]; then
	# GitHub tests a merge commit. Its first parent is the branch that receives the change.
	files=$(git diff --name-only --no-renames HEAD^1 HEAD --)
fi

daemon=false
window=false
while IFS= read -r path; do
	case $path in
	app/desktop/*) window=true ;;
	crates/* | plugin/* | skills/* | Cargo.toml | Cargo.lock) daemon=true ;;
	docs/*) ;;
	*/*) daemon=true window=true ;;
	*.md) ;;
	*) daemon=true window=true ;;
	esac
done <<EOF
$files
EOF
echo "daemon=$daemon"
echo "window=$window"
