import { spawnSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { constants, closeSync, existsSync, fstatSync, lstatSync, openSync, realpathSync, renameSync, writeSync } from 'node:fs';
import { isAbsolute, join, resolve } from 'node:path';
import { fail, privateDir, readJson, readRegular, writeBytes } from './state.mjs';

export const NAME = 'fleet-improvement';
export const LABEL = 'com.tonours.' + NAME;
export const TZ = 'Europe/Paris';
export const DEFAULT = [{ weekday: null, hour: 9, minute: 0 }];
export const utc = () => new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');

export function refuse(code, message) { throw Object.assign(new Error(message), { routineCode: code }); }
export function conflict() { refuse('conflict', 'The installed routine changed. Reconcile it and reopen the editor.'); }

export function routinesDir(home) {
  const dir = process.env.ETABLI_ROUTINES_DIR || join(home, '.claude/state/routines');
  if (!isAbsolute(dir) || resolve(dir) !== dir) refuse('invalid', 'Use an absolute registry directory.');
  return dir;
}

export function normalize(slots) {
  const invalid = () => refuse('invalid', 'Supply calendar slots with integer hour (0 or 3–23), minute (0–59) and optional weekday (0–7).');
  if (!Array.isArray(slots) || !slots.length) invalid();
  const distinct = new Map();
  for (const slot of slots) {
    if (!slot || Object.keys(slot).some(k => !['hour', 'minute', 'weekday'].includes(k))) invalid();
    const { hour, minute, weekday = null } = slot;
    if (!Number.isInteger(hour) || hour < 0 || hour > 23 || hour === 1 || hour === 2 ||
        !Number.isInteger(minute) || minute < 0 || minute > 59 ||
        (weekday !== null && (!Number.isInteger(weekday) || weekday < 0 || weekday > 7))) invalid();
    const value = { weekday: weekday === 7 ? 0 : weekday, hour, minute };
    distinct.set(JSON.stringify(value), value);
  }
  return [...distinct.values()].sort((a, b) => (a.weekday ?? -1) - (b.weekday ?? -1) || a.hour - b.hour || a.minute - b.minute);
}
export function description(value) {
  if (typeof value !== 'string' || [...value].length > 200 || /[\p{Cc}\p{Cs}\p{Zl}\p{Zp}]/u.test(value)) refuse('invalid', 'Use one line of plain text up to 200 characters.');
  return value;
}

export function manifestBytes(value) {
  const bytes = JSON.stringify(value) + '\n';
  if (Buffer.byteLength(bytes) > 8192) refuse('invalid', 'Use fewer slots to fit the routine manifest.');
  return bytes;
}

export function parseManifest(bytes) {
  try {
    if (typeof bytes !== 'string' || Buffer.byteLength(bytes) > 8192) conflict();
    const m = JSON.parse(bytes);
    if (m.v !== 1 || m.source !== 'native') refuse('unsupported', 'This registration belongs to another producer or version.');
    if (m.name !== NAME || m.label !== LABEL || m.tz !== TZ || typeof m.adopted !== 'string' ||
        !Number.isFinite(Date.parse(m.adopted)) || 'command' in m || 'origin' in m) conflict();
    normalize(m.slots);
    if ('description' in m) description(m.description);
    return m;
  } catch (e) { if (e.routineCode === 'unsupported') throw e; conflict(); }
}

export function registry(dir, create = false) {
  const folder = join(dir, NAME), path = join(folder, 'routine.json');
  for (const parent of [dir, folder]) {
    if (create && !lstatSync(parent, { throwIfNoEntry: false })) privateDir(parent);
    const st = lstatSync(parent, { throwIfNoEntry: false });
    if (!st) return { folder, path, bytes: null };
    if (!st.isDirectory() || st.uid !== process.getuid() || (st.mode & 0o022) || realpathSync.native(parent) !== parent) conflict();
  }
  const st = lstatSync(path, { throwIfNoEntry: false });
  if (!st) return { folder, path, bytes: null };
  if (!st.isFile() || st.uid !== process.getuid() || st.size > 8192) conflict();
  const bytes = readRegular(path, 8192).toString();
  parseManifest(bytes);
  return { folder, path, bytes };
}

function journal(folder, record) {
  const path = join(folder, 'runs.jsonl');
  const fd = openSync(path, constants.O_CREAT | constants.O_APPEND | constants.O_WRONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK, 0o600);
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.uid !== process.getuid() || st.nlink !== 1 || st.size > 256 * 1024) fail('unsafe-journal');
    const line = JSON.stringify(record) + '\n';
    if (writeSync(fd, line) !== Buffer.byteLength(line)) fail('short-journal-write');
  } finally { closeSync(fd); }
  if (readRegular(path, 257 * 1024).toString().split('\n').length > 250) renameSync(path, join(folder, 'runs.1.jsonl'));
}

function startRecord(config) {
  const receipt = readJson(join(config.state, 'activation.json'));
  if (!receipt.routine) return null;
  const { dir } = receipt.routine;
  const { folder, bytes } = registry(dir);
  if (bytes === null || bytes !== receipt.routine.bytes) return null;
  if (existsSync(join(folder, 'off')) || existsSync(join(dir, 'off'))) {
    try { journal(folder, { v: 1, name: NAME, kind: 'skip', reason: 'off', time: utc() }); } catch { /* Still off. */ }
    return { off: true };
  }
  const ps = spawnSync('/bin/ps', ['-o', 'lstart=', '-p', String(process.pid)], { env: { LC_ALL: 'C', TZ: 'UTC' }, encoding: 'utf8' });
  if (ps.status !== 0 || !ps.stdout.trim()) return null;
  const born = ps.stdout.trim().replace(/\s+/g, ' '), started = utc();
  const running = { v: 1, name: NAME, run: started + '-' + process.pid + '-' + randomUUID(), state: 'running', pid: process.pid, pid_born: born,
    started, cmd_pid: process.pid, cmd_born: born, ended: null, exit: null, signal: null, summary: '' };
  writeBytes(join(folder, 'last.json'), JSON.stringify(running) + '\n');
  return { dir, running };
}

function finishRecord({ dir, running }, result) {
  const { folder, bytes } = registry(dir);
  if (bytes === null) return;
  const failed = !result || ['blocked', 'unknown'].includes(result.status);
  const status = ['blocked', 'unknown', 'completed', 'expired'].includes(result?.status) ? result.status : (failed ? 'failed' : 'finished');
  const end = { ...running, state: failed ? 'failed' : 'ok', ended: utc(), exit: failed ? 1 : 0, summary: 'Daily improvement ' + status };
  writeBytes(join(folder, 'last.json'), JSON.stringify(end) + '\n');
  const { run, state, started, ended, exit, signal, summary } = end;
  journal(folder, { v: 1, name: NAME, kind: 'run', run, state, started, ended, exit, signal, summary });
}

// Called inside the daily owner lock. An unavailable registry or an older
// installation must not prevent the original work or change its exit status.
export async function recorded(config, work) {
  let record;
  try { record = startRecord(config); } catch { /* Registry unavailable. */ }
  if (record?.off) return { status: 'off' };
  if (!record) return work();
  let result;
  try { result = await work(); return result; }
  finally {
    try { finishRecord(record, result); } catch { /* Preserve the daily result. */ }
  }
}
