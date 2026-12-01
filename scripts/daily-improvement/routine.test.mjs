import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { activate, calendar, rollback, stage, verify } from './install.mjs';
import { ownerCommand } from './editor.mjs';
import { idle, launchd, parseJob, withServiceOwner } from './launchd.mjs';
import { DEFAULT, NAME, recorded } from './routine.mjs';
import { hash, readJson, withOwner, writeJson } from './state.mjs';
import { day, file, fixture, plistSlots, printedJob, serviceFixture, source } from './test-helpers.mjs';
import { runDay } from './run.mjs';

process.env.TZ = 'Europe/Paris';
const slots = [{ weekday: 0, hour: 0, minute: 59 }, { weekday: 2, hour: 3, minute: 0 }];
const binaries = { node: process.execPath, pi: '/usr/bin/false', gh: '/usr/bin/false', git: '/usr/bin/false', shell: '/bin/sh' };
const refuses = code => e => e.routineCode === code;
async function installed(t) {
  const home = fixture(t), service = serviceFixture();
  const paths = await stage(source, home, binaries, 'shadow');
  await activate(paths.root, service);
  const config = verify(paths.root), record = readJson(join(paths.state, 'activation.json'));
  const folder = join(record.routine.dir, NAME);
  const invoke = (...args) => ownerCommand(config, paths.root, args, service);
  return { home, service, paths, config, folder, invoke, open: () => invoke('editor', NAME),
    edit: (rev, change) => invoke('edit', NAME, rev, JSON.stringify(change)) };
}

test('registration and description persist through reload, rollback, receipt archival and a new installation', async t => {
  const { home, service, paths, folder, open, edit } = await installed(t);
  const manifest = join(folder, 'routine.json');
  const initial = await open();
  assert.deepEqual(initial, { revision: hash(readFileSync(manifest)), fields: { description: '', slots: DEFAULT } });
  assert.equal(readFileSync(manifest, 'utf8').trimEnd().split('\n').length, 1);
  assert.deepEqual(readdirSync(folder), ['routine.json']);
  const desc = await edit(initial.revision, { description: 'Réviser les sessions' });
  assert.equal(desc.status, 'applied');
  assert.deepEqual(service.calls, ['load']);
  assert.equal((await edit(desc.revision, { description: 'Réviser les sessions' })).status, 'unchanged');
  await assert.rejects(edit(initial.revision, { description: 'stale' }), refuses('conflict'));
  const changed = await edit(desc.revision, { slots: [slots[1], { ...slots[0], weekday: 7 }, slots[0]] });
  assert.deepEqual(changed.fields, { slots, description: desc.fields.description });
  assert.deepEqual(service.job.slots, slots);
  assert.deepEqual(plistSlots(readFileSync(paths.plist, 'utf8')), slots);
  assert.equal((await edit(changed.revision, { slots: [...slots].reverse() })).status, 'unchanged');
  await activate(paths.root, service);
  assert.deepEqual(service.calls, ['load', 'unload', 'load']);
  await rollback(home, service);
  assert.equal(existsSync(manifest), false);
  assert.equal(existsSync(paths.entry), false);
  renameSync(join(paths.state, 'activation.json'), join(paths.state, 'archived.json'));
  const other = await stage(source, home, binaries, 'live');
  await activate(other.root, service);
  assert.deepEqual(service.job.slots, slots);
  const reopened = await ownerCommand(verify(other.root), other.root, ['editor', NAME], service);
  assert.deepEqual(reopened, { fields: changed.fields, revision: changed.revision });
});

test('invalid fields, foreign identity, file drift, lock contention and active jobs refuse before unload', async t => {
  const { home, service, paths, folder, invoke, open, edit } = await installed(t);
  const { revision } = await open();
  for (const change of [{ slots: [] }, { slots: [{ hour: 1, minute: 0 }] }, { slots: [{ hour: 2, minute: 59 }] },
    { slots: [{ hour: '3', minute: 0 }] }, { slots: [{ hour: 3, minute: 60 }] }, { slots: [{ hour: 3, minute: 1, weekday: 8 }] },
    { label: 'else' }, { description: 'x'.repeat(201) }, { description: 'a\nb' }]) await assert.rejects(edit(revision, change), refuses('invalid'));
  await assert.rejects(invoke('editor', 'other'), refuses('unsupported'));
  await assert.rejects(invoke('editor', '../escape'), refuses('invalid'));
  const change = { slots };
  await withOwner(paths.state, async () => {
    assert.equal((await open()).revision, revision);
    await assert.rejects(edit(revision, change), e => e.errcode === 5 || e.routineCode === 'busy');
  });
  for (const changed of [null, { busy: true, slots: DEFAULT }]) {
    service.read = function () { this.read = () => changed; return this.job; };
    await assert.rejects(edit(revision, { description: 'no reload' }), refuses(changed ? 'busy' : 'conflict'));
  }
  service.read = function () { return this.job; };
  service.job.busy = true;
  await assert.rejects(edit(revision, change), refuses('busy'));
  await assert.rejects(rollback(home, service), refuses('busy'));
  service.job.busy = false;
  service.job.slots = slots;
  await assert.rejects(open(), refuses('conflict'));
  service.job.slots = DEFAULT;
  const original = readFileSync(paths.plist);
  file(paths.plist, 'altered plist');
  await assert.rejects(edit(revision, change), refuses('conflict'));
  file(paths.plist, original);
  const path = join(folder, 'routine.json'), bytes = readFileSync(path);
  file(path, JSON.stringify({ ...JSON.parse(bytes), label: 'other' }));
  await assert.rejects(open(), refuses('conflict'));
  file(path, bytes);
  let reads = 0;
  service.now = () => new Date(++reads === 1 ? '2026-11-20T07:50Z' : '2026-11-20T07:56Z');
  await assert.rejects(edit(revision, change), refuses('busy'));
  assert.deepEqual(service.calls, ['load']);
  assert.equal(existsSync(join(paths.state, 'routine-edit.json')), false);
  service.now = () => new Date('2026-11-22T00:52:00+01:00');
  await assert.rejects(edit(revision, change), refuses('busy'));
  assert.equal((await open()).revision, revision);
});

test('launchctl parser requires service path, program, exact arguments and complete calendar descriptors', () => {
  const paths = { entry: '/srv/a b/bin/fleet-improvement', plist: '/srv/a b/job.plist' };
  const job = { slots, busy: false }, output = printedJob(paths, job);
  assert.deepEqual(parseJob(output, paths), job);
  for (const changed of [output.replace('gui/', 'system/'), output.replace('path = /', 'path = /x'),
    output.replace('program = /', 'program = /x'), output.replace('\t\trun\n', '\t\treport\n'),
    output.replace('\tstate =', '\trun interval = 30 seconds\n\tstate ='),
    output.replace('\tstate =', '\tproperties = keepalive | inferred program\n\tstate ='), output.replace('calendarinterval', 'other'), output.replace('"Hour"', '"Day"'), output.replace('"Minute" => 59', '"Minute" => 90')]) {
    assert.throws(() => parseJob(changed, paths), refuses('conflict'));
  }
  assert.equal(parseJob(output.replace('state = not running', 'state = starting'), paths).busy, true);
  assert.throws(() => idle(null, [{ weekday: null, hour: 3, minute: 0 }], 10, new Date('2026-03-29T01:55:00+01:00')), refuses('busy'));
});

test('slot margins use elapsed time at both sides of the exact cutoff', () => {
  const noon = [{ weekday: null, hour: 12, minute: 10 }];
  for (const [margin, minute] of [[10, '00'], [5, '05']]) {
    idle(null, noon, margin, new Date('2026-11-20T12:' + minute + ':00+01:00'));
    assert.throws(() => idle(null, noon, margin, new Date('2026-11-20T12:' + minute + ':00.001+01:00')), refuses('busy'));
  }
});

test('an inherited launchctl descriptor excludes another editor until the surviving child exits', async t => {
  const state = fixture(t);
  let child;
  t.mock.method(launchd, 'read', (_paths, fd) => {
    child = spawn(process.execPath, ['-e', 'process.stdin.resume()'], { stdio: ['pipe', 'ignore', 'ignore', fd] });
  });
  await withServiceOwner(state, launchd, service => service.read({}));
  try {
    await assert.rejects(withServiceOwner(state, launchd, () => assert.fail('still locked')), refuses('busy'));
  } finally {
    const ended = new Promise(resolve => child.once('exit', resolve));
    child.stdin.end();
    await ended;
  }
  assert.equal(await withServiceOwner(state, launchd, () => 'idle'), 'idle');
});

test('bootstrap failure restores the previous service and revision; persistent failure leaves a retryable transaction', async t => {
  const { service, paths, open, edit } = await installed(t);
  const { revision } = await open(), load = service.load;
  service.load = function (...args) { this.load = load; throw Error('fixture bootstrap failed'); };
  await assert.rejects(edit(revision, { slots }), /bootstrap failed/);
  assert.equal((await open()).revision, revision);
  assert.deepEqual(service.job.slots, DEFAULT);
  assert.equal(existsSync(join(paths.state, 'routine-edit.json')), false);
  service.load = () => { throw Error('launchd unavailable'); };
  await assert.rejects(edit(revision, { slots }), error => refuses('recovery')(error) && /Reopen the routine/.test(error.message));
  const pending = await open();
  assert.deepEqual(pending.pendingChanges, { slots });
  service.load = load;
  assert.equal((await edit(pending.revision, pending.pendingChanges)).status, 'applied');
  assert.deepEqual(service.job.slots, slots);
});

test('registration drift during reload keeps recovery evidence and explains reconciliation on save and reopen', async t => {
  const { paths, folder, service, open, edit } = await installed(t);
  const { revision } = await open();
  const manifest = join(folder, 'routine.json');
  const original = readJson(manifest);
  service.load = () => {
    writeJson(manifest, { ...original, description: 'Independent change' });
    throw Error('bootstrap interrupted');
  };
  const reconcile = error => refuses('recovery')(error) && /reconcile the registration/.test(error.message);
  await assert.rejects(edit(revision, { slots }), reconcile);
  await assert.rejects(open(), reconcile);
  assert.equal(readJson(manifest).description, 'Independent change');
  assert.ok(existsSync(join(paths.state, 'routine-edit.json')));
});

test('pending inspection rejects a split live calendar and an absent description-only service', async t => {
  const {paths, folder, service, open} = await installed(t);
  const before = readFileSync(join(folder, 'routine.json'), 'utf8');
  const pending = join(paths.state, 'routine-edit.json');
  const receipt = readJson(join(paths.state, 'activation.json'));
  for (const changes of [{slots}, {description:'new'}]) {
    const after = JSON.stringify({...JSON.parse(before), ...changes}) + '\n';
    writeJson(pending, {root:paths.root, dir:receipt.routine.dir, before, after});
    service.job = changes.slots ? {slots, busy:false} : null;
    await assert.rejects(open(), error => refuses('recovery')(error) && /reconcile the registration/.test(error.message));
  }
  assert.deepEqual(service.calls, ['load']);
});

test('scheduled admissions publish real running and terminal identities, bounded journals and no synthetic history', async t => {
  const { config, folder, paths, home, service, open } = await installed(t);
  const last = join(folder, 'last.json'), journal = join(folder, 'runs.jsonl');
  const readLines = path => readFileSync(path, 'utf8').trim().split('\n').map(line => JSON.parse(line));
  const hooks = { repository: () => 'a'.repeat(40), reviews: () => {
    const running = readJson(last);
    assert.equal(running.state, 'running');
    assert.equal(running.pid, process.pid);
    assert.equal(running.cmd_pid, running.pid);
    assert.equal(running.cmd_born, running.pid_born);
    assert.match(running.pid_born, /\d\d:\d\d:\d\d \d{4}$/);
    throw Error('fixture-review-failed');
  } };
  let scheduled;
  const readJob = service.read;
  service.read = function (...args) {
    scheduled = runDay(config, day, hooks);
    return readJob.apply(this, args);
  };
  await open();
  service.read = readJob;
  assert.equal((await scheduled).status, 'blocked');
  const ended = readJson(last), lines = readLines(journal);
  assert.equal(ended.state, 'failed');
  assert.equal(ended.exit, 1);
  assert.deepEqual(lines.map(x => [x.run, x.state]), [[ended.run, 'failed']]);
  await assert.rejects(recorded(config, () => { throw Error('fixture'); }), /fixture/);
  assert.equal(readLines(journal).length, 2);
  file(journal, readFileSync(journal, 'utf8') + (JSON.stringify(lines[0]) + '\n').repeat(247));
  await recorded(config, () => ({ status: 'completed' }));
  assert.equal(readJson(last).state, 'ok');
  assert.equal(readLines(join(folder, 'runs.1.jsonl')).length, 250);
  await recorded(config, () => ({ status: 'completed' }));
  assert.equal(readLines(journal).length, 1);
  file(join(folder, 'off'), '');
  assert.deepEqual(await recorded(config, () => assert.fail('off')), { status: 'off' });
  assert.equal(readLines(journal).at(-1).reason, 'off');
  const oldLast = readFileSync(last), reg = join(folder, 'routine.json'), oldManifest = readFileSync(reg);
  file(reg, JSON.stringify({ ...JSON.parse(oldManifest), source: 'adopt' }));
  assert.deepEqual(await recorded(config, () => ({ status: 'completed' })), { status: 'completed' });
  assert.deepEqual(readFileSync(last), oldLast);
  file(reg, oldManifest);
  await rollback(home, service);
  assert.deepEqual(readFileSync(last), oldLast);
  await activate(paths.root, service);
  assert.deepEqual(readFileSync(last), oldLast);
  const receipt = join(paths.state, 'activation.json'), legacy = readJson(receipt);
  delete legacy.routine; writeJson(receipt, legacy);
  assert.deepEqual(await recorded(config, () => ({ status: 'completed' })), { status: 'completed' });
  assert.deepEqual(readFileSync(last), oldLast);
});

test('legacy activation receipt upgrades in place and keeps the exact installed plist', async t => {
  const { paths, service, folder, home, open } = await installed(t);
  const receipt = join(paths.state, 'activation.json'), legacy = readJson(receipt);
  delete legacy.routine; writeJson(receipt, legacy);
  rmSync(join(folder, 'routine.json'));
  await assert.rejects(open(), refuses('unsupported'));
  await activate(paths.root, service);
  assert.deepEqual((await open()).fields.slots, DEFAULT);
  assert.equal(readFileSync(paths.plist, 'utf8'), calendar(paths.entry, paths.state));
  assert.deepEqual(service.calls, ['load']);
  await rollback(home, service);
});

test('fixed launcher binds the registry, settles an interrupted verified reload, and keeps operator commands out of history', async t => {
  const home = fixture(t), registry = join(home, 'custom records');
  mkdirSync(registry, { mode: 0o755 });
  const shim = join(home, 'fixture.mjs'), helper = new URL('./test-helpers.mjs', import.meta.url).href;
  // Only this staged, pinned test interpreter installs the fake service adapter.
  file(shim, `import {readFileSync, writeFileSync, existsSync, appendFileSync} from 'node:fs';
    import {join, dirname} from 'node:path'; import {pathToFileURL} from 'node:url';
    import {plistSlots} from ${JSON.stringify(helper)};
    const {launchd} = await import(pathToFileURL(join(dirname(process.argv[1]), 'launchd.mjs')));
    // The real launcher clears TZ. This service fixture simulates a Paris host.
    process.env.TZ = 'Europe/Paris';
    const home=process.env.HOME, live=join(home,'loaded.json');
    launchd.read=()=>JSON.parse(readFileSync(live,'utf8'));
    launchd.now=()=>new Date('2026-11-20T11:00:00Z');
    launchd.unload=()=>{writeFileSync(live,'null');appendFileSync(join(home,'calls'),'unload\\n');};
    launchd.load=p=>{writeFileSync(live,JSON.stringify({slots:plistSlots(readFileSync(p.plist,'utf8')),busy:false}));
      appendFileSync(join(home,'calls'),'load\\n'); if(existsSync(join(home,'crash')))process.exit(82);};`);
  const node = file(join(home, 'test-node'), '#!/bin/sh\nexec "' + process.execPath + '" --import "' + shim + '" "$@"\n', 0o700);
  const paths = await stage(source, home, { ...binaries, node }, 'shadow');
  symlinkSync(join(source, 'scripts/daily-improvement/node_modules'), join(paths.root, 'scripts/daily-improvement/node_modules'));
  const service = serviceFixture();
  const previous = process.env.ETABLI_ROUTINES_DIR;
  try { process.env.ETABLI_ROUTINES_DIR = registry; await activate(paths.root, service); }
  finally {
    if (previous === undefined) delete process.env.ETABLI_ROUTINES_DIR;
    else process.env.ETABLI_ROUTINES_DIR = previous;
  }
  writeFileSync(join(home, 'loaded.json'), JSON.stringify(service.job));
  const entry = (args, dir = registry, status = 0) => {
    const result = spawnSync(paths.entry, args, { env: { ...process.env, ETABLI_ROUTINES_DIR: dir }, encoding: 'utf8' });
    assert.equal(result.status, status, result.stdout + result.stderr);
    return result.stdout && JSON.parse(result.stdout);
  };
  assert.deepEqual(entry(['capabilities']), { routine_editor: 1 });
  assert.equal(entry(['editor', NAME], join(home, 'other'), 1).code, 'conflict');
  assert.equal(existsSync(join(home, 'other')), false);
  const opened = entry(['editor', NAME]);
  const args = ['edit', NAME, opened.revision, JSON.stringify({ slots, description: 'Custom schedule' })];
  await withOwner(paths.state, () => assert.equal(entry(args, registry, 75).code, 'busy'));
  file(join(home, 'crash'), '');
  entry(args, registry, 82);
  rmSync(join(home, 'crash'));
  assert.deepEqual(readJson(join(home, 'loaded.json')).slots, slots);
  const pending = entry(['editor', NAME]);
  assert.deepEqual(pending.pendingChanges, { slots, description: 'Custom schedule' });
  const applied = entry(['edit', NAME, pending.revision, JSON.stringify(pending.pendingChanges)]);
  assert.equal(applied.status, 'applied');
  assert.deepEqual(entry(['editor', NAME]), { fields: applied.fields, revision: applied.revision });
  assert.equal(entry(args, registry, 1).code, 'conflict');
  assert.equal(readFileSync(join(home, 'calls'), 'utf8'), 'unload\nload\n');
  const folder = join(registry, NAME), journal = join(folder, 'runs.jsonl');
  entry(['status']); entry(['report']);
  entry(['decide', '--key', 'invalid'], registry, 1);
  assert.equal(existsSync(journal), false);
  // Existing reports make both admitted invocations deterministic and effect-free.
  const yesterday = new Date(Date.now() - 86400000).toISOString().slice(0, 10);
  writeJson(join(paths.state, 'days', yesterday, 'report.json'), { day: yesterday, status: 'completed' });
  entry(['run'], ''); entry([], '');
  const records = readFileSync(journal, 'utf8').trim().split('\n').map(line => JSON.parse(line));
  assert.deepEqual(records.map(r => r.state), ['ok', 'ok']);
  assert.notEqual(records[0].run, records[1].run);
  assert.equal(readJson(join(folder, 'last.json')).run, records[1].run);
});
