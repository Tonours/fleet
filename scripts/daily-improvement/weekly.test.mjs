import test from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { DatabaseSync } from 'node:sqlite';
import { auditWindowFor, readDecisions, sampleDecisions, runWeekly } from './weekly.mjs';
import { fixture } from './test-helpers.mjs';
import { privateDir, readJson } from './state.mjs';

const day = '2026-11-08';
const window = { from: '2026-11-02T00:00:00.000Z', to: '2026-11-09T00:00:00.000Z' };
const decision = (i, fields = {}) => ({ id: `question-${i}`, kind: 'automatic-reply', at: '2026-11-05T12:00:00.000Z', by: 'interlocutor', summary: `Question ${i}`, answer: 'yes', source: { table: 'questions', id: String(i) }, ...fields });

function database(t) {
  const home = fixture(t), state = privateDir(join(home, '.local/share/fleet-improvement'));
  const path = join(privateDir(join(home, 'Library/Application Support/fleet')), 'fleet.sqlite');
  const db = new DatabaseSync(path);
  db.exec(`CREATE TABLE proposals (id TEXT PRIMARY KEY, summary TEXT, status TEXT, decided_at TEXT, decided_via TEXT, external_ref TEXT);
    CREATE TABLE questions (id TEXT PRIMARY KEY, from_thread TEXT, project TEXT, text TEXT, status TEXT, answered_at TEXT, answered_by TEXT, answer_key TEXT, answer_text TEXT, session_id TEXT, created_at TEXT);
    CREATE TABLE threads (id TEXT PRIMARY KEY, project TEXT NOT NULL, slug TEXT NOT NULL, repo TEXT, created_at TEXT NOT NULL, session_id TEXT, branch TEXT);
    CREATE TABLE sessions (id TEXT PRIMARY KEY, thread TEXT, started_at TEXT);
    CREATE TABLE pr_autofix (repo TEXT, number INTEGER, passes INTEGER, head TEXT, state TEXT, delivered INTEGER, claimed_at INTEGER, updated_at TEXT, thread TEXT);`);
  t.after(() => db.close());
  return { config: { home, state }, db, path };
}

test('the audit captures the last closed UTC week, including late runs and year boundaries', () => {
  assert.deepEqual(auditWindowFor(day), window);
  assert.deepEqual(auditWindowFor('2026-11-09'), window);
  assert.deepEqual(auditWindowFor('2026-11-14'), window);
  assert.deepEqual(auditWindowFor('2026-11-15'), { from: '2026-11-09T00:00:00.000Z', to: '2026-11-16T00:00:00.000Z' });
  assert.deepEqual(auditWindowFor('2027-01-03'), { from: '2026-12-28T00:00:00.000Z', to: '2027-01-04T00:00:00.000Z' });
  assert.throws(() => auditWindowFor('2026-02-30'), /invalid-day/);
});

test('a seeded sample is distinct, order independent, and excludes both sides of its seven-day window', () => {
  const rows = Array.from({ length: 30 }, (_, i) => decision(i));
  const sampled = sampleDecisions(rows, window);
  assert.equal(sampled.decisions.length, 5);
  assert.equal(new Set(sampled.decisions.map(x => x.id)).size, 5);
  assert.equal(sampled.available, 30);
  assert.deepEqual(sampleDecisions([...rows].reverse(), window), sampled);
  assert.notDeepEqual(sampled.decisions.map(x => x.id), rows.slice(0, 5).map(x => x.id));
  const outside = [decision('old', { at: '2026-11-01T23:59:59.999Z' }), decision('future', { at: window.to }), decision('invalid', { at: 'invalid' })];
  assert.deepEqual(sampleDecisions([...outside, ...rows, ...rows], window), sampled);
  const boundary = sampleDecisions([decision('from', { at: window.from }), ...outside], window);
  assert.deepEqual(boundary.decisions.map(x => x.id), ['question-from']);
  assert.equal(boundary.available, 1);
});

test('read-only Fleet records distinguish autonomous decisions from owner actions and undelivered claims', t => {
  const { config, db, path } = database(t);
  const proposal = db.prepare('INSERT INTO proposals VALUES (?, ?, ?, ?, ?, ?)');
  proposal.run('p', 'Approve repair', 'done', '2026-11-03T12:00:00Z', 'interlocutor', null);
  for (const by of ['cli', 'board', 'slack', 'owner', null]) proposal.run(String(by), 'Human approval', 'done', '2026-11-03T12:00:00Z', by, null);
  proposal.run('reject', 'Rejected', 'rejected', '2026-11-03T12:00:00Z', 'interlocutor', null);
  const question = db.prepare('INSERT INTO questions (id, text, status, answered_at, answered_by, answer_key, answer_text) VALUES (?, ?, ?, ?, ?, ?, ?)');
  question.run('q', 'Choose a repair', 'answered', '2026-11-04T12:00:00Z', 'thread:worker', 'yes', 'Use the verified repair');
  question.run('human', 'Owner answer', 'answered', '2026-11-04T12:00:00Z', 'owner', 'yes', null);
  question.run('old', 'Old answer', 'answered', '2026-10-01T12:00:00Z', 'interlocutor', 'yes', null);
  const pass = db.prepare('INSERT INTO pr_autofix VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)');
  const at = Date.parse('2026-11-05T12:00:00Z');
  pass.run('Tonours/fleet', 42, 2, 'a'.repeat(40), 'fixing', 1, at, '2026-11-10T12:00:00Z', 'worker');
  pass.run('Tonours/fleet', 43, 1, 'b'.repeat(40), 'fixing', 0, at, '2026-11-05T12:00:00Z', null);
  pass.run('Tonours/fleet', 44, 0, 'c'.repeat(40), 'clean', 1, at, '2026-11-05T12:00:00Z', null);
  pass.run('Tonours/fleet', 45, 2, 'd'.repeat(40), 'exhausted', 1, at, '2026-11-05T12:00:00Z', 'worker');
  const before = readFileSync(path);
  const rows = readDecisions(config, window);
  assert.deepEqual(rows.map(x => x.kind).sort(), ['autofix-pass', 'automatic-reply', 'decider-approval']);
  assert.equal(rows.find(x => x.kind === 'autofix-pass').url, 'https://github.com/tonours/fleet/pull/42');
  assert.equal(rows.find(x => x.kind === 'autofix-pass').at, new Date(at).toISOString());
  assert.equal(rows.find(x => x.kind === 'automatic-reply').answer, 'Use the verified repair');
  assert.deepEqual(readFileSync(path), before);
});

test('weekly artifacts keep fewer than five honestly, have working private links, and survive replay without rereading Fleet', t => {
  const { config } = database(t); let reads = 0;
  const source = () => { reads++; return [decision(1), decision(2), decision(1)]; };
  const audit = runWeekly(config, day, source);
  assert.equal(audit.status, 'completed'); assert.equal(audit.available, 2); assert.equal(audit.decisions.length, 2);
  assert.deepEqual(audit.window, window); assert.equal(audit.coverage, 'fleet-records-partial');
  for (const row of audit.decisions) {
    assert.ok(row.url.startsWith('file://'));
    const path = fileURLToPath(row.url);
    assert.ok(existsSync(path)); assert.equal(statSync(path).mode & 0o777, 0o600);
    assert.equal(readJson(path).id, row.id);
  }
  assert.deepEqual(runWeekly(config, '2026-11-12', () => { throw Error('must not reread'); }), audit);
  assert.equal(reads, 1); assert.deepEqual(readJson(join(config.state, 'audit.json')), audit);
  assert.equal(runWeekly(config, '2026-11-15', () => []).decisions.length, 0);
});

test('an older week replayed after a newer one never rewinds the dashboard pointer', t => {
  const { config } = database(t);
  const newer = runWeekly(config, '2026-11-15', () => []);
  const older = runWeekly(config, day, () => [decision(1)]);
  assert.notEqual(older.week, newer.week);
  assert.deepEqual(readJson(join(config.state, 'audit.json')), newer);
});

test('missing or incompatible Fleet data is unavailable, coded, and retried without freezing an empty week', t => {
  const state = fixture(t), config = { home: state, state };
  const unavailable = runWeekly(config, day);
  assert.equal(unavailable.status, 'unavailable'); assert.equal(unavailable.reason, 'audit-source-unavailable');
  assert.equal(existsSync(join(state, 'Library/Application Support/fleet/fleet.sqlite')), false);
  const retry = runWeekly(config, day, () => [decision(1)]);
  assert.equal(retry.status, 'completed'); assert.equal(retry.decisions.length, 1);
  const other = database(t); other.db.exec('DROP TABLE questions');
  assert.equal(runWeekly(other.config, day).reason, 'audit-source-unavailable');
  const failed = runWeekly({ state: fixture(t) }, day, () => { throw Error('private /path or SQL details'); });
  assert.equal(failed.reason, 'audit-source-unavailable');
});

test('five selected decisions retain their own proof link and the next week changes the seeded order', t => {
  const config = { state: fixture(t) };
  const rows = Array.from({ length: 20 }, (_, i) => decision(i));
  const audit = runWeekly(config, day, () => rows);
  assert.equal(audit.decisions.length, 5); assert.equal(audit.available, 20);
  for (const row of audit.decisions) {
    assert.ok(row.url); assert.equal(row.url, row.evidenceUrl);
    assert.equal(readJson(fileURLToPath(row.url)).id, row.id);
  }
  const nextRows = rows.map(row => ({ ...row, at: '2026-11-12T12:00:00Z' }));
  const next = runWeekly(config, '2026-11-15', () => nextRows);
  assert.notDeepEqual(next.decisions.map(row => row.id), audit.decisions.map(row => row.id));
});

test('a late first run captures the closed week its key names, never the current one', t => {
  const config = { state: fixture(t) };
  const audit = runWeekly(config, '2026-11-12', () => [decision('old', { at: '2026-11-05T23:59:59.999Z' }), decision('recent', { at: '2026-11-12T12:00:00Z' })]);
  assert.equal(audit.week, '2026-11-09');
  assert.deepEqual(audit.window, window);
  assert.deepEqual(audit.decisions.map(row => row.id), ['question-old']);
  assert.deepEqual(runWeekly(config, '2026-11-14', () => { throw Error('must not reread'); }), audit);
});

test('exceeding a source limit reports coded unavailable coverage instead of truncating the population', t => {
  const { config, db } = database(t);
  db.exec('BEGIN');
  const insert = db.prepare('INSERT INTO questions (id, text, status, answered_at, answered_by, answer_key, answer_text) VALUES (?, ?, ?, ?, ?, ?, ?)');
  for (let i = 0; i <= 10000; i++) insert.run(String(i), 'Question', 'answered', '2026-11-04T12:00:00Z', 'interlocutor', 'yes', null);
  db.exec('COMMIT');
  const audit = runWeekly(config, day);
  assert.equal(audit.status, 'unavailable'); assert.equal(audit.reason, 'audit-source-limit');
  assert.equal(audit.available, undefined);
});

function factoryTables(db, tables) {
  for (const table of tables) {
    const file = new URL(`../../crates/fleet/src/storage/db/${table}.sql`, import.meta.url);
    db.exec(readFileSync(file, 'utf8'));
  }
}

test('a factory order source over its limit leaves the week open for a retry', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies']);
  db.exec(`WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 10001)
    INSERT INTO factory_orders SELECT i, 'request', 'project', 'fix', '/checkout', 'worker',
      'normal', '{}', 'digest', 'delivered', 1, '2026-10-25', '${window.from}' FROM n`);

  const audit = runWeekly(config, day);
  assert.equal(audit.status, 'unavailable');
  assert.equal(audit.reason, 'audit-source-limit');
  assert.equal(existsSync(join(config.state, 'weeks', audit.week, 'audit.json')), false);

  db.exec("DELETE FROM factory_orders WHERE id = '10001'");
  const retry = runWeekly(config, day);
  assert.equal(retry.status, 'completed');
  assert.deepEqual(retry.factory.orders, { delivered: 10000, abandoned: 0 });
});

test('a learning source over its limit leaves the week open', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies']);
  db.exec(`INSERT INTO factory_orders VALUES ('revised', 'request', 'project', 'fix',
    '/checkout', 'worker', 'normal', '{}', 'digest', 'delivered', 1, '2026-10-25', '${window.from}')`);
  factoryTables(db, ['order_branch', 'learning']);
  db.exec(`WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i < 10001)
    INSERT INTO factory_learning(order_id, kind, body, recorded_at)
      SELECT 'revised', 'outcome', '{"outcome":"clear","cause":"unknown"}', '${window.from}' FROM n`);

  const audit = runWeekly(config, day);
  assert.equal(audit.status, 'unavailable');
  assert.equal(audit.reason, 'audit-source-limit');
  assert.equal(existsSync(join(config.state, 'weeks', audit.week, 'audit.json')), false);
});

test('the frozen audit counts factory activity independently from its sample and excludes private text', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies']);
  const question = db.prepare("INSERT INTO questions (id, text, status, answered_at, answered_by, answer_key) VALUES (?, 'Example', 'answered', ?, 'interlocutor', 'yes')");
  for (let i = 0; i < 9; i++) question.run(String(i), window.from);
  const expected = sampleDecisions(readDecisions(config, window), window);
  const order = db.prepare(`INSERT INTO factory_orders VALUES (?, 'private request', 'private project', 'fix',
    '/private/checkout', 'worker', 'normal', '{}', 'digest', ?, 1, '2026-10-25', ?)`);
  order.run('private id', 'delivered', window.from);
  order.run('b', 'abandoned', '2026-11-08T23:59:59.999Z');
  order.run('c', 'delivered', window.to);
  order.run('d', 'building', null);
  db.exec(`INSERT INTO factory_studies(orders, status, started_at, ended_at) VALUES
    ('[]', 'complete', '2026-10-30', '${window.from}'),
    ('[]', 'failed', '${window.from}', '2026-11-04'),
    ('[]', 'complete', '2026-11-08', '${window.to}'),
    ('[]', 'running', '2026-11-08', NULL);
    INSERT INTO threads (id, project, slug, repo, created_at) VALUES ('worker', 'private project', 'fix', '/private/checkout', '${window.from}');
    INSERT INTO factory_improvements VALUES
    ('i1', 1, '{"target":"private project","slug":"fix"}', 'started', 'private id', '${window.from}'),
    ('i2', 1, '{}', 'dismissed', NULL, '2026-11-05'),
    ('i3', 1, '{}', 'started', 'later', '${window.to}'),
    ('i4', 3, '{}', 'open', NULL, NULL),
    ('i5', 1, '{"target":"private project","slug":"fix"}', 'started', 'worker', '${window.from}');`);
  // Upgrading recovers the order launch. Both decisions count once and the
  // weekly report keeps the original work ids and checkout private.
  factoryTables(db, ['order_branch', 'learning']);
  const launches = db.prepare("SELECT improvement FROM factory_learning WHERE kind='launch'").all();
  assert.deepEqual(launches.map(row => row.improvement), ['i1']);
  const fact = db.prepare('INSERT INTO factory_learning(order_id, improvement, kind, body, recorded_at) VALUES (?, ?, ?, ?, ?)');
  const record = (kind, body, at = '2026-11-05') =>
    fact.run(kind === 'outcome' ? 'private id' : null, kind === 'outcome' ? null : kind === 'dismiss' ? 'i2' : 'i1', kind, JSON.stringify(body), at);
  record('outcome', { outcome: 'clear', cause: 'unknown' });
  record('outcome', { outcome: 'escaped', cause: 'plan', restart: 'private id' });
  record('outcome', { outcome: 'unknown', cause: 'unknown' }, window.to);
  record('dismiss', { reason: 'costly' });
  record('activate', {});
  record('report', { data: { summary: { status: 'no_gain' }, prompt: 'private prompt' } });
  record('verdict', { value: 'helped', finding: 'private text' });
  record('verdict', { value: 'ineffective', finding: 'private note' });
  const result = runWeekly(config, day);
  assert.equal(result.available, 9);
  assert.deepEqual(result.decisions.map(row => row.id), expected.decisions.map(row => row.id));
  const { orders, studies, proposed, decisions, learning } = result.factory;
  assert.deepEqual(orders, { delivered: 1, abandoned: 1 });
  assert.deepEqual(studies, { complete: 1, failed: 1 });
  assert.equal(proposed, 4);
  assert.deepEqual(decisions, { started: 2, dismissed: 1 });
  assert.deepEqual(learning.outcomes, { corrected: 0, reverted: 0, escaped: 1, clear: 0, unknown: 0 });
  assert.equal(learning.restarts, 1);
  assert.equal(learning.causes.plan, 1);
  assert.equal(learning.dismissals.costly, 1);
  assert.equal(learning.activated, 1);
  assert.equal(learning.reports.no_gain, 1);
  assert.deepEqual(learning.verdicts, { helped: 0, ineffective: 1, harmed: 0, inconclusive: 0 });
  assert.doesNotMatch(JSON.stringify(result.factory), /private|worker/);
  record('verdict', { value: 'harmed' });
  assert.deepEqual(runWeekly(config, '2026-11-10'), result);
});

test('missing factory tables and unrecognized observations never zero-fill or lose the decision sample', t => {
  const { config, db } = database(t);
  factoryTables(db, ['order_studies']);
  const audit = runWeekly(config, day);
  assert.equal(audit.status, 'completed');
  assert.deepEqual(audit.factory, { orders: null, studies: { complete: 0, failed: 0 }, proposed: 0,
    decisions: { started: 0, dismissed: 0 }, learning: null });
  factoryTables(db, ['orders', 'order_branch', 'learning']);
  db.exec(`INSERT INTO factory_studies(orders, status, started_at, ended_at) VALUES ('[]', 'complete', '2026-11-09', '2026-11-10');
    INSERT INTO factory_improvements VALUES ('i', 1, '{}', 'started', 'w', '2026-11-10');
    INSERT INTO factory_learning(improvement, kind, body, recorded_at) VALUES ('i', 'verdict', '{"value":"private future value"}', '2026-11-10');`);
  const next = runWeekly(config, '2026-11-15');
  assert.equal(next.status, 'completed');
  assert.equal(next.factory.learning, null);
  assert.equal(next.factory.proposed, 1);
  assert.doesNotMatch(JSON.stringify(next), /private future/);
});

test('before schema 109 only the known dismissals contribute to learning', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies']);
  db.exec(`INSERT INTO factory_studies(orders, status, started_at, ended_at) VALUES ('[]', 'complete', '2026-11-01', '2026-11-01');
    INSERT INTO factory_improvements VALUES
      ('before', 1, '{}', 'dismissed', NULL, '2026-11-01T23:59:59.999Z'),
      ('private-id', 1, '{"request":"private task"}', 'dismissed', NULL, '2026-11-02T00:00:00.000Z'),
      ('started', 1, '{}', 'started', 'work', '2026-11-03'),
      ('after', 1, '{}', 'dismissed', NULL, '2026-11-09T00:00:00.000Z');`);
  const { decisions, learning } = runWeekly(config, day).factory;
  assert.deepEqual(decisions, { started: 1, dismissed: 1 });
  assert.equal(learning.dismissals.unspecified, 1);
  assert.equal(learning.verdicts, null);
  assert.equal(learning.outcomes, null);
  assert.doesNotMatch(JSON.stringify(learning), /private/);
});

test('upgrading counts a legacy dismissal once, in its decision week, without inventing a reason', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies']);
  db.exec(`INSERT INTO factory_studies(orders, status, started_at, ended_at) VALUES ('[]', 'complete', '2026-11-01', '2026-11-01');
    INSERT INTO factory_improvements VALUES
      ('before', 1, '{}', 'dismissed', NULL, '2026-11-01T23:59:59.999Z'),
      ('legacy', 1, '{}', 'dismissed', NULL, '2026-11-02T00:00:00.000Z'),
      ('after', 1, '{}', 'dismissed', NULL, '2026-11-09T00:00:00.000Z');`);
  factoryTables(db, ['order_branch', 'learning']);
  db.exec(`INSERT INTO factory_improvements VALUES ('new', 1, '{}', 'dismissed', NULL, '2026-11-05');
    INSERT INTO factory_learning(improvement, kind, body, recorded_at) VALUES ('new', 'dismiss', '{"reason":"later"}', '2026-11-05');`);
  const { decisions, learning } = runWeekly(config, day).factory;
  assert.equal(decisions.dismissed, 2);
  assert.equal(learning.dismissals.unspecified, 1);
  assert.equal(learning.dismissals.later, 1);
});

test('setting an improvement aside via the original CLI keeps other evidence measurable', t => {
  const { config, db } = database(t);
  factoryTables(db, ['orders', 'order_studies', 'order_branch', 'learning']);
  db.exec(`INSERT INTO factory_studies(orders, status, started_at, ended_at) VALUES ('[]', 'complete', '2026-11-02', '2026-11-02');
    INSERT INTO factory_improvements VALUES ('i', 1, '{}', 'dismissed', NULL, '2026-11-03');
    INSERT INTO factory_learning(improvement, kind, body, recorded_at) VALUES ('i', 'dismiss', '{"reason":null}', '2026-11-03');`);
  const factory = runWeekly(config, day).factory;
  assert.equal(factory.decisions.dismissed, 1);
  assert.equal(factory.learning.dismissals.unspecified, 1);
  assert.equal(factory.learning.activated, 0);
});
