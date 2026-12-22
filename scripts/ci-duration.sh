#!/bin/sh
# P5 of docs/performance.md: from the start of the first macOS job of a CI run
# to the end of its last one, in seconds, over the last green runs of a branch.
# Runs with a second attempt are left out: their jobs span both attempts.
set -eu
branch=${1:-main}
runs=${2:-40}
event=${3:-push}
repo=${FLEET_CI_REPO:-Tonours/fleet}

fail() {
	echo "ci-duration: $1" >&2
	exit 1
}

ids=$(gh run list --repo "$repo" --workflow ci.yml --branch "$branch" --event "$event" --status success --limit $((runs * 3)) \
	--json databaseId,attempt --jq "[.[] | select(.attempt == 1) | .databaseId][:$runs][]") || fail "cannot list the runs of $branch. Check: gh auth status"
[ -n "$ids" ] || fail "no green CI run on $branch for a $event. Name a branch whose CI has passed: sh scripts/ci-duration.sh <branch> <runs> <push|pull_request>"

seconds=
for id in $ids; do
	one=$(gh run view --repo "$repo" "$id" --attempt 1 --json jobs --jq '[.jobs[] | select(.name | startswith("macos"))]
		| if length == 0 or any(.[]; .conclusion != "success") then "" else
			(map(.completedAt | fromdate) | max) - (map(.startedAt | fromdate) | min) end') || fail "cannot read run $id"
	case $one in
	'' | *[!0-9]*) fail "run $id has no complete set of green macOS jobs" ;;
	esac
	seconds="$seconds$one
"
done
printf %s "$seconds" | sort -n | awk -v event="$event" '
	{ seconds[NR] = $1 }
	function rank(part) { at = NR * part; return seconds[at == int(at) ? at : int(at) + 1] " s" }
	END {
		printf "| P5 macOS checks on a %s | %d | %s | %s |\n", event, NR, rank(0.5), NR < 30 ? "-" : rank(0.95)
		if (NR < 30) {
			print "ci-duration: " NR " green runs, 30 are needed for a p95. Try again after more runs" > "/dev/stderr"
			exit 1
		}
	}
'
