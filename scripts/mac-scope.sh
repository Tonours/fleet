#!/bin/sh
# Prints what a change needs a Mac for: the daemon, the window, both or neither.
# A path that no list names needs both, and so does every push to main.
set -eu
words='docs/|[^/]*\.md$'
daemon='crates/|plugin/|skills/|Cargo\.(toml|lock)$'
window='app/desktop/'

files=
if [ "$GITHUB_EVENT_NAME" = pull_request ]; then
	# GitHub tests a merge commit. Its first parent is the branch that receives the change.
	files=$(git diff --name-only --no-renames HEAD^1 HEAD)
fi

# Whether the change goes beyond these paths. An empty list makes an empty line, which is none of them.
beyond() {
	if printf '%s\n' "$files" | grep -qvE "^($1)"; then echo true; else echo false; fi
}

echo "daemon=$(beyond "$words|$window")"
echo "window=$(beyond "$words|$daemon")"
