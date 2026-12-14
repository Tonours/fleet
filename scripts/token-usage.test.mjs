import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, realpathSync, mkdirSync, writeFileSync, readFileSync, readdirSync, rmSync, symlinkSync, statSync, chmodSync, truncateSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { analyze, roleOf, toolOf, utc } from './token-usage.mjs';

const FROM = '2026-11-01T00:00:00Z', TO = '2026-11-02T00:00:00Z';
const at = hour => '2026-11-01T' + String(hour).padStart(2, '0') + ':00:00Z';
function fixture(t) {
  const home = realpathSync(mkdtempSync(join(tmpdir(), 'fleet-token-')));
  const projects = join(home, '.claude/projects'); mkdirSync(projects, { recursive: true });
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const options = { home, projects, from: FROM, to: TO };
  return {
    ...options, options,
    file(name, rows) { const path = join(projects, name); mkdirSync(join(path, '..'), { recursive: true }); writeFileSync(path, rows.map(x => JSON.stringify(x)).join('\n') + '\n'); return path; },
  };
}
function assistant(key, timestamp, usage, extra = {}) {
  const { content = [], model = 'claude-opus-5-5', ...rest } = extra;
  return { type: 'assistant', timestamp, sessionId: 'session', cwd: '/owner/repo', requestId: 'request-' + key, message: { id: key, model, usage: Object.fromEntries(['input_tokens', 'cache_creation_input_tokens', 'cache_read_input_tokens', 'output_tokens'].map((k, i) => [k, usage[i]])), content }, ...rest };
}
const tool = (key, name, command) => ({ type: 'tool_use', id: key, name, input: { command } });
const result = (key, timestamp, content) => ({ type: 'user', uuid: 'result-' + key, timestamp, message: { content: [{ type: 'tool_result', tool_use_id: key, content }] } });
const cliPath = fileURLToPath(new URL('./token-usage.mjs', import.meta.url));
// Anonymized native /context category lines, laptop 2026-11-09 08:57:52Z.
// Labels and rounded counts retained; paths, tool/agent names and other output removed.
const nativeContext = readFileSync(new URL('./fixtures/claude-context.txt', import.meta.url), 'utf8');
function cli(f, out, more = []) {
  return spawnSync(process.execPath, [cliPath, '--home', f.home, '--projects', f.projects, '--from', FROM, '--to', TO, '--out', out, ...more], { encoding: 'utf8', env: { PATH: '/usr/bin:/bin' } });
}

test('independent hand-counted oracle: copies, streaming, sidechains, old anchors and future snapshots', t => {
  const f = fixture(t); const cwd = f.home + '/Library/Application Support/fleet/exchange';
  const a = assistant('a', at(1), [10, 20, 30, 4], { cwd, content: [tool('gh1', 'Bash', 'gh pr checks 42 --watch')] });
  const aLast = assistant('a', at(2), [10, 20, 30, 8], { cwd, content: a.message.content });
  delete a.requestId;
  const b = assistant('b', at(3), [100, 0, 0, 5], { cwd });
  const c = assistant('c', at(4), [1, 2, 200000, 3], { sessionId: 'child', cwd: f.home + '/.local/share/fleet/threads/slug/id', isSidechain: true, content: [tool('read1', 'Read')] });
  const old = assistant('old', '2026-10-30T00:00:00Z', [100, 5, 0, 4], { sessionId: 'old' });
  f.file('project/main.jsonl', [a, aLast, b, old, result('gh1', at(5), 'abc'), { type: 'user', uuid: 'notify', timestamp: at(5), message: { content: 'fleet: worker update anything' } }]);
  f.file('project/session/subagents/child.jsonl', [c, result('read1', at(6), 'é')]);
  f.file('copy/main.jsonl', [aLast, old, { ...old, timestamp: at(7) }, result('gh1', at(5), 'abc'), assistant('a', TO, [10, 20, 30, 999], { cwd }), { type: 'user', uuid: 'notify', timestamp: at(5), message: { content: 'fleet: worker update anything' } }]);
  const { report } = analyze(f.options);
  assert.equal(report.total.calls, 3);
  assert.deepEqual([report.total.input_tokens, report.total.cache_creation_input_tokens, report.total.cache_read_input_tokens, report.total.output_tokens], [111, 22, 200030, 16]);
  assert.equal(report.total.totalTokens, 200179);
  assert.equal(report.total.weightedUnits20, 404430);
  assert.equal(report.total.weightedScore, 20221.5);
  assert.equal(report.total.over150kCalls, 1);
  assert.equal(report.chains.sidechain.calls, 1);
  assert.equal(report.roles.exchange.calls, 2);
  assert.equal(report.roles.worker.calls, 1);
  assert.equal(report.roles.worker.over150kWeightedShare, 1);
  assert.equal(report.rootMatches.default_macos, 2);
  assert.equal(report.tools.gh.serializedContentBytes, 3);
  assert.equal(report.tools.read.serializedContentBytes, 2);
  assert.equal(report.patterns.watch_candidate, 1);
  assert.equal(report.notifications.worker_update, 1);
  assert.equal(report.sessions.firstObservedInWindow, 2);
  assert.equal(report.sessions.firstInputContext, 200063);
  assert.equal(report.coverage.status, 'complete_prefixes');
  assert.equal(report.coverage.depth['4'], 1);
});

test('window is half-open after global identity anchoring, without a one-hour lookback', t => {
  const f = fixture(t);
  f.file('p/a.jsonl', [
    assistant('old', '2026-01-01T00:00:00Z', [1, 0, 0, 1]),
    assistant('old', FROM, [1, 0, 0, 1]),
    assistant('start', FROM, [2, 0, 0, 3]),
    assistant('end', TO, [999, 0, 0, 999]),
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1); assert.equal(r.total.input_tokens, 2);
});

test('request, input-cache and raw-model conflicts exclude authority; missing/synthetic are not billed', t => {
  const f = fixture(t);
  const records = [];
  for (const key of ['request', 'input', 'model']) records.push(assistant(key, at(1), [1, 2, 3, 4]));
  records.push(assistant('request', at(2), [1, 2, 3, 4], { requestId: 'different' }));
  records.push(assistant('input', at(2), [2, 2, 3, 4]));
  records.push(assistant('model', at(2), [1, 2, 3, 4], { model: 'private-model' }));
  records.push(assistant('synth', at(1), [999, 999, 999, 999], { model: '<synthetic>' }));
  const noId = assistant('none', at(1), [1, 2, 3, 4]); delete noId.message.id; records.push(noId);
  records.push(assistant('bad', at(1), [1, 2, undefined, 4]));
  f.file('p/a.jsonl', records);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 0); assert.equal(r.identities.conflictsExcluded, 3); assert.equal(r.identities.usageUnknown, 1);
  assert.equal(r.coverage.diagnostics.syntheticExcluded, 1); assert.equal(r.coverage.diagnostics.missingMessageId, 1);
});

test('missing request copies merge; weak identities remain explicit', t => {
  const f = fixture(t); const a = assistant('a', at(1), [1, 0, 0, 2]); delete a.requestId;
  f.file('p/a.jsonl', [a, a]); const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1); assert.equal(r.identities.weakRequestIdentity, 1); assert.equal(r.coverage.status, 'partial');
});

test('role is a session location proxy from the oldest retained metadata, including default macOS spaces', t => {
  const f = fixture(t); const oldCwd = f.home + '/Library/Application Support/fleet/projects/linear/threads/id';
  f.file('p/a.jsonl', [assistant('old', '2026-10-30T00:00:00Z', [1, 0, 0, 1], { cwd: oldCwd }), assistant('new', at(1), [2, 0, 0, 2], { cwd: '/owner/repo' })]);
  const r = analyze(f.options).report; assert.equal(r.roles.linear_coordinator.calls, 1); assert.equal(r.rootMatches.default_macos, 1);
  assert.equal(roleOf('/custom/project/discussions/id', f.home).role, 'unknown');
  assert.equal(roleOf(f.home + '/Library/Application Support/fleet/projects/p/discussions/id', f.home).role, 'discussion');
  assert.equal(roleOf('/tmp/pr-council-review/id', f.home).role, 'council');
});

test('first in window and no-read write proxy do not claim startup or cache expiry', t => {
  const f = fixture(t); f.file('p/a.jsonl', [
    assistant('old', '2026-10-30T00:00:00Z', [1, 0, 0, 1]),
    assistant('a', at(1), [1, 3, 0, 2]), assistant('b', at(2), [1, 3, 0, 2]),
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.sessions.firstObservedInWindow, 1); assert.equal(r.sessions.continuedWriteWithoutReadProxy, 2);
});

test('native context observations are fixed-key, deduplicated and separate from token usage', t => {
  const f = fixture(t); const cwd = f.home + '/Library/Application Support/fleet/exchange';
  const usage = assistant('call', at(1), [1, 2, 3, 4], { cwd });
  const context = { type: 'system', subtype: 'local_command', uuid: 'snapshot', sessionId: 'session', cwd,
    timestamp: at(2), content: '\u001b[37m' + nativeContext.replace('14.2k', '16.1k') + '\u001b[0m\nPRIVATE-PATH-SENTINEL /secret/path' };
  f.file('p/a.jsonl', [usage, context]); f.file('copy/a.jsonl', [context]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1); assert.equal(r.total.totalTokens, 10);
  assert.equal(r.context.snapshots, 1);
  assert.deepEqual(r.context.roles.exchange.latest, { at: at(2), totalRoundedTokens: 81200, windowTokens: 1000000,
    categories: { systemPrompt: 2000, systemTools: 16100, mcpTools: 1700, mcpInstructions: 6900,
      agents: 4700, memory: 6800, skills: 10000, messages: 35100, autoCompactBuffer: 33000 }, autoCompactWindow: 1000000 });
  assert.deepEqual(r.roles.exchange.firstObserved, { sessions: 1, inputContext: 6, rotationComparableContext: 10, possiblyResumed: true });
  assert.match(r.context.interpretation, /not.*startup/i);
  assert.ok(!JSON.stringify(r).includes('PRIVATE-PATH-SENTINEL'));
  assert.ok(!JSON.stringify(r).includes('/secret/path'));
});

test('context metadata limits and malformed snapshots cannot consume call identity capacity', t => {
  const f = fixture(t);
  const records = Array.from({ length: 8 }, (_, i) => ({ type: 'system', subtype: 'local_command', uuid: 'ctx-' + i,
    sessionId: 'session', timestamp: at(1), content: i === 0 ? nativeContext.replace('2k tokens', '999999999999999999999m tokens') : nativeContext }));
  records.push(assistant('a', at(2), [1, 2, 3, 4]), assistant('b', at(3), [1, 2, 3, 4]));
  f.file('p/a.jsonl', records);
  const r = analyze({ ...f.options, limits: { identities: 2 } }).report;
  assert.equal(r.total.calls, 2); assert.equal(r.total.totalTokens, 20);
  assert.equal(r.identities.observed, 2);
  assert.equal(r.context.snapshots, 2);
  assert.ok(r.context.diagnostics.invalid > 0);
  assert.ok(r.context.diagnostics.limit > 0);
  assert.equal(r.coverage.diagnostics.identityLimit, undefined);
});

test('conflicting context copies and duplicated categories remain nonauthoritative observations', t => {
  const f = fixture(t);
  const snapshot = { type: 'system', subtype: 'local_command', uuid: 'same', sessionId: 'session', timestamp: at(1), content: nativeContext };
  f.file('p/a.jsonl', [assistant('a', at(1), [1, 2, 3, 4]), snapshot,
    { ...snapshot, content: nativeContext.replace('35.1k', '35.2k') },
    { ...snapshot, uuid: 'duplicate-category', content: nativeContext + '\nSystem prompt: 2k tokens' },
    { ...snapshot, uuid: 'future', timestamp: TO },
    { ...snapshot, uuid: 'valid', timestamp: at(3) }]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1); assert.equal(r.total.totalTokens, 10);
  assert.equal(r.context.snapshots, 1);
  assert.equal(r.context.diagnostics.conflicts, 1);
  assert.equal(r.context.diagnostics.invalid, 1);
  assert.equal(r.context.roles.owner_other.latest.at, at(3));
});

test('latest native context compares mixed timestamp precision chronologically', t => {
  const f = fixture(t);
  const snapshot = { type: 'system', subtype: 'local_command', sessionId: 'session', cwd: '/owner/repo', content: nativeContext };
  f.file('p/a.jsonl', [
    { ...snapshot, uuid: 'earlier', timestamp: at(1) },
    { ...snapshot, uuid: 'later', timestamp: '2026-11-01T01:00:00.999Z', content: nativeContext.replace('35.1k', '35.2k') },
  ]);
  const latest = analyze(f.options).report.context.roles.owner_other.latest;
  assert.equal(latest.at, '2026-11-01T01:00:00.999Z');
  assert.equal(latest.categories.messages, 35200);
});

test('native context rejects fractional, missing and out-of-window counts without accepting user prose', t => {
  const f = fixture(t);
  const invalid = [
    nativeContext.replace('81.2k/1m', '9007199254740992/10000000000000000'),
    nativeContext.replace('81.2k/1m', '9007199254740992/1m'),
    nativeContext.replace('81.2k/1m', '81.2k/0'),
    nativeContext.replace('81.2k/1m', '2m/1m'),
    nativeContext.replace('System prompt: 2k', 'System prompt: 1.2'),
    nativeContext.replace('System prompt: 2k', 'System prompt: 2m'),
    nativeContext.replace('System prompt: 2k tokens (0.2%)\n', ''),
    nativeContext.replace('Auto-compact window: 1m', 'Auto-compact window: 0'),
  ];
  f.file('p/a.jsonl', invalid.map((content, i) => ({ type: 'system', subtype: 'local_command', content,
    uuid: 'bad-' + i, sessionId: 'session', timestamp: at(1) })));
  const r = analyze(f.options).report;
  assert.equal(r.context.snapshots, 0);
  // The entry without any System prompt label is not a recognized /context observation.
  assert.equal(r.context.diagnostics.invalid, invalid.length - 1);
  const g = fixture(t);
  g.file('p/a.jsonl', [
    { type: 'user', subtype: 'local_command', uuid: 'user', timestamp: at(1), content: nativeContext, message: { content: nativeContext } },
    { type: 'attachment', subtype: 'local_command', uuid: 'attachment', timestamp: at(1), content: nativeContext },
    { type: 'system', subtype: 'informational', uuid: 'info', timestamp: at(1), content: nativeContext },
    { type: 'system', subtype: 'local_command', uuid: 'null', timestamp: at(1), content: null },
  ]);
  const rr = analyze(g.options).report;
  assert.deepEqual(rr.context, { snapshots: 0, roles: {}, diagnostics: { invalid: 0, limit: 0, conflicts: 0 }, interpretation: r.context.interpretation });
});

test('models, commands, cwd and IDs cannot become arbitrary report keys or text', t => {
  const f = fixture(t); const secret = 'PRIVATE-SENTINEL-DO-NOT-EMIT';
  const a = assistant(secret, at(1), [1, 0, 0, 2], { sessionId: secret, cwd: '/owner/' + secret, model: 'claude-opus-' + secret, content: [tool(secret, 'mcp__' + secret, 'echo ' + secret)] });
  f.file('private-' + secret + '/a.jsonl', [a, result(secret, at(2), secret)]);
  const text = JSON.stringify(analyze(f.options).report);
  assert.ok(!text.includes(secret)); assert.ok(!text.includes(f.home)); assert.ok(text.includes('"other"'));
});

test('tool rules are lexical, bounded, and do not execute hostile input', () => {
  const examples = [
    ['Bash', 'cd "/path with spaces" && X=1 env -i rtk proxy gh pr view 1', 'gh'],
    ['Bash', '~/.local/bin/fleet-caveman recover deadbeef', 'recover'],
    ['Bash', 'git diff -- file', 'diff'],
    ['Bash', 'cargo test', 'cargo'],
    ['Bash', 'fleet context', 'context'],
    ['Bash', 'echo "gh pr checks --watch"', 'other'],
    ['mcp__private', 'anything', 'other'],
    ['Glob', '', 'search'],
  ];
  for (const [name, command, expected] of examples) assert.equal(toolOf(name, { command }).category, expected);
  assert.deepEqual(toolOf('Bash', { command: 'while true; do sleep 3; done' }).marks, ['polling_loop_candidate']);
});

test('future tool results, conflicting results and unmatched results are explicit', t => {
  const f = fixture(t);
  f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 2], { content: [tool('x', 'Read'), tool('later', 'Read')] }), result('x', at(2), 'one'), result('x', at(3), 'two'), result('later', TO, 'future'), result('unknown', at(3), 'orphan')]);
  const r = analyze(f.options).report; assert.equal(r.tools.read.serializedContentBytes, 0);
  assert.equal(r.coverage.diagnostics.resultConflict, 1); assert.equal(r.coverage.diagnostics.toolResultMissing, 1); assert.equal(r.coverage.diagnostics.unmatchedResult, 1);
});

test('snapshot excludes incomplete tail; replay survives appends and ignores new files', t => {
  const f = fixture(t); const path = f.file('p/a.jsonl', [assistant('a', at(1), [2, 0, 0, 1])]); writeFileSync(path, '{"unfinished":', { flag: 'a' });
  const first = analyze(f.options); assert.equal(first.report.coverage.tailBytesExcluded, 14); assert.equal(first.report.coverage.status, 'partial');
  const manifest = join(f.home, 'manifest.json'); writeFileSync(manifest, JSON.stringify(first.manifest));
  writeFileSync(path, '"later"}\n' + JSON.stringify(assistant('later', at(2), [3, 0, 0, 1])) + '\n', { flag: 'a' });
  f.file('new/a.jsonl', [assistant('new', at(3), [4, 0, 0, 1])]);
  assert.deepEqual(analyze({ ...f.options, replay: manifest }).report, first.report);
});

test('changed, missing, short, escaping, symlink or forged replay sources fail hard', t => {
  for (const mode of ['changed', 'missing', 'short', 'escape', 'symlink', 'forged']) {
    const f = fixture(t); const path = f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); const original = readFileSync(path);
    const first = analyze(f.options); const mp = join(f.home, 'manifest.json');
    if (mode === 'changed') writeFileSync(path, original.toString().replace('"input_tokens":1', '"input_tokens":2'));
    if (mode === 'missing') rmSync(path);
    if (mode === 'short') writeFileSync(path, '');
    if (mode === 'escape') first.manifest.files[0].relative = '../outside.jsonl';
    if (mode === 'symlink') { rmSync(path); const other = join(f.home, 'outside.jsonl'); writeFileSync(other, original); symlinkSync(other, path); }
    if (mode === 'forged') first.manifest.files[0].tailBytesExcluded = 'PRIVATE-SENTINEL';
    writeFileSync(mp, JSON.stringify(first.manifest));
    assert.throws(() => analyze({ ...f.options, replay: mp }), Error, mode);
  }
});

test('limits and malformed/Unicode input expose partial coverage without silent zero', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 2]), assistant('b', at(2), [1, 0, 0, 2]), assistant('c', at(3), [1, 0, 0, 2])]);
  let r = analyze({ ...f.options, limits: { identities: 2 } }).report;
  assert.equal(r.total.calls, 2); assert.equal(r.coverage.diagnostics.identityLimit, 1); assert.equal(r.coverage.status, 'partial');
  writeFileSync(join(f.projects, 'p/b.jsonl'), Buffer.from([0xff, 10]));
  r = analyze(f.options).report; assert.equal(r.coverage.diagnostics.invalidUtf8, 1);
  f.file('nested/a/b/c/d/e/f/g/h/i.jsonl', [assistant('deep', at(3), [1, 0, 0, 2])]);
  assert.equal(analyze(f.options).report.coverage.enumeration.depthLimit, 1);
});

test('symlink sources/directories and FIFO neighbors are skipped without blocking', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const outside = join(f.home, 'outside'); mkdirSync(outside); writeFileSync(join(outside, 'secret.jsonl'), JSON.stringify(assistant('secret', at(1), [999, 0, 0, 1])) + '\n');
  symlinkSync(outside, join(f.projects, 'linked'));
  symlinkSync(join(outside, 'secret.jsonl'), join(f.projects, 'secret.jsonl'));
  const fifo = join(f.projects, 'fifo.jsonl'); assert.equal(spawnSync('mkfifo', [fifo]).status, 0);
  const r = analyze(f.options).report; assert.equal(r.total.calls, 1); assert.equal(r.coverage.enumeration.symlinkSkipped, 2); assert.equal(r.coverage.enumeration.nonregularSkipped, 1);
});

test('an interrupted failed file cannot contribute calls absent from the pinned manifest', t => {
  const f = fixture(t); const path = f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); writeFileSync(path, 'x'.repeat(3000), { flag: 'a' });
  assert.throws(() => analyze({ ...f.options, limits: { lineBytes: 1024 } }));
});

test('daemon completed/start rotations use the actual sink format, with no fictitious rotated-colon zero', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const log = join(f.home, 'daemon.log');
  writeFileSync(log, [
    '2026-11-01T01:00:00.000Z fleet: thread t rotated (150003)',
    '2026-11-01T01:00:01.000Z fleet: interlocutor s rotated (160000)',
    '2026-11-01T01:00:02.000Z fleet: thread t rotates: 150003 tokens',
    '2026-11-01T01:00:03.000Z fleet: thread t woken: checks-passed',
    '2026-11-01T01:00:04.000Z fleet: thread t sleeping: waits on its workers',
    'private unparseable line', '',
  ].join('\n'));
  const r = analyze({ ...f.options, daemonLog: log }).report;
  assert.deepEqual(r.daemon, { rotationsCompleted: 2, rotationsStarted: 1, wakes: 1, sleeps: 1, unparseableLines: 1 });
});

test('CLI refuses unsafe output, preserves sentinel victim, requires closed flags and strict UTC', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const victim = join(f.home, 'victim'); mkdirSync(victim); writeFileSync(join(victim, 'report.json'), 'OWNER');
  const link = join(f.home, 'link'); symlinkSync(victim, link);
  assert.equal(cli(f, link).status, 1); assert.equal(readFileSync(join(victim, 'report.json'), 'utf8'), 'OWNER');
  const publicDir = join(f.home, 'public'); mkdirSync(publicDir, { mode: 0o755 }); assert.equal(cli(f, publicDir).status, 1);
  const repo = join(f.home, 'repo'); mkdirSync(repo); mkdirSync(join(repo, '.git'));
  assert.equal(cli(f, join(repo, 'out')).status, 1);
  const inside = join(f.projects, 'output'); assert.equal(cli(f, inside).status, 1);
  const out = join(f.home, 'invalid');
  assert.equal(cli(f, out, ['toString', 'value']).status, 2);
  assert.equal(cli(f, out, ['--from', FROM]).status, 2);
  assert.equal(utc('2026-02-30T00:00:00Z'), null);
  assert.equal(utc('2026-11-01T01:00:00+01:00'), null);
  assert.equal(utc('2026-11-01T00:00:00.000Z'), Date.parse(FROM));
});

test('CLI writes only private fixed aggregate artifacts and repeat requires a new directory', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 2, 3, 4])]); const out = join(f.home, 'out');
  const first = cli(f, out); assert.equal(first.status, 0, first.stderr);
  assert.equal(statSync(out).mode & 0o777, 0o700);
  assert.deepEqual(readdirSync(out).sort(), ['manifest.json', 'report.json']);
  for (const n of ['manifest.json', 'report.json']) assert.equal(statSync(join(out, n)).mode & 0o777, 0o600);
  assert.equal(cli(f, out).status, 1);
  const replay = cli(f, join(f.home, 'replay'), ['--replay', join(out, 'manifest.json')]);
  assert.equal(replay.status, 0, replay.stderr);
  assert.deepEqual(JSON.parse(readFileSync(join(out, 'report.json'))), JSON.parse(readFileSync(join(f.home, 'replay/report.json'))));
});

test('unsafe integer arithmetic refuses rather than silently rounding weighted counters', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [Number.MAX_SAFE_INTEGER, 0, 0, 1])]);
  assert.throws(() => analyze(f.options), /overflow/);
});

test('invalid record shapes and timestamp types are explicit, including array-shaped timestamps', t => {
  const f = fixture(t);
  f.file('p/a.jsonl', [null, [], 42, true,
    { type: 'assistant', timestamp: at(1), message: [] },
    assistant('badtime', [at(1)], [1, 0, 0, 1]),
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 0);
  assert.equal(r.coverage.diagnostics.nonobjectRecord, 4);
  assert.equal(r.coverage.diagnostics.missingMessage, 1);
  assert.equal(r.coverage.diagnostics.invalidTimestamp, 1);
  assert.deepEqual(roleOf(null, f.home), { role: 'unknown', root: 'unknown' });
  assert.deepEqual(roleOf('', f.home), { role: 'unknown', root: 'unknown' });
  assert.equal(roleOf(f.home + '/.local/share/fleet/exchange', f.home).role, 'exchange');
  assert.equal(roleOf(f.home + '/.local/share/fleet/projects/p/threads/id', f.home).role, 'project_coordinator');
});

test('lexical categories refuse neighboring commands and do not confuse executables with arguments', () => {
  for (const command of ['git status', 'node diff', 'fleet rename', 'echo context']) assert.equal(toolOf('Bash', { command }).category, 'other');
});

test('replay accepts only the specified relative JSONL namespace and real parent directories', t => {
  const f = fixture(t); const source = f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const first = analyze(f.options); const mp = join(f.home, 'manifest.json');
  writeFileSync(join(f.projects, 'p/a.txt'), readFileSync(source));
  for (const name of ['/p/a.jsonl', 'p/../p/a.jsonl', 'p/./a.jsonl', 'p//a.jsonl', 'p/a.txt']) {
    const m = structuredClone(first.manifest); m.files[0].relative = name; writeFileSync(mp, JSON.stringify(m));
    assert.throws(() => analyze({ ...f.options, replay: mp }), Error, name);
  }
  const outside = join(f.home, 'outside'); mkdirSync(outside); writeFileSync(join(outside, 'a.jsonl'), readFileSync(source)); symlinkSync(outside, join(f.projects, 'redirect'));
  const m = structuredClone(first.manifest); m.files[0].relative = 'redirect/a.jsonl'; writeFileSync(mp, JSON.stringify(m));
  assert.throws(() => analyze({ ...f.options, replay: mp }), /unsafe/);
});

test('replay rejects inconsistent numeric metadata and oversized manifest envelopes', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); const first = analyze(f.options); const mp = join(f.home, 'manifest.json'); const bytes = first.manifest.files[0].bytes;
  const invalid = [
    { initialBytes: String(bytes + 1), tailBytesExcluded: 1 },
    { initialBytes: bytes - 1, tailBytesExcluded: -1 },
    { initialBytes: 64 * 1024 ** 2 + 1, tailBytesExcluded: 64 * 1024 ** 2 + 1 - bytes },
    { initialBytes: bytes + 3, tailBytesExcluded: 0 },
    { bytes: -1, initialBytes: 0, tailBytesExcluded: 1 },
    { sha256: 'not-a-digest' },
  ];
  for (const patch of invalid) {
    const m = structuredClone(first.manifest); Object.assign(m.files[0], patch); writeFileSync(mp, JSON.stringify(m));
    assert.throws(() => analyze({ ...f.options, replay: mp }));
  }
  writeFileSync(mp, ' '.repeat(16 * 1024 ** 2) + JSON.stringify(first.manifest));
  assert.throws(() => analyze({ ...f.options, replay: mp }), /unsafe-manifest/);
});

test('selected source roots must be absolute directories, not symlink aliases', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); const alias = join(f.home, 'alias'); symlinkSync(f.projects, alias);
  const homeAlias = join(f.home, 'home-alias'); symlinkSync(f.home, homeAlias);
  for (const suffix of ['', '/', '///', '/.']) {
    assert.throws(() => analyze({ ...f.options, projects: alias + suffix }), /unsafe-root/, 'projects' + suffix);
    assert.throws(() => analyze({ ...f.options, home: homeAlias + suffix }), /unsafe-root/, 'home' + suffix);
  }
  assert.deepEqual(analyze({ ...f.options, home: f.home + '///', projects: f.projects + '///' }).report, analyze(f.options).report);
  for (const key of ['home', 'projects']) assert.throws(() => analyze({ ...f.options, [key]: '' }), /unsafe-root/);
  const relative = f.projects.slice(1);
  // A relative spelling resolving to the same directory must still be refused.
  const cwd = process.cwd();
  try { process.chdir('/'); assert.throws(() => analyze({ ...f.options, projects: relative })); } finally { process.chdir(cwd); }
});

test('replay cannot add a daemon log outside its original cohort', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const first = analyze(f.options); const manifest = join(f.home, 'manifest.json'); writeFileSync(manifest, JSON.stringify(first.manifest));
  const log = join(f.home, 'daemon.log'); writeFileSync(log, '2026-11-01T01:00:00.000Z fleet: thread t rotated (123)\n');
  assert.throws(() => analyze({ ...f.options, replay: manifest, daemonLog: log }));
});

test('falsy or nonobject replay manifests never fall back to current discovery', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const captured = analyze(f.options); const manifest = join(f.home, 'manifest.json'); writeFileSync(manifest, JSON.stringify(captured.manifest));
  f.file('p/b.jsonl', [assistant('b', at(2), [1, 0, 0, 1])]);
  assert.equal(analyze({ ...f.options, replay: manifest }).report.total.calls, 1);
  for (const value of [null, false, 0, '', [], true, 1, 'x']) {
    writeFileSync(manifest, JSON.stringify(value));
    assert.throws(() => analyze({ ...f.options, replay: manifest }));
    const run = cli(f, join(f.home, 'out-' + String(value).replace(/[^a-z0-9]/gi, 'x')), ['--replay', manifest]);
    assert.equal(run.status, 1); assert.equal(run.stdout, '');
  }
  assert.throws(() => analyze({ ...f.options, replay: '' }));
});

test('an explicit falsy log member is invalid replay metadata, not log absence', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); const captured = analyze(f.options);
  const path = join(f.home, 'manifest.json');
  for (const log of [null, false, 0, '']) {
    writeFileSync(path, JSON.stringify({ ...captured.manifest, log }));
    assert.throws(() => analyze({ ...f.options, replay: path }));
  }
});

test('output refuses an empty source root itself and leaves it untouched', t => {
  const f = fixture(t); chmodSync(f.projects, 0o700);
  assert.equal(cli(f, f.projects).status, 1); assert.deepEqual(readdirSync(f.projects), []);
  assert.equal(cli(f, join(f.home, 'sibling')).status, 0);
});
test('output refuses a case alias under nonempty source on case-insensitive filesystems', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const variant = f.projects.replace(/projects$/, 'PROJECTS');
  let same = false;
  try { same = statSync(variant).ino === statSync(f.projects).ino && statSync(variant).dev === statSync(f.projects).dev; } catch {}
  if (!same) { t.skip('case-sensitive filesystem'); return; }
  assert.equal(cli(f, join(variant, 'newout')).status, 1);
  assert.deepEqual(readdirSync(f.projects), ['p']);
});
test('trailing slash keeps the named output directory instead of writing its parent', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const parent = join(f.home, 'private'); mkdirSync(parent, { mode: 0o700 }); const target = join(parent, 'named');
  const run = cli(f, target + '/'); assert.equal(run.status, 0, run.stderr);
  assert.deepEqual(readdirSync(parent), ['named']); assert.ok(statSync(join(target, 'report.json')).isFile());
});

test('replay home, root, interval and explicit log path bind to operator-approved values', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const log = join(f.home, 'daemon.log'); writeFileSync(log, '2026-11-01T01:00:00.000Z fleet: thread t woken: checks-passed\n2026-11-02T00:00:00.000Z fleet: thread t rotated (123)\n');
  const first = analyze({ ...f.options, daemonLog: log }); assert.equal(first.report.daemon.wakes, 1); assert.equal(first.report.daemon.rotationsCompleted, 0);
  const mp = join(f.home, 'manifest.json');
  for (const patch of [{ home: '/unapproved' }, { root: '/unapproved' }, { from: at(1) }, { to: '2026-11-03T00:00:00Z' }]) {
    writeFileSync(mp, JSON.stringify({ ...first.manifest, ...patch }));
    assert.throws(() => analyze({ ...f.options, daemonLog: log, replay: mp }));
  }
  writeFileSync(mp, JSON.stringify(first.manifest));
  assert.throws(() => analyze({ ...f.options, replay: mp }));
  const other = join(f.home, 'other.log'); writeFileSync(other, '');
  assert.throws(() => analyze({ ...f.options, daemonLog: other, replay: mp }));
  assert.deepEqual(analyze({ ...f.options, daemonLog: log, replay: mp }).report, first.report);
});

test('conflicting tool parents and notification identities are excluded, coherent neighbors survive', t => {
  const f = fixture(t);
  f.file('p/a.jsonl', [
    assistant('a', at(1), [1, 0, 0, 1], { content: [tool('x', 'Read'), tool('good', 'Read')] }),
    assistant('b', at(2), [1, 0, 0, 1], { content: [tool('x', 'Read')] }),
    result('x', at(3), 'bad'), result('good', at(3), 'ok'), result('good', at(3), 'ok'),
    { type: 'user', timestamp: at(3), uuid: 'n', message: { content: '<task-notification>one' } },
    { type: 'user', timestamp: at(4), uuid: 'n', message: { content: 'fleet: worker update two' } },
    { type: 'user', timestamp: at(4), uuid: 'valid', message: { content: '<task-notification>three' } },
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.tools.read.serializedContentBytes, 2); assert.equal(r.coverage.diagnostics.toolConflict, 1);
  assert.equal(r.notifications.task_notification, 1); assert.equal(r.notifications.worker_update, 0); assert.equal(r.coverage.diagnostics.notificationConflict, 1);
});

test('file, total-byte, complete-line and file-count budgets expose bounded partial results', t => {
  const f = fixture(t); const valid = f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  const large = join(f.projects, 'p/large.jsonl'); writeFileSync(large, ''); truncateSync(large, 64 * 1024 ** 2 + 1);
  let r = analyze(f.options).report; assert.equal(r.total.calls, 1); assert.equal(r.coverage.enumeration.sourceTooLarge, 1);
  rmSync(large); f.file('p/b.jsonl', [assistant('b', at(2), [1, 0, 0, 1])]);
  r = analyze({ ...f.options, limits: { bytes: statSync(valid).size } }).report; assert.equal(r.total.calls, 1); assert.equal(r.coverage.enumeration.byteLimit, 1);
  r = analyze({ ...f.options, limits: { files: 1 } }).report; assert.equal(r.total.calls, 1); assert.equal(r.coverage.enumeration.fileLimit, 1);
  writeFileSync(valid, '"' + 'x'.repeat(1000) + '"\n', { flag: 'a' });
  r = analyze({ ...f.options, limits: { lineBytes: 512 } }).report; assert.equal(r.total.calls, 2); assert.equal(r.coverage.diagnostics.lineLimit, 1);
});

test('an explicitly empty daemon-log path is invalid in the exported API', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]);
  assert.throws(() => analyze({ ...f.options, daemonLog: '' }));
});

test('invalid present requests cannot masquerade as missing; null plus valid still merges', t => {
  for (const requestId of ['r'.repeat(257), 12345, '']) {
    const f = fixture(t), a = assistant('a', at(1), [1, 0, 0, 2], { requestId }); f.file('p/a.jsonl', [a, { ...a, timestamp: at(2), requestId: 'valid' }]);
    const r = analyze(f.options).report; assert.equal(r.total.calls, 0); assert.equal(r.identities.conflictsExcluded, 1); assert.equal(r.coverage.diagnostics.invalidRequestId, 1);
  }
  const f = fixture(t), a = assistant('a', at(1), [1, 0, 0, 2], { requestId: null }); f.file('p/a.jsonl', [a, { ...a, timestamp: at(2), requestId: 'valid' }]);
  assert.equal(analyze(f.options).report.total.calls, 1);
});
test('unsupported session breakdowns are omitted instead of reporting a false zero', t => {
  const f = fixture(t); f.file('p/a.jsonl', [assistant('a', at(1), [1, 0, 0, 1])]); const r = analyze(f.options).report;
  assert.equal(r.total.sessions, 1); assert.equal(r.roles.owner_other.sessions, 1);
  for (const g of [...Object.values(r.models), ...Object.values(r.days), ...Object.values(r.chains), ...Object.values(r.roles.owner_other.models)]) assert.ok(!Object.hasOwn(g, 'sessions'));
});
test('canonical path tie-break uses the whole path before its numeric offset', t => {
  const f = fixture(t), a = assistant('a', at(1), [1, 0, 0, 1], { cwd: f.home + '/Library/Application Support/fleet/exchange', sessionId: 'primary' });
  f.file('p/a.jsonl', [a]); f.file('p/a.jsonl-copy.jsonl', [{ ...a, sessionId: 'copy', cwd: '/owner/repo', isSidechain: true }]);
  const r = analyze(f.options).report; assert.equal(r.roles.exchange.calls, 1); assert.equal(r.chains.main.calls, 1);
});

test('multi-chunk lines, oversized lines across chunks and incomplete tails hash exact complete prefixes', t => {
  const f = fixture(t);
  const big = JSON.stringify(result('t1', at(2), 'z'.repeat(200 * 1024))) + '\n';
  const oversized = '"' + 'o'.repeat(300 * 1024) + '"\n';
  const first = JSON.stringify(assistant('a', at(1), [10, 0, 0, 5], { content: [tool('t1', 'Read', '')] })) + '\n';
  const last = JSON.stringify(assistant('b', at(3), [1, 0, 0, 2])) + '\n';
  const tail = '{"incomplete":';
  const path = join(f.projects, 'p/chunked.jsonl');
  mkdirSync(join(path, '..'), { recursive: true });
  const prefix = first + big + oversized + last;
  writeFileSync(path, prefix + tail);
  const { report, manifest } = analyze({ ...f.options, limits: { lineBytes: 256 * 1024 } });
  const expectedHash = createHash('sha256').update(prefix).digest('hex');
  assert.equal(report.total.calls, 2);
  assert.equal(report.tools.read.results, 1);
  assert.equal(report.tools.read.serializedContentBytes, 200 * 1024);
  assert.equal(report.coverage.diagnostics.lineLimit, 1);
  assert.equal(manifest.files[0].bytes, Buffer.byteLength(prefix));
  assert.equal(manifest.files[0].tailBytesExcluded, Buffer.byteLength(tail));
  assert.equal(manifest.files[0].sha256, expectedHash);
});

test('empty string model stays valid under other and conflicts when mixed with another model', t => {
  const f = fixture(t);
  f.file('p/a.jsonl', [
    assistant('empty', at(1), [1, 0, 0, 2], { model: '' }),
    assistant('mixed', at(2), [1, 0, 0, 2], { model: '' }),
    assistant('mixed', at(3), [1, 0, 0, 3], { model: 'claude-opus-5-5' }),
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1);
  assert.equal(r.models.other.calls, 1);
  assert.equal(r.identities.conflictsExcluded, 1);
});

test('long model names use bounded digests without colliding with raw prefixed names', t => {
  const f = fixture(t);
  const longA = 'm'.repeat(512) + 'a';
  const longB = 'm'.repeat(512) + 'b';
  const digestA = createHash('sha256').update(longA).digest('hex');
  f.file('p/a.jsonl', [
    assistant('same', at(1), [1, 0, 0, 2], { model: longA }),
    assistant('same', at(2), [1, 0, 0, 3], { model: longA }),
    assistant('diff', at(3), [1, 0, 0, 2], { model: longA }),
    assistant('diff', at(4), [1, 0, 0, 3], { model: longB }),
    assistant('collision', at(5), [1, 0, 0, 2], { model: longA }),
    assistant('collision', at(6), [1, 0, 0, 3], { model: 'h:' + digestA }),
  ]);
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 1);
  assert.equal(r.models.other.calls, 1);
  assert.equal(r.identities.conflictsExcluded, 2);
});

test('lone surrogates in model names normalize identically across the 128-char digest threshold', t => {
  const f = fixture(t);
  for (const pad of [0, 127, 128]) {
    const prefix = 'm'.repeat(pad);
    const id = 'sur-' + pad;
    f.file(`p/s${pad}.jsonl`, [
      assistant(id, at(1), [1, 0, 0, 2], { model: prefix + '\ud800' }),
      assistant(id, at(2), [1, 0, 0, 3], { model: prefix + '\ufffd' }),
    ]);
  }
  const r = analyze(f.options).report;
  assert.equal(r.total.calls, 3);
  assert.equal(r.identities.conflictsExcluded, 0);
});
