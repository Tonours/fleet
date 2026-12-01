import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, lstatSync, symlinkSync } from 'node:fs';
import { join } from 'node:path';
import { fork } from 'node:child_process';
import { once } from 'node:events';
import { effectOnce, hash, privateDir, readJson, registerActions, disposition, withOwner, writeJson } from './state.mjs';
import { runDurable } from './durable.mjs';
import { action, day, file, fixture } from './test-helpers.mjs';

test('effects are reused and input changes are refused', async t => {
  const root = fixture(t); let calls = 0;
  assert.equal(await effectOnce(root, 'judge', { a: 1 }, () => ++calls), 1);
  assert.equal(await effectOnce(root, 'judge', { a: 1 }, () => ++calls), 1);
  assert.equal(calls, 1);
  await assert.rejects(effectOnce(root, 'judge', { a: 2 }, () => ++calls), /input-changed/);
  assert.equal(lstatSync(join(root, 'judge.intent.json')).mode & 0o777, 0o600);
  assert.equal(readJson(join(root, 'judge.intent.json')).inputHash, hash({ a: 1 }));
});
test('lost result stays unknown or is reconciled, never repeated', async t => {
  const root = fixture(t); let calls = 0;
  await assert.rejects(effectOnce(root, 'create', {}, () => { calls++; throw Error('lost'); }));
  await assert.rejects(effectOnce(root, 'create', {}, () => calls++), /effect-unknown/);
  assert.deepEqual(await effectOnce(root, 'create', {}, () => calls++, () => ({ pr: 1 })), { pr: 1 });
  assert.equal(calls, 1);
});
test('private state and no-follow artifacts reject unsafe neighbors', t => {
  const root = fixture(t), victim = file(join(root, 'victim'), 'unchanged');
  symlinkSync(victim, join(root, 'artifact'));
  assert.throws(() => writeJson(join(root, 'artifact'), {}));
  assert.throws(() => privateDir(join(root, 'artifact/child')));
  assert.equal(lstatSync(victim).size, 9);
});
test('action labels remain unverified until explicit disposition; duplicates survive rejection', t => {
  const root = fixture(t), records = registerActions(root, day, [action()]), key = Object.keys(records)[0];
  assert.equal(records[key].label, 'unverified');
  disposition(root, key, 'rejected', 'refuted');
  assert.equal(registerActions(root, '2026-11-07', [action()])[key].state, 'rejected');
  assert.throws(() => disposition(root, key, 'verified', 'confirmed'));
  records[key].state = 'merged'; writeJson(join(root, 'actions.json'), records);
  disposition(root, key, 'observing', 'unverified');
  disposition(root, key, 'verified', 'confirmed');
  assert.equal(readJson(join(root, 'actions.json'))[key].validation.source, 'explicit-operator-disposition');
});
test('actual Durable SQLite completes phases once and reopens without replay', async t => {
  const root = fixture(t), seen = [], handlers = Object.fromEntries(['audit', 'collect', 'judge', 'prepare', 'publish'].map(p => [p, () => seen.push(p)]));
  assert.equal((await runDurable(root, day, 'pin', handlers)).status, 'completed');
  assert.equal((await runDurable(root, day, 'pin', handlers)).status, 'completed');
  assert.deepEqual(seen, ['audit', 'collect', 'judge', 'prepare', 'publish']);
  await assert.rejects(runDurable(root, day, 'changed', handlers), /day-input-changed/);
});
test('SIGKILL releases owner lock and reopened Durable never repeats a claimed judge', { timeout: 15000 }, async t => {
  const root = fixture(t), childFile = join(root, 'crash.mjs');
  const module = new URL('./state.mjs', import.meta.url).href, durable = new URL('./durable.mjs', import.meta.url).href;
  file(childFile, `import {withOwner,effectOnce} from ${JSON.stringify(module)}; import{runDurable}from${JSON.stringify(durable)};
    await withOwner(${JSON.stringify(root)},()=>runDurable(${JSON.stringify(root)},${JSON.stringify(day)},'crash',{
    audit:async()=>{},collect:async()=>{},judge:()=>effectOnce(${JSON.stringify(join(root, 'effects'))},'judge',{},async()=>{process.send('claimed');await new Promise(()=>{});}),prepare:async()=>{},publish:async()=>{}}));`);
  const child = fork(childFile, [], { execArgv: [], stdio: ['ignore', 'ignore', 'ignore', 'ipc'] });
  t.after(() => child.kill('SIGKILL'));
  await Promise.race([once(child, 'message'), once(child, 'exit').then(() => { throw Error('crash helper exited before claim'); })]);
  const exit = once(child, 'exit'); child.kill('SIGKILL'); await exit;
  let calls = 0;
  const result = await withOwner(root, () => runDurable(root, day, 'crash', { audit: () => {}, collect: () => {}, judge: () => effectOnce(join(root, 'effects'), 'judge', {}, () => calls++), prepare: () => {}, publish: () => {} }));
  assert.equal(result.status, 'failed'); assert.equal(result.error.message, 'effect-unknown'); assert.equal(calls, 0);
  assert.ok(existsSync(join(root, 'effects/judge.intent.json')));
});
