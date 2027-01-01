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

// A pre-upgrade database can have only some of these tables. An unavailable
// counter is distinct from a measured zero and never changes the sample.
function optional(read) {
  try {
    return read();
  } catch (error) {
    if (error?.message === 'audit-source-limit') throw error;
    return null;
  }
}

function counts(records, field, keys) {
  const result = Object.fromEntries(keys.map(key => [key, 0]));
  for (const row of records) {
    const key = row[field];
    if (typeof key !== 'string' || !Object.hasOwn(result, key)) fail('audit-source-unavailable');
    result[key]++;
  }
  return result;
}

const dismissalReasons = ['fixed', 'false-positive', 'costly', 'alternative', 'later', 'scope', 'unspecified'];

function learningCounts(rows, db, decisions) {
  // On an unmigrated database only the decision itself was recorded.
  // Keep the remaining measures unavailable, including for broken schemas.
  if (!db.prepare("SELECT 1 FROM sqlite_schema WHERE name = 'factory_learning'").get()) {
    if (!decisions?.dismissed) return null;
    const dismissals = counts([], 'reason', dismissalReasons);
    dismissals.unspecified = decisions.dismissed;
    return { outcomes: null, causes: null, restarts: null, dismissals, activated: null, verdicts: null, reports: null };
  }
  // Count revised assessments once, by their last revision *in the week*.
  // Neither free text nor subject identifiers cross the SQLite boundary.
  const facts = rows('factory_learning', 'recorded_at', "kind IN ('outcome','activate','dismiss','verdict','report')", `
    seq = max(seq) OVER (PARTITION BY order_id, improvement, kind) AS latest, kind,
    json_extract(body, '$.outcome') AS outcome, json_extract(body, '$.cause') AS cause,
    json_type(body, '$.restart') = 'text' AS restart, coalesce(json_extract(body, '$.reason'), 'unspecified') AS reason,
    json_extract(body, '$.value') AS verdict, json_extract(body, '$.data.summary.status') AS status`);
  const latest = kind => facts.filter(row => row.latest && row.kind === kind);
  const observations = latest('outcome');
  const dismissals = counts(latest('dismiss'), 'reason', dismissalReasons);
  // Before schema 109 only the decision survived. Exclude every dismissal
  // with an event, even when that event belongs to another audit window.
  dismissals.unspecified += rows('factory_improvements i', 'i.decided_at', `
    i.state = 'dismissed' AND NOT EXISTS (
      SELECT 1 FROM factory_learning l WHERE l.improvement = i.id AND l.kind = 'dismiss'
    )`, '1').length;
  return {
    outcomes: counts(observations, 'outcome', ['corrected', 'reverted', 'escaped', 'clear', 'unknown']),
    causes: counts(observations, 'cause', ['plan', 'execution', 'base', 'ci', 'review', 'changed-request', 'unknown']),
    restarts: observations.filter(row => row.restart).length,
    dismissals,
    activated: latest('activate').length,
    verdicts: counts(latest('verdict'), 'verdict', ['helped', 'ineffective', 'harmed', 'inconclusive']),
    reports: counts(latest('report'), 'status', ['promising', 'inconclusive', 'regressed', 'no_gain']),
  };
}

function factoryCounts(rows, db) {
  const decisions = optional(() => counts(rows('factory_improvements', 'decided_at', '1', 'state'), 'state', ['started', 'dismissed']));
  return {
    orders: optional(() => counts(rows('factory_orders', 'closed_at', '1', 'phase'), 'phase', ['delivered', 'abandoned'])),
    studies: optional(() => counts(rows('factory_studies', 'ended_at', '1', 'status'), 'status', ['complete', 'failed'])),
    proposed: optional(() => rows('factory_improvements JOIN factory_studies ON study = seq', 'ended_at', '1', '1').length),
    decisions,
    learning: optional(() => learningCounts(rows, db, decisions)),
  };
}

function readWeek(config, window) {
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
    return { decisions: [...approvals, ...replies, ...passes], factory: factoryCounts(rows, db) };
  } finally { db.close(); }
}

export function readDecisions(config, window) {
  return readWeek(config, window).decisions;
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

export function runWeekly(config, day, source) {
  const window = auditWindowFor(day), week = weekOf(window.to);
  const dir = privateDir(join(config.state, 'weeks', week)), path = join(dir, 'audit.json');
  let audit;
  if (existsSync(path)) audit = readJson(path);
  else {
    let sample, factory;
    try {
      const data = source ? { decisions: source(config, window), factory: null } : readWeek(config, window);
      sample = sampleDecisions(data.decisions, window);
      factory = data.factory;
    } catch (error) {
      audit = { version: 1, week, window, status: 'unavailable', reason: coded(error?.message, 'audit-source-unavailable') };
    }
    if (!audit) {
      const decisions = sample.decisions.map(row => {
        const proof = join(dir, hash(row.id) + '.json');
        writeJson(proof, row);
        return { id: row.id, kind: row.kind, at: row.at, by: row.by, summary: row.summary, url: row.url ?? pathToFileURL(proof).href, evidenceUrl: pathToFileURL(proof).href };
      });
      audit = { version: 1, week, window, status: 'completed', coverage: 'fleet-records-partial', available: sample.available, decisions, factory };
      writeJson(path, audit, true);
    }
  }
  // A recovered older day never rewinds the dashboard's pointer.
  const pointer = join(config.state, 'audit.json');
  if (!existsSync(pointer) || !(readJson(pointer).week > week)) writeJson(pointer, audit);
  return audit;
}
