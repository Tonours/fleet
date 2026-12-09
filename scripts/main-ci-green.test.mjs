import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, chmodSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const script = fileURLToPath(new URL('./main-ci-green.sh', import.meta.url));
const publish = readFileSync(fileURLToPath(new URL('./publish-dist.sh', import.meta.url)), 'utf8');
const found = spawnSync('sh', ['-c', 'command -v jq'], { encoding: 'utf8' });
const jqDir = found.status === 0 ? dirname(found.stdout.trim()) : null;
const needsJq = { skip: jqDir === null && 'jq is not installed' };

const FAKE_GH = `#!/bin/sh
echo "$*" >> "$FAKE_STATE/calls"
expr=; prev=
for a in "$@"; do [ "$prev" = --jq ] && expr=$a; prev=$a; done
next() { n=$(cat "$FAKE_STATE/n-$1" 2>/dev/null || echo 0); n=$((n + 1)); echo "$n" > "$FAKE_STATE/n-$1"; v=$(echo "$2" | cut -d' ' -f"$n"); [ -n "$v" ] || v=$(echo "$2" | awk '{print $NF}'); echo "$v"; }
case "$1 $2" in
  "run list") v=$(next list "$FAKE_LIST"); [ "$v" = ERR ] && { echo "HTTP 502" >&2; exit 1; }; [ "$v" = _ ] || echo "$v";;
  "run watch") case "$*" in *--exit-status*) exit "\${FAKE_WATCH:-0}";; esac;;
  "run view") case "$*" in *"--json attempt"*) next attempt "\${FAKE_ATTEMPTS:-1}";; *) printf '%s' "$FAKE_RUN" | jq -r "$expr";; esac;;
esac
`;

const job = (name, conclusion) => ({ name, status: 'completed', conclusion });
const runOf = (conclusion, ...jobs) => JSON.stringify({ conclusion, jobs });
const GREEN = runOf('success', job('node', 'success'), job('macos', 'success'));

function check(t, env, { gh = true } = {}) {
  const state = mkdtempSync(join(tmpdir(), 'fleet-ci-green-'));
  t.after(() => rmSync(state, { recursive: true, force: true }));
  const bin = join(state, 'bin');
  mkdirSync(bin);
  const tool = (name, body) => { writeFileSync(join(bin, name), body); chmodSync(join(bin, name), 0o755); };
  tool('sleep', '#!/bin/sh\necho "$1" >> "$FAKE_STATE/sleeps"\n');
  if (gh) tool('gh', FAKE_GH);
  const path = gh ? [bin, jqDir, '/usr/bin', '/bin'].filter(Boolean).join(':') : bin;
  const result = spawnSync('/bin/sh', [script, 'abc123'], { env: { PATH: path, FAKE_STATE: state, FAKE_RUN: GREEN, FAKE_LIST: '123', ...env }, encoding: 'utf8' });
  const lines = name => existsSync(join(state, name)) ? readFileSync(join(state, name), 'utf8').trim().split('\n') : [];
  return { status: result.status, out: result.stdout, err: result.stderr, sleeps: lines('sleeps').length, calls: lines('calls') };
}

test('passes a green run whose macos job succeeded', needsJq, t => {
  const result = check(t, {});
  assert.equal(result.status, 0, result.err);
  assert.match(result.out, /CI run 123 passed for abc123, macos job included/);
  const list = "run list --repo Tonours/fleet --workflow ci.yml --branch main --event push --commit abc123 --limit 1 --json databaseId --jq .[0].databaseId // empty";
  const attempt = 'run view --repo Tonours/fleet 123 --json attempt --jq .attempt';
  assert.deepEqual(result.calls, [
    list,
    'run watch --repo Tonours/fleet 123 --exit-status --interval 30',
    attempt,
    'run view --repo Tonours/fleet 123 --attempt 1 --json conclusion,jobs --jq "\\(.conclusion) \\([.jobs[] | select(.name == \"macos\")][0].conclusion // \"missing\")"',
    attempt,
    list,
  ]);
});

test('waits for a run that starts late', needsJq, t => {
  const result = check(t, { FAKE_LIST: '_ _ 123' });
  assert.equal(result.status, 0, result.err);
  assert.equal(result.sleeps, 2);
});

test('refuses a commit with no main push run after ten tries', needsJq, t => {
  const result = check(t, { FAKE_LIST: '_' });
  assert.equal(result.status, 1);
  assert.equal(result.sleeps, 10);
  assert.match(result.err, /no CI run on main for abc123/);
});

for (const [name, env, message] of [
  ['a run that fails while watched', { FAKE_WATCH: '1' }, /CI run 123 for abc123 did not succeed/],
  ['an API error', { FAKE_LIST: 'ERR' }, /HTTP 502/],
  ['a skipped macos job', { FAKE_RUN: runOf('success', job('macos', 'skipped')) }, /run and macos job success skipped/],
  ['a run without a macos job', { FAKE_RUN: runOf('success', job('node', 'success')), FAKE_ATTEMPTS: '2' }, /run and macos job success missing/],
  ['a failed run with a green macos job', { FAKE_RUN: runOf('failure', job('node', 'failure'), job('macos', 'success')) }, /run and macos job failure success/],
  ['a new attempt during the check', { FAKE_ATTEMPTS: '1 2' }, /latest attempt 2/],
  ['a newer run for the same commit', { FAKE_LIST: '123 456' }, /newest run 456/],
]) {
  test(`refuses ${name}`, needsJq, t => {
    const result = check(t, env);
    assert.equal(result.status, 1, result.out);
    assert.match(result.err, message);
  });
}

test('refuses when gh is missing', t => {
  const result = check(t, {}, { gh: false });
  assert.equal(result.status, 1);
  assert.match(result.err, /gh is required/);
});

test('publish-dist checks CI before the build and again before the push', () => {
  const call = 'sh "$ci_green" "$commit"';
  const first = publish.indexOf(call);
  const second = publish.indexOf(call, first + 1);
  assert.ok(first > 0 && second > first, 'two CI checks');
  assert.ok(first < publish.indexOf('cargo build'), 'first check before the build');
  const push = publish.indexOf('git -C "$src" push');
  assert.ok(second < push && !publish.slice(second + call.length, push).includes('\n\n'), 'second check right before the push');
  assert.equal(publish.indexOf(call, second + 1), -1);
});
