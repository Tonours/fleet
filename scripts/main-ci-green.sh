#!/bin/sh
set -eu
commit=${1:?usage: sh scripts/main-ci-green.sh <commit>}
repo=${FLEET_CI_REPO:-Tonours/fleet}

if ! command -v gh >/dev/null 2>&1; then
	echo "main-ci-green: gh is required to read the CI run of $commit; install it and run gh auth login" >&2
	exit 1
fi

find_run() {
	gh run list --repo "$repo" --workflow ci.yml --branch main --event push --commit "$commit" --limit 1 --json databaseId --jq '.[0].databaseId // empty'
}

run=
tries=0
while [ "$tries" -lt 10 ]; do
	run=$(find_run)
	[ -n "$run" ] && break
	tries=$((tries + 1))
	sleep 30
done
if [ -z "$run" ]; then
	echo "main-ci-green: no CI run on main for $commit. Use a commit that was the tip of a push to main, once its CI run has started." >&2
	exit 1
fi
if ! gh run watch --repo "$repo" "$run" --exit-status --interval 30; then
	echo "main-ci-green: CI run $run for $commit did not succeed. Fix it, or re-run its failed jobs. If a newer commit cancelled it, re-run all of them." >&2
	exit 1
fi
attempt=$(gh run view --repo "$repo" "$run" --json attempt --jq .attempt)
verdict=$(gh run view --repo "$repo" "$run" --attempt "$attempt" --json conclusion,jobs --jq '"\(.conclusion) \([.jobs[] | select(.name == "macos")][0].conclusion // "missing")"')
latest=$(gh run view --repo "$repo" "$run" --json attempt --jq .attempt)
newest=$(find_run)
if [ "$verdict" != "success success" ] || [ "$latest" != "$attempt" ] || [ "$newest" != "$run" ]; then
	echo "main-ci-green: CI run $run attempt $attempt: run and macos job $verdict, latest attempt $latest, newest run $newest. Re-run the failed jobs of the newest CI run." >&2
	exit 1
fi
echo "main-ci-green: CI run $run passed for $commit, macos job included"
