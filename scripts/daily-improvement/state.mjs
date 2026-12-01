import { createHash, randomUUID } from 'node:crypto';
import { constants, closeSync, existsSync, fstatSync, fsyncSync, linkSync, lstatSync, openSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { privateDir, readRegular } from '../compress-output.mjs';

export { privateDir, readRegular };
export const hash = value => createHash('sha256').update(typeof value === 'string' || Buffer.isBuffer(value) ? value : JSON.stringify(value)).digest('hex');
export const fail = code => { throw new Error(code); };
// A status reason is a code, never prose that may quote a path or output.
export const coded = (message, fallback) => typeof message === 'string' && /^[a-z0-9-]{1,64}$/.test(message) ? message : fallback;
export const readJson = path => JSON.parse(readRegular(path, 4 * 1024 ** 2).toString());

export function ownedFile(path) {
  const fd = openSync(path, constants.O_RDWR | constants.O_CREAT | constants.O_NOFOLLOW | constants.O_NONBLOCK, 0o600);
  try {
    const st = fstatSync(fd);
    if (!st.isFile() || st.uid !== process.getuid() || (st.mode & 0o077)) fail('unsafe-state-file');
  } finally { closeSync(fd); }
  return path;
}

export function writeJson(path, value, exclusive = false) {
  privateDir(dirname(path));
  writeBytes(path, JSON.stringify(value, null, 2) + '\n', exclusive);
}

export function writeBytes(path, bytes, exclusive = false) {
  const st = lstatSync(path, { throwIfNoEntry: false });
  if (st && (!st.isFile() || st.uid !== process.getuid())) fail('unsafe-artifact');
  if (Buffer.byteLength(bytes) > 4 * 1024 ** 2) fail('artifact-limit');
  const temp = join(dirname(path), '.' + randomUUID());
  const fd = openSync(temp, constants.O_WRONLY | constants.O_CREAT | constants.O_EXCL | constants.O_NOFOLLOW, 0o600);
  try {
    writeFileSync(fd, bytes); fsyncSync(fd);
    if (exclusive) linkSync(temp, path);
    else renameSync(temp, path);
  } finally {
    closeSync(fd);
    if (existsSync(temp)) unlinkSync(temp);
  }
}

export async function withOwner(state, work) {
  privateDir(state);
  const db = new DatabaseSync(ownedFile(join(state, 'owner.sqlite')));
  try {
    db.exec('PRAGMA busy_timeout=0; PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; CREATE TABLE IF NOT EXISTS owner (id INTEGER)');
    return await work();
  } finally { db.close(); }
}

// An intent is an attempt receipt, never evidence that the external call completed.
export async function effectOnce(dir, name, input, run, reconcile = async () => undefined) {
  if (!/^[a-z][a-z0-9-]{0,40}$/.test(name)) fail('effect-name');
  privateDir(dir);
  const intent = join(dir, name + '.intent.json'), result = join(dir, name + '.result.json');
  const inputHash = hash(input);
  if (existsSync(intent)) {
    if (readJson(intent).inputHash !== inputHash) fail('effect-input-changed');
    if (existsSync(result)) {
      const stored = readJson(result);
      if (stored.inputHash !== inputHash) fail('effect-result-changed');
      return stored.value;
    }
    const recovered = await reconcile();
    if (recovered === undefined) fail('effect-unknown');
    writeJson(result, { inputHash, value: recovered }, true);
    return recovered;
  }
  if (existsSync(result)) fail('orphan-effect-result');
  writeJson(intent, { attemptId: randomUUID(), inputHash, at: new Date().toISOString() }, true);
  const value = await run();
  writeJson(result, { inputHash, value }, true);
  return value;
}

export const CATEGORIES = ['context_growth', 'repeated_reads', 'tool_failures', 'review_quality', 'broken_link'];
export const TARGETS = ['docs/operations.md', 'docs/threads.md', 'docs/agents.md', 'skills/fleet/references/output.md'];
export const HISTORY_LIMIT = 100;
export function fingerprint(category, target = '') {
  if (!CATEGORIES.includes(category) || (target && !TARGETS.includes(target))) fail('invalid-action-key');
  return hash(['rubric-1', category, target, category === 'broken_link' ? 'link-repair' : 'investigate']);
}

export function evidenceEligible(evidence, record) {
  if (!record) return true;
  if ((record.history?.length ?? 0) >= HISTORY_LIMIT) return false;
  if (['prepared', 'merged', 'observing'].includes(record.state)) return false;
  if (['review_quality', 'broken_link'].includes(evidence.kind) && record.evidenceId && (evidence.id !== record.evidenceId || (evidence.head ?? null) !== record.sourceHead)) return true;
  return ['verified', 'reverted'].includes(record.state) && record.evidenceHash !== hash(evidence);
}

export function registerActions(state, day, actions, configVersion = '1', evidence = []) {
  const path = join(state, 'actions.json');
  const records = existsSync(path) ? readJson(path) : {};
  for (const action of actions) {
    const key = fingerprint(action.category, action.target);
    const source = evidence.find(x => x.kind === action.category && action.evidence.includes(x.id) && (action.category !== 'broken_link' || x.target === action.target)), previous = records[key];
    if (!previous || (source && evidenceEligible(source, previous))) {
      if (!previous && Object.keys(records).length >= 1000) fail('action-register-full');
      const history = previous ? [...(previous.history ?? []), { day: previous.day, state: previous.state, label: previous.label, evidenceId: previous.evidenceId, sourceHead: previous.sourceHead, validation: previous.validation }] : [];
      records[key] = { day, state: 'proposed', label: 'unverified', rubric: 'rubric-1', configVersion, evidenceId: source?.id ?? null, evidenceHash: source ? hash(source) : null, sourceHead: source?.head ?? null, history, validation: null, rollback: 'close an unmerged draft; revert a merged change through a reviewed PR', ...action };
    }
  }
  writeJson(path, records);
  return records;
}

export function disposition(state, key, next, label) {
  if (!/^[a-f0-9]{64}$/.test(key) || !['rejected', 'observing', 'verified', 'reverted'].includes(next) || !['unverified', 'confirmed', 'refuted'].includes(label)) fail('invalid-disposition');
  const path = join(state, 'actions.json'), records = readJson(path), record = records[key];
  if (!record || (['observing', 'verified', 'reverted'].includes(next) && !['merged', 'observing', 'verified'].includes(record.state))) fail('disposition-transition');
  if (next === 'verified' && label !== 'confirmed') fail('disposition-evidence');
  record.state = next; record.label = label;
  record.validation = { source: 'explicit-operator-disposition', at: new Date().toISOString(), label };
  writeJson(path, records);
  return record;
}
