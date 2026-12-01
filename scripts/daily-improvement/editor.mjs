import { existsSync, unlinkSync } from 'node:fs';
import { join } from 'node:path';
import { activeState, calendar, checkReceipt, locations, observed, same, setTarget, verify } from './install.mjs';
import { idle, launchd, withServiceOwner } from './launchd.mjs';
import { NAME, TZ, conflict, description, manifestBytes, normalize, parseManifest, refuse, registry, routinesDir } from './routine.mjs';
import { hash, readJson, writeBytes, writeJson } from './state.mjs';

function changes(text) {
  let value;
  try { value = JSON.parse(text); } catch { /* invalid JSON */ }
  if (!value || typeof value !== 'object' || Array.isArray(value) || Object.keys(value).some(k => !['slots', 'description'].includes(k))) {
    refuse('invalid', 'Pass a JSON object containing only slots and description.');
  }
  if ('slots' in value) value.slots = normalize(value.slots);
  if ('description' in value) description(value.description);
  return value;
}
function updated(bytes, change) {
  const m = JSON.parse(bytes);
  let changed = false;
  if (change.slots && !same(normalize(m.slots), change.slots)) { m.slots = change.slots; changed = true; }
  if ('description' in change && (m.description ?? '') !== change.description) {
    m.description = change.description;
    changed = true;
  }
  return changed ? manifestBytes(m) : bytes;
}
function envelope(bytes) {
  const m = JSON.parse(bytes);
  return { revision: hash(bytes), fields: { slots: normalize(m.slots), description: m.description ?? '' } };
}
function recovery() { refuse('recovery', 'Before editing, reconcile the registration, installed plist and loaded launchd service.'); }
function interrupted(error) {
  if (error.routineCode === 'busy') throw error;
  if (error.routineCode === 'conflict' || error.message === 'installation-target-changed') recovery();
  refuse('recovery', 'Reopen the routine to inspect the interrupted save. Confirm the pending changes if offered.');
}

function definition(paths, bytes) {
  const manifest = parseManifest(bytes);
  return { bytes, manifest, slots: normalize(manifest.slots), plist: { bytes: calendar(paths.entry, paths.state, manifest.slots), mode: 0o600 } };
}

function recognizableService(disk, job, from, to) {
  return [from, to].some(d => same(d.plist, disk) && (!job || same(job.slots, d.slots))) &&
    (Boolean(job) || !same(from.slots, to.slots));
}

// Resume from the actual disk and loaded service. A verified new calendar can
// be published after a crash without a second unload. Only the two definitions
// saved in the transaction are eligible for repair.
function converge(ctx, from, to, margin, begin) {
  const { service, paths, root, dir } = ctx;
  const reg = registry(dir);
  const receipt = readJson(ctx.receipt);
  const disk = observed(paths.plist), job = service.read(paths);
  if (receipt.root !== root || receipt.routine?.dir !== dir || receipt.after.entry.link !== join(root, 'launcher.sh') ||
      !same(observed(paths.entry), receipt.after.entry) ||
      ![from, to].some(d => same(d.plist, receipt.after.plist) && d.bytes === receipt.routine.bytes) ||
      ![from.bytes, to.bytes].includes(reg.bytes) || !recognizableService(disk, job, from, to)) conflict();
  const calendars = [...from.slots, ...to.slots];
  if (begin && (!same(job?.slots, from.slots) || !same(disk, from.plist) || reg.bytes !== from.bytes ||
      receipt.routine.bytes !== from.bytes)) conflict();
  idle(job, calendars, margin, service.now());
  begin?.();
  if (job && !same(job.slots, to.slots)) {
    service.unload(paths);
    if (service.read(paths)) conflict();
  }
  setTarget(paths.plist, to.plist, from.plist, to.plist);
  if (!job || !same(job.slots, to.slots)) service.load(paths);
  const effective = service.read(paths);
  if (!same(effective?.slots, to.slots) || !same(observed(paths.entry), receipt.after.entry) ||
      !same(observed(paths.plist), to.plist) || registry(dir).bytes !== reg.bytes) conflict();
  idle(effective, calendars, 5, service.now());
  writeJson(ctx.receipt, { ...receipt, after: { ...receipt.after, plist: to.plist }, routine: { dir, bytes: to.bytes } });
  writeJson(join(paths.state, 'active.json'), activeState(root, to.manifest));
  if (reg.bytes !== to.bytes) writeBytes(reg.path, to.bytes);
}

function editRoutine(config, root, expected, change, service) {
  const paths = locations(config.home);
  if (config.state !== paths.state || Intl.DateTimeFormat().resolvedOptions().timeZone !== TZ) conflict();
  const receipt = join(paths.state, 'activation.json'), pending = join(paths.state, 'routine-edit.json');
  if (!existsSync(receipt)) refuse('unsupported', 'Activate this native producer before opening its editor.');
  const record = readJson(receipt);
  checkReceipt(paths, record);
  if (!record.routine) refuse('unsupported', 'Upgrade and activate the native producer before editing.');
  const dir = record.routine.dir;
  if (process.env.ETABLI_ROUTINES_DIR && dir !== routinesDir(config.home)) conflict();
  const active = readJson(join(paths.state, 'active.json'));
  if (record.root !== root || active.root !== root || !active.active ||
      record.after.entry.link !== join(root, 'launcher.sh') || !same(observed(paths.entry), record.after.entry)) conflict();
  verify(root);
  const ctx = { paths, root, service, receipt, dir };
  const bytes = registry(dir).bytes;
  if (!bytes) refuse('unsupported', 'The native routine is unregistered.');
  if (existsSync(pending)) {
    const txn = readJson(pending);
    if (txn.root !== root || txn.dir !== dir || ![txn.before, txn.after].includes(bytes)) recovery();
    const from = definition(paths, txn.before), to = definition(paths, txn.after);
    const original = envelope(txn.before), intended = envelope(txn.after);
    const pendingChanges = Object.fromEntries(Object.entries(intended.fields).filter(([key, value]) => !same(original.fields[key], value)));
    if (!Object.keys(pendingChanges).length || updated(txn.before, pendingChanges) !== txn.after ||
        ![from, to].some(d => d.bytes === record.routine.bytes && same(d.plist, record.after.plist))) recovery();
    if (!expected) {
      const disk = observed(paths.plist), live = service.read(paths);
      if (!recognizableService(disk, live, from, to)) recovery();
      return { ...original, pendingChanges };
    }
    if (expected !== original.revision || updated(txn.before, change) !== txn.after) conflict();
    try { converge(ctx, from, to, 10); }
    catch (error) { interrupted(error); }
    unlinkSync(pending);
    return { ...intended, status: 'applied' };
  }
  if (bytes !== record.routine.bytes || (expected && expected !== hash(bytes))) conflict();
  const from = definition(paths, bytes), next = expected ? updated(bytes, change) : bytes;
  const job = service.read(paths);
  if (!same(job?.slots, from.slots) || !same(observed(paths.plist), from.plist) || !same(record.after.plist, from.plist)) conflict();
  if (!expected) return envelope(bytes);
  const to = definition(paths, next);
  idle(job, [...from.slots, ...to.slots], 10, service.now());
  if (next === bytes) return { ...envelope(bytes), status: 'unchanged' };
  writeJson(pending, { root, dir, before: bytes, after: next }, true);
  let applying = false;
  try {
    converge(ctx, from, to, 5, () => { applying = true; });
  } catch (error) {
    if (!applying) { unlinkSync(pending); throw error; }
    // Roll back known partial effects while idle. Preserve evidence whenever
    // the job is busy, drifted, or launchd cannot verify the restoration.
    try {
      const live = service.read(paths);
      if (registry(dir).bytes !== bytes) conflict();
      if (!same(live?.slots, from.slots) || !same(observed(paths.plist), from.plist) ||
          readJson(receipt).routine.bytes !== bytes) converge(ctx, to, from, 5);
      unlinkSync(pending);
    } catch (rollbackError) { interrupted(rollbackError); }
    throw error;
  }
  unlinkSync(pending);
  return { ...envelope(next), status: 'applied' };
}

export async function ownerCommand(config, root, args, service = launchd) {
  const [verb, name, revision, json] = args;
  if (verb === 'capabilities' && args.length === 1) return { routine_editor: 1 };
  if (!['edit', 'editor'].includes(verb) || args.length !== (verb === 'edit' ? 4 : 2) ||
      !/^[a-z0-9-]{1,40}$/.test(name) || (verb === 'edit' && !/^[a-f0-9]{64}$/.test(revision))) {
    refuse('invalid', 'Use editor <name> or edit <name> <revision> <changes-json>.');
  }
  if (name !== NAME) refuse('unsupported', 'Only the registered fleet-improvement routine uses this producer.');
  const change = verb === 'edit' ? changes(json) : null;
  try {
    // Inspecting a routine must leave the admission lock available to its scheduled run.
    if (verb === 'editor') return editRoutine(config, root, null, null, service);
    return await withServiceOwner(config.state, service, locked => editRoutine(config, root, revision, change, locked));
  } catch (error) {
    if (error.errcode === 5) refuse('busy', 'Another producer operation holds the lock. Retry shortly.');
    if (['ENOENT', 'ENOTDIR', 'ELOOP'].includes(error.code)) conflict();
    if (['installation-target-changed', 'installation-pin', 'source-pin', 'foreign-installation', 'installation-symlink-parent'].includes(error.message)) conflict();
    throw error;
  }
}
