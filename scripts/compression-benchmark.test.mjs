import assert from 'node:assert/strict';
import { test } from 'node:test';
import { experimentRows, usageOf, decision, assess, claudeArgs, runClaude, validateLot, verifyRecoveryControl, writeArtifact, claim, recordedCall, prepare, provider } from './compression-benchmark.mjs';
import { mkdtempSync, realpathSync, writeFileSync, readFileSync, symlinkSync, linkSync, rmSync, existsSync, chmodSync, mkdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { sha256, fixtures } from './compression-fixtures.mjs';

function temp(t) {
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'fleet-benchmark-test-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  return root;
}

const native = () => [
  { type: 'system', subtype: 'init', claude_code_version: '2.1.312', tools: ['Bash'], apiKeySource: 'none', plugins: [], skills: [], mcp_servers: [] },
  { type: 'result', subtype: 'success', is_error: false, num_turns: 1, modelUsage: { 'claude-sonnet-5-5': {} }, usage: { input_tokens: 2, cache_creation_input_tokens: 11, cache_read_input_tokens: 13, output_tokens: 3 }, result: '{"ok":true}' },
];

test('all 24 result rows are predeclared and arm order rotates', () => {
  const rows = experimentRows(); assert.equal(rows.length, 24);
  assert.ok(rows.every(r => r.status === 'not-run'));
  for (const rep of [0, 1]) for (const id of new Set(rows.map(r => r.case))) assert.equal(new Set(rows.filter(r => r.rep === rep && r.case === id).map(r => r.arm)).size, 3);
  assert.notEqual(rows[0].arm, rows[12].arm);
});

test('usage includes all cache and output buckets without double counting', () => {
  assert.equal(usageOf(native()[1]).total, 29);
  const bad = native()[1]; delete bad.usage.cache_creation_input_tokens;
  assert.throws(() => usageOf(bad), /missing/);
});

test('a recommendation requires all eight complete, correct triplets', () => {
  const rows = experimentRows();
  assert.equal(decision(rows).status, 'insufficient');
  for (const row of rows) Object.assign(row, { status: 'ok', correct: true, usage: { total: row.arm === 'rtk' ? 100 : 90 } });
  assert.deepEqual(decision(rows).eligible, ['caveman', 'both']);
  rows.find(r => r.arm === 'both').correct = false;
  assert.deepEqual(decision(rows).eligible, ['caveman']);
  const duplicate = structuredClone(rows); duplicate[1] = structuredClone(duplicate[0]);
  assert.equal(decision(duplicate).status, 'insufficient');
  rows[0].status = 'error'; assert.equal(decision(rows).status, 'insufficient');
});

test('native assessment rejects unexpected extensions, hooks, model switches and denied recovery', () => {
  assert.equal(assess(native(), { expected: { ok: true } }).correct, true);
  for (const mutate of [
    e => e[0].tools.push('Read'), e => e[0].skills.push('rtk'),
    e => e.push({ type: 'system', subtype: 'hook_started' }),
    e => e[0].apiKeySource = 'apiKeyHelper', e => e[1].num_turns = 4,
    e => e[1].modelUsage.opus = {}, e => e[1].permission_denials = [{ command: 'recover' }],
    e => e.shift(), e => e.pop(), e => e[1].is_error = true,
    e => e[1].subtype = 'error', e => e[0].subtype = 'status',
  ]) { const events = native(); mutate(events); assert.throws(() => assess(events)); }
  assert.throws(() => assess(native(), { version: 'other' }), /version changed/);
  assert.equal(assess(native(), { version: '2.1.312' }).claudeVersion, '2.1.312');
});

test('offline isolation or any failed compression invalidates the entire lot', () => {
  const lot = { isolationUnchanged: true, binaryUnchanged: true, results: fixtures().flatMap(f => ['rtk', 'caveman', 'both'].map(mode => ({ case: f.id, mode, status: 'noop' }))) };
  assert.doesNotThrow(() => validateLot(lot));
  for (const key of ['isolationUnchanged', 'binaryUnchanged']) assert.throws(() => validateLot({ ...lot, [key]: false }), /invalid offline/);
  lot.results[0].status = 'error'; assert.throws(() => validateLot(lot), /compression errors/);
});

test('recovery preflight requires the exact successful invocation and original content', () => {
  const command = '"/node" "/script" recover ' + 'a'.repeat(64);
  const result = { denials: [{ tool_input: { command: 'cat /dev/null' } }] };
  const events = [{ message: { content: [
    { type: 'tool_use', name: 'Bash', id: 'call', input: { command } },
    { type: 'tool_result', tool_use_id: 'call', is_error: false, content: 'raw text' },
  ] } }];
  assert.doesNotThrow(() => verifyRecoveryControl(events, result, command, Buffer.from('raw text\n')));
  assert.throws(() => verifyRecoveryControl([], result, command, Buffer.from('raw text')), /recovery/);
  assert.throws(() => verifyRecoveryControl(events, { denials: [...result.denials, { command }] }, command, Buffer.from('raw text')), /denied-cat/);
  assert.throws(() => verifyRecoveryControl(events, result, command, Buffer.from('different')), /recovery/);
  for (const key of ['type', 'name']) {
    const invalid = structuredClone(events); invalid[0].message.content[0][key] = 'other';
    assert.throws(() => verifyRecoveryControl(invalid, result, command, Buffer.from('raw text')), /recovery/);
  }
  const wrongId = structuredClone(events); wrongId[0].message.content[1].tool_use_id = 'unrelated';
  assert.throws(() => verifyRecoveryControl(wrongId, result, command, Buffer.from('raw text')), /recovery/);
  events[0].message.content[1].is_error = true;
  assert.throws(() => verifyRecoveryControl(events, result, command, Buffer.from('raw text')), /recovery/);
});

test('artifact writes refuse symlinks and never truncate hardlink targets', t => {
  const root = temp(t); const victim = join(root, 'victim'); writeFileSync(victim, 'keep');
  const link = join(root, 'link'); symlinkSync(victim, link);
  assert.throws(() => writeArtifact(link, 'wrong'), /regular file/);
  const hard = join(root, 'hard'); linkSync(victim, hard); writeArtifact(hard, 'artifact');
  assert.equal(readFileSync(victim, 'utf8'), 'keep'); assert.equal(readFileSync(hard, 'utf8'), 'artifact');
  assert.throws(() => prepare({}, root), /new empty/);
});

test('exclusive experiment locks and durable attempt claims refuse duplicate spending', async t => {
  const root = temp(t); const lock = join(root, 'provider.lock');
  claim(lock); assert.throws(() => claim(lock), /EEXIST/);
  await assert.rejects(provider({}, root, '/no-provider'), /EEXIST/);
  const events = join(root, 'events.json'); claim(`${events}.attempt`);
  await assert.rejects(recordedCall(events, '/no-provider', [], root), /EEXIST/);
  assert.equal(existsSync(events), false);
  writeArtifact(events, JSON.stringify({ args: ['same'], events: [] }));
  assert.deepEqual(await recordedCall(events, '/no-provider', ['same'], root), { args: ['same'], events: [] });
  await assert.rejects(recordedCall(events, '/no-provider', ['different'], root), /argv changed/);
  const fresh = join(root, 'fresh.json'); const args = ['-e', 'console.log(JSON.stringify({type:"test-native-event"}))'];
  const run = await recordedCall(fresh, process.execPath, args, root);
  assert.equal(run.code, 0); assert.equal(run.events[0].type, 'test-native-event');
  assert.deepEqual(await recordedCall(fresh, '/no-provider', args, root), run);
});

test('provider refuses public evidence and symlink artifacts before spending', async t => {
  const root = temp(t); chmodSync(root, 0o755);
  await assert.rejects(provider({}, root, '/no-provider'), /0700/);
  chmodSync(root, 0o700);
  const victim = join(root, 'victim'); writeFileSync(victim, 'KEEP');
  symlinkSync(victim, join(root, 'offline.json'));
  await assert.rejects(provider({}, root, '/no-provider'), /ELOOP/);
  assert.equal(readFileSync(victim, 'utf8'), 'KEEP');
});

test('prepare pins the binary, predeclares rows and refuses to reset an experiment', async t => {
  const root = temp(t); const program = join(root, 'filter');
  const source = `#!${process.execPath}\nconst fs=require('node:fs');const a=process.argv.slice(2);const b=a[0]==='compress'||a[0]==='pipe'?fs.readFileSync(0):fs.readFileSync(a[1]);process.stdout.write(b);if(a[0]==='compress')process.stderr.write(JSON.stringify({content_type:'test',tokens_before:1,tokens_after:1})+'\\n');`;
  writeFileSync(program, source, { mode: 0o700 });
  const config = { state: join(root, 'state'), node: process.execPath, script: '/script', rtk: { path: program, version: '1.0.1', sha256: sha256(source) }, engine: { path: program, sha256: sha256(source) } };
  const ownerRtk = join(root, 'owner-rtk');
  mkdirSync(ownerRtk); writeFileSync(join(ownerRtk, '__proto__'), 'tracked');
  const output = join(root, 'evidence'); const lot = prepare(config, output, ownerRtk);
  assert.equal(Object.hasOwn(lot.before, '__proto__'), true);
  assert.equal(lot.results.length, 12); assert.equal(lot.binaryUnchanged, true);
  assert.equal(JSON.parse(readFileSync(join(output, 'provider-rows.json')))[0].sourceSha256, sha256(fixtures()[0].text));
  assert.throws(() => prepare(config, output, ownerRtk), /new empty/);
  const manifestPath = join(output, 'provider-rows.json'); const manifest = JSON.parse(readFileSync(manifestPath));
  const duplicate = structuredClone(manifest); duplicate[1] = duplicate[0]; writeArtifact(manifestPath, JSON.stringify(duplicate));
  await assert.rejects(provider(config, output, '/no-provider'), /invalid frozen row manifest/);
  writeArtifact(manifestPath, JSON.stringify(manifest));
  const payload = join(output, 'log-info.rtk.payload'); const original = readFileSync(payload); writeArtifact(payload, 'tampered');
  await assert.rejects(provider(config, output, '/no-provider'), /prepared payload changed/);
  writeArtifact(payload, original);
  config.rtk.sha256 = '0'.repeat(64);
  assert.throws(() => prepare(config, join(root, 'bad'), ownerRtk), /binary changed before/);
});

test('safe-mode plugin inventory is metadata and must remain identical across arms', () => {
  const events = native(); events[0].plugins = [{ source: 'installed@inventory' }];
  assert.deepEqual(assess(events).pluginInventory, ['installed@inventory']);
  assert.throws(() => assess(events, { pluginInventory: [] }), /inventory changed/);
});

test('invalid JSON is a scored quality failure, retaining its full provider usage', () => {
  const events = native(); events[1].result = 'not JSON';
  const result = assess(events, { expected: { ok: true } });
  assert.equal(result.correct, false); assert.equal(result.usage.total, 29);
  assert.equal(result.answerError, 'answer is not exact JSON');
});

test('fixed provider argv preserves native login and disallows bypass and general tools', () => {
  const args = claudeArgs({ node: '/node', script: '/script' }, 'question');
  for (const value of ['--safe-mode', '--strict-mcp-config', '--no-session-persistence', '--include-hook-events', 'dontAsk', 'none', 'sonnet', 'medium']) assert.ok(args.includes(value));
  assert.ok(!args.includes('--bare')); assert.ok(!args.includes('bypassPermissions'));
  assert.equal(args[args.indexOf('--tools') + 1], 'Bash');
  assert.equal(args[args.indexOf('--allowedTools') + 1], 'Bash("/node" "/script" recover:*)');
});

test('a timeout terminates only the task-owned process group, including a resistant child', async t => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), 'fleet-provider-timeout-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const script = join(root, 'hang.mjs');
  writeFileSync(script, `import {spawn} from 'node:child_process';
const c=spawn(process.execPath,['-e',"process.on('SIGTERM',()=>{});setInterval(()=>{},1000)"],{stdio:'inherit'});
console.log(JSON.stringify({type:'owned-child',pid:c.pid}));
process.on('SIGTERM',()=>{});setInterval(()=>{},1000);`);
  // Both Node processes need time to start on a loaded test runner.
  const result = await runClaude(process.execPath, [script], root, 2_000);
  assert.equal(result.timedOut, true);
  const pid = result.events.find(e => e.type === 'owned-child')?.pid;
  assert.ok(Number.isInteger(pid));
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.throws(() => process.kill(pid, 0), /ESRCH/);
});
