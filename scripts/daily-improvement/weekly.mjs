import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { pathToFileURL } from 'node:url';
import { coded, fail, hash, privateDir, readJson, writeJson } from './state.mjs';

const DAY = 86400000;
const actor = by => typeof by === 'string' && /^(interlocutor|thread:.+|specialist:.+)$/.test(by);

const weekOf = to => {
  const monday = new Date(to);
  monday.setUTCDate(monday.getUTCDate() - (monday.getUTCDay() + 6) % 7);
  return monday.toISOString().slice(0, 10);
};

// Capture the last closed Monday-to-Sunday UTC week before this run, so the
// week key and its window always agree, even after a missed Monday.
export function auditWindowFor(day) {
  const end = new Date(day + 'T00:00:00.000Z');
  if (!/^\d{4}-\d\d-\d\d$/.test(day) || !Number.isFinite(+end) || end.toISOString().slice(0, 10) !== day) fail('invalid-day');
  end.setUTCDate(end.getUTCDate() + 1);
  end.setUTCDate(end.getUTCDate() - (end.getUTCDay() + 6) % 7);
  return { from: new Date(+end - 7 * DAY).toISOString(), to: end.toISOString() };
}

export function readDecisions(config, window) {
  const path = join(config.home, 'Library/Application Support/fleet/fleet.sqlite');
  const db = new DatabaseSync(path, { readOnly: true });
  try {
    db.exec('PRAGMA query_only=ON; BEGIN');
    const rows = (table, at, where, columns) => {
      const values = db.prepare(`SELECT ${columns} FROM ${table} WHERE ${where} AND julianday(${at}) >= julianday(?) AND julianday(${at}) < julianday(?) LIMIT 10001`).all(window.from, window.to);
      if (values.length > 10000) fail('audit-source-limit');
      return values;
    };
    const approvals = rows('proposals', 'decided_at', "decided_via = 'interlocutor' AND status IN ('approved','executing','done','failed','unknown')", 'id, summary, status, decided_at, decided_via')
      .map(row => ({ id: 'proposal-' + row.id, kind: 'decider-approval', at: row.decided_at, by: row.decided_via, summary: row.summary, answer: row.status, source: { table: 'proposals', id: row.id } }));
    const replies = rows('questions', 'answered_at', "status = 'answered' AND answered_by IS NOT NULL AND answered_by <> 'owner'", 'id, text, answered_at, answered_by, answer_key, answer_text')
      .filter(row => actor(row.answered_by))
      .map(row => ({ id: 'question-' + row.id, kind: 'automatic-reply', at: row.answered_at, by: row.answered_by, summary: row.text, answer: row.answer_text ?? row.answer_key, source: { table: 'questions', id: row.id } }));
    // pr_autofix is a current-state table. Only a delivered fixing claim still
    // binds its pass/head to claimed_at; updated_at also moves on later reviews.
    const passes = rows('pr_autofix', "claimed_at / 1000.0, 'unixepoch'", "state = 'fixing' AND delivered = 1 AND passes BETWEEN 1 AND 2", 'repo, number, passes, head, claimed_at, thread')
      .filter(row => /^[\w.-]+\/[\w.-]+$/.test(row.repo) && Number.isSafeInteger(row.number) && row.number > 0 && /^[a-f0-9]{40}$/.test(row.head))
      .map(row => ({ id: `autofix-${row.repo.toLowerCase()}-${row.number}-${row.head}-${row.passes}`, kind: 'autofix-pass', at: new Date(row.claimed_at).toISOString(), by: 'fleet', summary: `${row.repo}#${row.number} · pass ${row.passes}`, url: `https://github.com/${row.repo.toLowerCase()}/pull/${row.number}`, source: { table: 'pr_autofix', repo: row.repo, number: row.number, pass: row.passes, head: row.head, thread: row.thread } }));
    return [...approvals, ...replies, ...passes];
  } finally { db.close(); }
}

export function sampleDecisions(rows, window) {
  const distinct = new Map();
  for (const row of rows) {
    const at = Date.parse(row.at);
    if (!(at >= Date.parse(window.from) && at < Date.parse(window.to))) continue;
    if (!distinct.has(row.id)) distinct.set(row.id, row);
  }
  // Hash ranks give a seeded uniform ordering without depending on query order.
  const decisions = [...distinct.values()].map(row => ({ row, rank: hash(['weekly-audit-1', weekOf(window.to), row.id]) }))
    .sort((a, b) => a.rank.localeCompare(b.rank) || a.row.id.localeCompare(b.row.id)).slice(0, 5).map(x => x.row);
  return { available: distinct.size, decisions };
}

export function runWeekly(config, day, source = readDecisions) {
  const window = auditWindowFor(day), week = weekOf(window.to);
  const dir = privateDir(join(config.state, 'weeks', week)), path = join(dir, 'audit.json');
  let audit;
  if (existsSync(path)) audit = readJson(path);
  else {
    let sample;
    try { sample = sampleDecisions(source(config, window), window); }
    catch (error) {
      audit = { version: 1, week, window, status: 'unavailable', reason: coded(error?.message, 'audit-source-unavailable') };
    }
    if (!audit) {
      const decisions = sample.decisions.map(row => {
        const proof = join(dir, hash(row.id) + '.json');
        writeJson(proof, row);
        return { id: row.id, kind: row.kind, at: row.at, by: row.by, summary: row.summary, url: row.url ?? pathToFileURL(proof).href, evidenceUrl: pathToFileURL(proof).href };
      });
      audit = { version: 1, week, window, status: 'completed', coverage: 'fleet-records-partial', available: sample.available, decisions };
      writeJson(path, audit, true);
    }
  }
  // A recovered older day never rewinds the dashboard's pointer.
  const pointer = join(config.state, 'audit.json');
  if (!existsSync(pointer) || !(readJson(pointer).week > week)) writeJson(pointer, audit);
  return audit;
}
