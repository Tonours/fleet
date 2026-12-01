import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { join } from 'node:path';
import { syncBuiltinESMExports } from 'node:module';
import { runDurable } from './durable.mjs';
import { readJson } from './state.mjs';
import { day, file, fixture } from './test-helpers.mjs';

const phases = ['audit', 'collect', 'judge', 'prepare', 'publish'];

test('Durable preserves the phase error across reopen and the recovery limit', async t => {
  for (const phase of phases) {
    const root = fixture(t), seen = [], reason = phase + '-fixture-failed';
    const handlers = Object.fromEntries(phases.map(p => [p, () => {
      seen.push(p); if (p === phase) throw Error(reason);
    }]));
    for (let attempt = 0; attempt < 5; attempt++) {
      const outcome = await runDurable(root, day, 'pin', handlers);
      assert.equal(outcome.status, 'failed'); assert.equal(outcome.error.message, reason);
    }
    assert.deepEqual(seen, Array.from({ length: 4 }, () => phases.slice(0, phases.indexOf(phase) + 1)).flat());
  }
});

test('Durable retains coded reasons and falls back for other errors', async t => {
  for (const thrown of [Error('effect-unknown'), Error('effect-input-changed'), null, {}, Error(''), SyntaxError('Unexpected token } in /home/x/secret.json'), Error('x'.repeat(65))]) {
    const root = fixture(t);
    const handlers = Object.fromEntries(phases.map(p => [p, () => {
      if (p === 'audit') throw thrown;
      assert.fail('later phase must not run');
    }]));
    const outcome = await runDurable(root, day, 'pin', handlers);
    assert.equal(outcome.status, 'failed');
    assert.equal(outcome.error.message, thrown?.message?.startsWith('effect-') ? thrown.message : 'daily-phase-failed');
  }
});

const failurePath = (root, date = day) => join(root, 'durable', date + '.failure.json');
const throwing = (phase, error) => Object.fromEntries(phases.map(p => [p, () => { if (p === phase) throw error; }]));

test('Durable retains the private cause and exact day/phase without exposing prose in its outcome', async t => {
  for (const phase of phases) {
    const root = fixture(t), message = 'Fixture prose with a private path /fixture/private.json';
    const outcome = await runDurable(root, day, 'pin', throwing(phase, Error(message)));
    assert.equal(outcome.status, 'failed'); assert.equal(outcome.error.message, 'daily-phase-failed');
    assert.ok(!JSON.stringify(outcome).includes(message));
    assert.deepEqual(readJson(failurePath(root)), { day, phase, message });
    assert.equal(fs.statSync(join(root, 'durable')).mode & 0o777, 0o700);
    assert.equal(fs.statSync(failurePath(root)).mode & 0o777, 0o600);
    assert.equal(fs.statSync(failurePath(root)).uid, process.getuid());
  }
});

test('Durable bounds private text to 2000 UTF-16 units without splitting a Unicode character', async t => {
  for (const [message, expected] of [
    ['a'.repeat(1999), 'a'.repeat(1999)],
    ['a'.repeat(2000), 'a'.repeat(2000)],
    ['a'.repeat(2001), 'a'.repeat(2000)],
    ['a'.repeat(1998) + '🛠tail', 'a'.repeat(1998) + '🛠'],
    ['a'.repeat(1999) + '🛠tail', 'a'.repeat(1999)],
    ['🛠'.repeat(2001), '🛠'.repeat(1000)],
  ]) {
    const root = fixture(t);
    await runDurable(root, day, 'pin', throwing('collect', Error(message)));
    const stored = readJson(failurePath(root)).message;
    assert.equal(stored, expected); assert.ok(stored.length <= 2000); assert.ok(stored.isWellFormed());
  }
});

test('Durable normalizes thrown values without invoking arbitrary string conversion or a throwing message getter', async t => {
  const getter = { get message() { throw Error('getter must not escape'); } };
  for (const [error, message, code] of [
    [Error('effect-unknown'), 'effect-unknown', 'effect-unknown'],
    ['Fixture thrown string', 'Fixture thrown string', 'daily-phase-failed'],
    [null, 'daily-phase-failed', 'daily-phase-failed'],
    [Error(''), 'daily-phase-failed', 'daily-phase-failed'],
    [{ message: 7, toString() { assert.fail('must not stringify objects'); } }, 'daily-phase-failed', 'daily-phase-failed'],
    [getter, 'daily-phase-failed', 'daily-phase-failed'],
  ]) {
    const root = fixture(t);
    const outcome = await runDurable(root, day, 'pin', throwing('collect', error));
    assert.equal(outcome.error.message, code);
    assert.deepEqual(readJson(failurePath(root)), { day, phase: 'collect', message });
  }
});

test('Durable atomically replaces a safe existing diagnostic and retains it after a successful retry', async t => {
  const root = fixture(t), path = failurePath(root), alias = join(root, 'old-diagnostic');
  file(path, 'old diagnostic', 0o400); fs.linkSync(path, alias);
  const before = fs.statSync(alias);
  assert.equal((await runDurable(root, day, 'pin', throwing('collect', Error('Fixture cause')))).status, 'failed');
  assert.equal(fs.readFileSync(alias, 'utf8'), 'old diagnostic');
  assert.notEqual(fs.statSync(path).ino, before.ino); assert.equal(fs.statSync(path).mode & 0o777, 0o600);
  const diagnostic = readJson(path);
  assert.equal((await runDurable(root, day, 'pin', throwing(null, null))).status, 'completed');
  assert.deepEqual(readJson(path), diagnostic);
  assert.deepEqual(fs.readdirSync(join(root, 'durable')).filter(x => x.startsWith('.')), []);
});

test('Durable atomic replacement never follows a destination swapped after validation', async t => {
  const root = fixture(t), path = failurePath(root), sentinel = file(join(root, 'sentinel'), 'preserve');
  file(path, 'old diagnostic');
  const original = fs.renameSync; let replacements = 0;
  t.mock.method(fs, 'renameSync', (from, to) => {
    if (to === path) { replacements++; fs.unlinkSync(path); fs.symlinkSync(sentinel, path); }
    return original(from, to);
  });
  syncBuiltinESMExports();
  try {
    await runDurable(root, day, 'pin', throwing('collect', Error('Fixture cause')));
    assert.equal(replacements, 1); assert.equal(fs.readFileSync(sentinel, 'utf8'), 'preserve');
    assert.ok(fs.lstatSync(path).isFile()); assert.equal(fs.statSync(path).mode & 0o777, 0o600);
    assert.deepEqual(readJson(path), { day, phase: 'collect', message: 'Fixture cause' });
  } finally { t.mock.restoreAll(); syncBuiltinESMExports(); }
});

test('Durable keeps diagnostics separate by day and updates only the failed day on retry', async t => {
  const root = fixture(t), nextDay = '2026-11-07';
  await runDurable(root, day, 'pin', throwing('collect', Error('First cause')));
  await runDurable(root, nextDay, 'pin', throwing('judge', Error('Next cause')));
  assert.deepEqual(readJson(failurePath(root)), { day, phase: 'collect', message: 'First cause' });
  assert.deepEqual(readJson(failurePath(root, nextDay)), { day: nextDay, phase: 'judge', message: 'Next cause' });
  await runDurable(root, day, 'pin', throwing('prepare', Error('Retry cause')));
  assert.deepEqual(readJson(failurePath(root)), { day, phase: 'prepare', message: 'Retry cause' });
  assert.deepEqual(readJson(failurePath(root, nextDay)), { day: nextDay, phase: 'judge', message: 'Next cause' });
});

test('Durable rejects unsafe diagnostic targets without masking the phase code or following a symlink', async t => {
  for (const kind of ['symlink', 'dangling-symlink', 'directory', 'fifo', 'mode', 'owner']) {
    const root = fixture(t), path = failurePath(root), sentinel = file(join(root, 'sentinel'), 'preserve');
    fs.mkdirSync(join(root, 'durable'), { mode: 0o700 });
    if (kind === 'symlink' || kind === 'dangling-symlink') fs.symlinkSync(kind === 'symlink' ? sentinel : join(root, 'absent'), path);
    else if (kind === 'directory') fs.mkdirSync(path, { mode: 0o700 });
    else if (kind === 'fifo') {
      const { spawnSync } = await import('node:child_process');
      assert.equal(spawnSync('mkfifo', [path]).status, 0);
    } else file(path, 'preserve', kind === 'mode' ? 0o644 : 0o600);
    if (kind === 'owner') {
      // Exercise the owner refusal even when chown is unavailable to the test user.
      const original = fs.lstatSync;
      t.mock.method(fs, 'lstatSync', (at, ...args) => {
        const st = original(at, ...args);
        if (at === path) st.uid = process.getuid() + 1;
        return st;
      });
      syncBuiltinESMExports();
    }
    try {
      const before = fs.lstatSync(path);
      const outcome = await runDurable(root, day, 'pin', throwing('collect', Error('collect-fixture-failed')));
      assert.equal(outcome.error.message, 'collect-fixture-failed');
      assert.equal(fs.lstatSync(path).ino, before.ino);
      assert.equal(fs.readFileSync(sentinel, 'utf8'), 'preserve');
      if (kind === 'mode' || kind === 'owner') assert.equal(fs.readFileSync(path, 'utf8'), 'preserve');
      fs.rmSync(path, { recursive: true });
      assert.equal((await runDurable(root, day, 'pin', throwing(null, null))).status, 'completed');
    } finally { t.mock.restoreAll(); syncBuiltinESMExports(); }
  }
});

test('Durable rejects symlink, non-directory and unsafe private durable parents', async t => {
  for (const kind of ['symlink', 'file', 'mode', 'owner']) {
    const root = fixture(t), path = join(root, 'durable'), outside = fixture(t);
    if (kind === 'symlink') fs.symlinkSync(outside, path);
    else if (kind === 'file') file(path, 'preserve');
    else fs.mkdirSync(path, { mode: kind === 'mode' ? 0o755 : 0o700 });
    if (kind === 'owner') {
      const original = fs.lstatSync;
      t.mock.method(fs, 'lstatSync', (at, ...args) => {
        const st = original(at, ...args);
        if (at === path) st.uid = process.getuid() + 1;
        return st;
      });
      syncBuiltinESMExports();
    }
    try {
      let calls = 0;
      await assert.rejects(runDurable(root, day, 'pin', { audit: () => { calls++; } }));
      assert.equal(calls, 0); assert.deepEqual(fs.readdirSync(outside), []);
    } finally { t.mock.restoreAll(); syncBuiltinESMExports(); }
  }
});

test('Durable rechecks private parent permissions after a phase throws and still checkpoints its failure', async t => {
  for (const parent of ['', 'durable']) {
    const root = fixture(t), path = failurePath(root), dir = join(root, parent);
    file(path, 'prior diagnostic');
    const handlers = throwing('collect', Error('collect-fixture-failed'));
    handlers.collect = () => { fs.chmodSync(dir, 0o755); throw Error('collect-fixture-failed'); };
    try {
      const outcome = await runDurable(root, day, 'pin', handlers);
      assert.equal(outcome.status, 'failed'); assert.equal(outcome.error.message, 'collect-fixture-failed');
      assert.equal(fs.readFileSync(path, 'utf8'), 'prior diagnostic');
    } finally { fs.chmodSync(dir, 0o700); }
    assert.equal((await runDurable(root, day, 'pin', throwing(null, null))).status, 'completed');
  }
});

test('Durable keeps failure status and retry usable when diagnostic creation or rename fails', async t => {
  for (const operation of ['openSync', 'renameSync']) {
    const root = fixture(t), path = failurePath(root);
    file(path, JSON.stringify({ day, phase: 'audit', message: 'prior diagnostic' }));
    const before = fs.readFileSync(path, 'utf8'), original = fs[operation]; let attempts = 0;
    t.mock.method(fs, operation, (at, ...args) => {
      const diagnostic = operation === 'renameSync' ? args[0] === path : String(at).startsWith(join(root, 'durable') + '/.');
      if (diagnostic) { attempts++; throw Object.assign(Error('fixture persistence failure'), { code: 'EIO' }); }
      return original(at, ...args);
    });
    syncBuiltinESMExports();
    try {
      const outcome = await runDurable(root, day, 'pin', throwing('collect', Error('collect-fixture-failed')));
      assert.equal(outcome.status, 'failed'); assert.equal(outcome.error.message, 'collect-fixture-failed');
      assert.equal(attempts, 1); assert.equal(fs.readFileSync(path, 'utf8'), before);
      assert.deepEqual(fs.readdirSync(join(root, 'durable')).filter(x => x.startsWith('.')), []);
    } finally { t.mock.restoreAll(); syncBuiltinESMExports(); }
    assert.equal((await runDurable(root, day, 'pin', throwing(null, null))).status, 'completed');
  }
});

test('Durable refuses day path escapes before creating durable files', async t => {
  for (const invalid of ['../escape', day + '/../escape', day + '\\escape', '', day + '\n']) {
    const root = fixture(t);
    await assert.rejects(runDurable(root, invalid, 'pin', throwing(null, null)), /invalid-day/);
    assert.deepEqual(fs.readdirSync(root), []);
  }
});
