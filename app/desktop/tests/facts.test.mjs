import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';

// Playwright loads this file too, and its browsers take this zone: the one of `dates.test.mjs`.
process.env.TZ = 'Europe/Paris';
const { foremost, memberState, pullState, statusText } = await import('../src/facts.ts');

const rust = (file) => readFileSync(new URL('../../../crates/fleet/src/' + file, import.meta.url), 'utf8');
const texts = (source) =>
  [...source.replace(/^\s*\/\/.*$/gm, '').matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(([, text]) => text);
/** Every text of a Rust file is a fact until `others` names it: a new one needs its French words. */
const facts = (file, others) => {
  const all = texts(rust(file));
  for (const text of others) assert.ok(all.includes(text), `« ${text} » has left ${file}`);
  return all.filter((text) => !others.includes(text));
};
/** A fact as the daemon sends it: each value has the form that its place gives it. */
const filled = (text) => text
  // Another fact stands before the dot.
  .replace(/^\{\w+\} · /, '')
  .replace('{plural}', 's')
  .replace(/^\{\w*\}/, '7')
  .replace(/(?<=until )\{\w*\}/, '12 Sept, 08:30')
  .replace(/(?<=^Running |^Done in | after )\{\}/, '3m')
  .replace(/\{\w*\}/g, '4242');
/** No part stays as the daemon wrote it. What follows a fact is said in French or left out. */
const inFrench = (written) => {
  for (const text of written.map(filled)) {
    const fact = text.startsWith(' · ') ? 'Working' + text : text;
    const kept = statusText(fact).split(' · ').filter((part) => fact.split(' · ').includes(part));
    assert.deepEqual(kept, [], fact);
  }
};

test('every fact that the board can write has its French words', () => {
  const written = facts('board/topic.rs', [
    // Titles, names, ids and advice.
    'Needs you', 'Triage', 'In progress', 'Checks', 'In review', 'Done (24 h)', 'Failed / stopped', 'You', 'Unknown',
    'Open question {} escalated to you', 'Decision {} awaits you', 'No current routing evidence', 'fleet', '{}{}', '{}/{}',
    'Members are waiting on different actors', 'oneshot:{}', 'ticket:{}', '{} {}', '{} · {}',
    'le chief conseille {} · ', 'le chief conseille {} ({}) · ',
    // The words of the database.
    ...'unknown open owner awaiting changes-requested approved resolved failed MERGED CLOSED draft merged done'.split(' '),
    ...'discussion closed blocked starting sleeping gone unreadable idle waiting triaging queued shadowed'.split(' '),
    ...'trust asking started stopping skipped stopped ok interrupted'.split(' '), 'no outcome', 'checks {checks}',
    'checks running', 'checks failed', 'awaiting review', 'changes requested', 'ready to merge',
    'approved, waiting for a merge', 'cleanup failed:', 'worktree kept:',
    // What joins a number, a count and a fact.
    '', ' · ', 'PRs', 'threads', '#{number} · {text}', '{count} {unit}', '{count} {unit} · {text}',
  ]);
  assert.ok(written.length > 60, String(written.length));
  inFrench([...written, '{count} PRs', '{count} threads']);
});

test('every fact of a PR in Mes PR has its French words', () => {
  const written = facts('daemon/pr_overview.rs', [
    'To merge', 'Feedback', 'CI / conflicts', 'To announce', 'Waiting for review', 'Drafts and running checks',
    ...'merge feedback blocked announce waiting progress inline approved opened CHANGES_REQUESTED APPROVED'.split(' '),
    ...'BLOCKED REVIEW_REQUIRED CLEAN HAS_HOOKS UNSTABLE UNKNOWN CONFLICTING BEHIND PENDING EXPECTED SUCCESS'.split(' '),
    ...'MERGEABLE slug state repo number url title fact since sinceKind updatedAt head thread forYou key count'.split(' '),
    ...'items readAt total read groups requests author createdAt'.split(' '), '', 's', ' · ',
  ]);
  assert.ok(written.length > 20, String(written.length));
  const [followups] = /impl Followup \{.*?\n\}/s.exec(rust('storage/db/specialist_pr.rs'));
  assert.equal(texts(followups).length, 6);
  inFrench([...written, ...texts(followups)]);
});

test('a fact keeps its values, its number and the reason of a failure', () => {
  for (const [fact, french] of [
    ['#7 · Checks failed', '#7 · CI en échec'],
    ['Checks failed: build +2', 'CI en échec · build +2'],
    ['Failed: harness exited 1', 'En échec · harness exited 1'],
    ['Cleanup failed: disk full', 'Nettoyage en échec · disk full'],
    ['Order factory-3 says when it may ship', 'Pas encore à fusionner, l’ordre factory-3 suit son cours'],
    ['Saved work: uncommitted changes', 'Travail gardé · uncommitted changes'],
    ['Limited until 15:00', 'Quota atteint jusqu’à 15:00'],
    ['Limited until 12 Sept, 08:30', 'Quota atteint jusqu’au 12 sept., 08:30'],
    ['Limited until 1 Jan, 08:30', 'Quota atteint jusqu’au 1er janv., 08:30'],
    ['3 PRs · Checks failed · 2 stalled', '3 PR · CI en échec · 2 sans activité'],
    ['3 threads failed or stopped', '3 fils en échec ou arrêtés'],
    ['Running <1m', 'En cours depuis moins d’une minute'],
    ['Done in 2h', 'Travail terminé en 2 h'],
    ['Failed (timeout) after 1d', 'En échec (timeout) après 1 j'],
    ['1 open review thread', '1 fil de relecture ouvert'],
    ['3 open review threads', '3 fils de relecture ouverts'],
    ['Approved · no checks', 'Approuvée · Aucun contrôle'],
    // The signals of a thread and its note follow the fact. They never take its place.
    ['#7 · Checks failed · last tool Bash 3m ago · wake pending: review · note: Working (4m ago)', '#7 · CI en échec'],
    ['Working · stalled 14 min · last tool Bash', 'En cours · sans activité depuis 14 min'],
    // A newer daemon can say more than this app knows.
    ['Paused by the owner', 'Paused by the owner'],
  ])
    assert.equal(statusText(fact), french);
});

// 10:00 in Paris.
const at = '2026-08-03T08:00:00Z';
const ago = (minutes) => new Date(Date.parse(at) - minutes * 60_000).toISOString();
const member = (over = {}) => ({
  id: 't1', slug: 'export-csv', project: 'web', state: 'working', stage: 'progress', fact: 'Working', base: 'Working',
  note: 'CI au vert, prête à fusionner', session: 's1', wake: null, activity: null, pr: null,
  pane: { agent: null, harness: 'claude', state: 'working' }, ...over,
});
const board = (over = {}) => ({
  at, paused: false, prs: null, sources: [{ name: 'github', stale: false, readAt: ago(1) }],
  needsYou: { questions: { items: [], more: 0 } }, ...over,
});
const github = (minutes) => ({ sources: [{ name: 'github', stale: true, readAt: ago(minutes) }] });
const pull = (number, state = 'OPEN') => ({ number, state, url: `https://github.com/acme/web/pull/${number}` });
const pane = (state) => ({ agent: null, harness: 'claude', state });
/** « Mes PR », with one row in one group. GitHub ignores the case of a repository. */
const listed = (key, number, fact) => ({ prs: { groups: [{ key, items: [{ repo: 'Acme/Web', number, title: 'T', fact }] }] } });
const asking = (...items) => ({ needsYou: { questions: { items, more: 0 } } });
const chief = { base: 'le chief décide', state: 'blocked' };
const state = (over, on) => memberState(member(over), board(on));
const told = (rows, on) => {
  for (const [over, kind, text] of rows) assert.deepEqual(state(over, on), { kind, text }, JSON.stringify(over));
};

test('a member is what its present fact says, never what its note says', () => {
  told([
    [{ base: 'Working' }, 'going', 'En cours'],
    [{ base: '#7 · Checks running', stage: 'checks' }, 'going', 'CI en cours'],
    [{ base: 'Draft PR #7' }, 'going', 'PR en brouillon'],
    [{ base: '#7 · Awaiting review', stage: 'review' }, 'going', 'Attend une relecture'],
    [{ base: 'Finishing after close', pr: pull(7, 'CLOSED') }, 'going', 'PR fermée, l’agent termine'],
    [{ base: 'No agent running', pane: null }, 'going', 'Agent arrêté'],
  ]);
});

test('first, a blocked terminal waits for the owner, even once its PR is merged', () => {
  const blocked = { pane: pane('blocked') };
  told([
    [{ ...blocked, base: 'Pane blocked' }, 'waiting', 'Terminal bloqué'],
    [{ ...blocked, base: '#7 · Checks failed', stage: 'checks' }, 'waiting', 'Terminal bloqué'],
    [{ ...blocked, base: 'Finishing after merge', pr: pull(7, 'MERGED') }, 'waiting', 'Terminal bloqué'],
    [{ ...blocked, base: '#7 · Merged', state: 'resolved', stage: 'done' }, 'waiting', 'Terminal bloqué'],
  ]);
});

test('a question of an agent waits for the owner, and one that the Chief decides does not', () => {
  const asks = { base: 'Answer question', fact: 'le chief décide · checks failed', state: 'blocked' };
  told([
    [asks, 'waiting', 'Attend ta réponse'],
    [{ ...asks, pane: pane('blocked') }, 'waiting', 'Attend ta réponse'],
    // A pause puts the agent to sleep, its question stays open.
    [{ ...asks, state: 'sleeping', pane: null }, 'waiting', 'Attend ta réponse'],
    [chief, 'going', 'Attend une décision'],
  ]);
});

test('several agents on one thing say what needs the owner first, then what goes on, and last what is over', () => {
  const over = member({ base: 'Finished', state: 'resolved', stage: 'done' });
  const works = member();
  const failed = member({ base: '#7 · Checks failed', stage: 'checks' });
  const silent = member({ activity: { tool: 'Bash', at: ago(14), stalled: true } });
  const asks = member({ base: 'Answer question', state: 'blocked' });
  for (const [members, text] of [
    [[over], 'Travail terminé'],
    [[over, works], 'En cours'],
    [[works, over, silent], 'Sans activité depuis 14 min'],
    [[over, works, silent, failed], 'CI en échec'],
    [[over, failed, asks], 'Attend ta réponse'],
    // Two alike: the first one.
    [[failed, member({ base: 'Failed: harness exited 1', state: 'failed' })], 'CI en échec'],
  ]) assert.equal(foremost(members, board())?.text, text);
  assert.equal(foremost([], board()), undefined);
});

test('an older daemon does not say which agent asks: the question on the desk names it', () => {
  const old = { base: undefined, fact: 'le chief décide' };
  told([
    [{ ...old, state: 'blocked' }, 'waiting', 'Attend ta réponse'],
    [{ ...old, state: 'blocked', slug: 'menu' }, 'going', 'Attend une décision'],
    [{ ...old, state: 'blocked', project: 'api' }, 'going', 'Attend une décision'],
    // A new agent can take the name of one that has finished.
    [{ base: undefined, fact: 'Finished', state: 'resolved', stage: 'done' }, 'done', 'Travail terminé'],
  ], asking({ id: 'q1', asker: 'web/export-csv', text: 'Merge?' }));
});

const stalled = { tool: 'Bash', at: ago(14.9), stalled: true };

test('then an agent is done once it is resolved or its PR is merged, whatever else is true', () => {
  told([
    [{ base: '#7 · Merged', state: 'resolved', stage: 'done' }, 'done', 'PR fusionnée'],
    [{ base: 'Saved work: uncommitted changes', state: 'resolved', stage: 'failed' }, 'done', 'Travail gardé · uncommitted changes'],
    [{ base: 'Finishing after merge', pr: pull(7, 'MERGED') }, 'done', 'PR fusionnée, l’agent termine'],
    [{ base: 'Finishing after merge', fact: 'Finishing after merge · checks failed', pr: pull(7, 'MERGED'), activity: stalled }, 'done', 'PR fusionnée, l’agent termine'],
    // The work is in the branch: a failure of its agent after that takes nothing away from it.
    [{ base: 'Failed: harness exited 1', state: 'failed', stage: 'failed', pr: pull(7, 'MERGED') }, 'done', 'PR fusionnée'],
    // Closed without a merge, nothing is done: the failure is told.
    [{ base: 'Failed: harness exited 1', state: 'failed', stage: 'failed', pr: pull(7, 'CLOSED') }, 'failed', 'En échec · harness exited 1'],
  ]);
});

test('then it is failed: the agent, its checks, or a conflict that only « Mes PR » knows', () => {
  told([
    [{ base: 'Failed: harness exited 1', state: 'failed', stage: 'failed' }, 'failed', 'En échec · harness exited 1'],
    [{ base: '#7 · Checks failed', stage: 'checks' }, 'failed', 'CI en échec'],
    // The daemon adds red checks to a fact that tells something else.
    [{ ...chief, fact: 'le chief décide · note: almost (3m ago) · checks failed' }, 'failed', 'CI en échec'],
    [{ base: 'Working', fact: 'Working · note: #7 · Checks failed (3m ago)' }, 'going', 'En cours'],
    [{ base: 'Working', fact: 'Working · note: lint · checks failed (3m ago)' }, 'going', 'En cours'],
    [{ base: 'Working', fact: 'Working · note: lint · checks failed (3m ago) · review awaiting' }, 'going', 'En cours'],
    // A note without its time ends the fact with the words of the agent.
    [{ base: 'Working', note: 'lint · checks failed', fact: 'Working · note: lint · checks failed' }, 'going', 'En cours'],
    [{ base: 'Working', note: 'lint · checks failed', fact: 'Working · note: lint · checks failed · checks failed' }, 'failed', 'CI en échec'],
  ]);
  const review = { base: '#7 · Awaiting review', stage: 'review', pr: pull(7) };
  const conflict = listed('blocked', 7, 'Conflicts with base · follow-up start queued');
  told([
    [review, 'failed', 'PR en conflit'],
    [{ ...review, base: '#7 · Ready to merge', pane: pane('idle') }, 'failed', 'PR en conflit'],
    [{ ...review, base: '#7 · Checks failed' }, 'failed', 'CI en échec'],
    [{ ...review, base: 'Finishing after merge', pr: pull(7, 'MERGED') }, 'done', 'PR fusionnée, l’agent termine'],
    // Another PR, or the same number in another repository.
    [{ ...review, pr: pull(8) }, 'going', 'Attend une relecture'],
    [{ ...review, pr: { ...pull(7), url: 'https://github.com/acme/api/pull/7' } }, 'going', 'Attend une relecture'],
  ], conflict);
  told([[review, 'going', 'Attend une relecture']], listed('blocked', 7, 'Behind base'));
});

test('then it is silent after ten minutes without a sign, never at work', () => {
  told([
    [{ base: 'Working' }, 'silent', 'Sans activité depuis 14 min'],
    [{ base: '#7 · Awaiting review', stage: 'review' }, 'silent', 'Sans activité depuis 14 min'],
    [{ base: '#7 · Ready to merge', stage: 'review', pane: pane('idle') }, 'silent', 'Sans activité depuis 14 min'],
    [{ base: 'Working', activity: { ...stalled, at: ago(150) } }, 'silent', 'Sans activité depuis 2 h'],
    [{ base: 'Working', activity: { ...stalled, at: null } }, 'silent', 'Sans activité récente'],
    [{ base: 'Working', activity: { ...stalled, stalled: false } }, 'going', 'En cours'],
    // What comes before: it failed, or it waits for the owner.
    [{ base: '#7 · Checks failed', stage: 'checks' }, 'failed', 'CI en échec'],
    [{ base: 'Working', pane: pane('blocked') }, 'waiting', 'Terminal bloqué'],
  ].map(([over, ...said]) => [{ activity: stalled, ...over }, ...said]));
});

test('then it is done when its PR is ready to merge and its terminal is not at work', () => {
  const ready = { base: '#7 · Ready to merge', stage: 'review', pr: pull(7) };
  const review = { ...ready, base: '#7 · Awaiting review' };
  const idle = { pane: pane('idle') };
  told([
    [{ ...ready, ...idle }, 'done', 'PR prête à fusionner'],
    [{ ...ready, pane: null, state: 'sleeping' }, 'done', 'PR prête à fusionner'],
    [ready, 'going', 'PR prête à fusionner'],
    [{ ...review, ...idle }, 'going', 'Attend une relecture'],
    [{ ...ready, ...chief, ...idle }, 'going', 'Attend une décision'],
  ]);
  // The daemon waits for a review that the branch does not ask for: « Mes PR » has the PR to merge.
  const merge = listed('merge', 7, 'No review required');
  told([
    [{ ...review, ...idle }, 'done', 'PR prête à fusionner'],
    [review, 'going', 'PR prête à fusionner'],
    [{ ...review, ...idle, pr: pull(8) }, 'going', 'Attend une relecture'],
    [{ ...review, ...idle, base: '#7 · Checks running' }, 'going', 'CI en cours'],
  ], merge);
});

test('an older daemon sends no base: the fact is read without its signals or its note', () => {
  const signals = ' · stalled 14 min · last tool Bash · wake pending: ci · note: all green (3m ago)';
  for (const base of [undefined, null])
    told([
      [{ fact: '#7 · Checks failed' + signals, base, stage: 'checks' }, 'failed', 'CI en échec'],
      [{ ...chief, fact: 'le chief décide' + signals + ' · checks failed', base }, 'failed', 'CI en échec'],
      [{ ...chief, fact: 'le chief décide' + signals + ' · review awaiting', base }, 'going', 'Attend une décision'],
    ]);
  assert.equal(state({ fact: 'Working · note: all green', base: undefined }).text, 'En cours');
});

test('what comes from a late GitHub carries its hour, and nothing else does', (t) => {
  t.mock.timers.enable({ apis: ['Date'], now: Date.parse(at) });
  const failed = { base: '#7 · Checks failed', stage: 'checks' };
  assert.equal(state(failed, github(110)).text, 'CI en échec à 08:10');
  assert.equal(state(failed, github(14 * 60)).text, 'CI en échec hier, 20:00');
  // From the seventh day a date stands alone, but a state keeps its hour.
  assert.equal(state(failed, github(6 * 24 * 60)).text, 'CI en échec mardi, 10:00');
  assert.equal(state(failed, github(7 * 24 * 60)).text, 'CI en échec le 27 juil., 10:00');
  assert.equal(pullState('Checks failed: build', board(github(40 * 24 * 60))), 'CI en échec le 24 juin, 10:00 · build');
  assert.equal(state({ base: 'Draft PR #7' }, github(110)).text, 'PR en brouillon à 08:10');
  const review = { base: '#7 · Awaiting review', stage: 'review', pr: pull(7), pane: pane('idle') };
  assert.equal(state(review, { ...github(110), ...listed('blocked', 7, 'Conflicts with base') }).text, 'PR en conflit à 08:10');
  assert.equal(state(review, { ...github(110), ...listed('merge', 7, 'Approved') }).text, 'PR prête à fusionner à 08:10');
  assert.equal(state(failed, { sources: [{ name: 'github', stale: true, readAt: null }] }).text, 'CI en échec');
  assert.equal(state(failed, { sources: [{ name: 'linear', stale: true, readAt: ago(110) }] }).text, 'CI en échec');
  for (const [over, text] of [
    [{ base: 'Working' }, 'En cours'],
    [{ base: '#7 · Merged', state: 'resolved', stage: 'done' }, 'PR fusionnée'],
    [{ base: 'Failed: harness exited 1', state: 'failed', stage: 'failed' }, 'En échec · harness exited 1'],
  ])
    assert.equal(state(over, github(110)).text, text);
  assert.equal(pullState('Checks failed: build', board(github(110))), 'CI en échec à 08:10 · build');
  assert.equal(pullState('Checks failed: build', board()), 'CI en échec · build');
});

test('a fact of the terminal alone gives way to the finer words of the reading', () => {
  const on = (base, over) => memberState(member({ base, ...over }), board(), 'Terminal absent').text;
  for (const base of ['Working', 'Idle', 'Sleeping', 'Starting', 'No agent running', 'Pane blocked'])
    assert.equal(on(base), 'Terminal absent');
  assert.equal(on('#7 · Checks failed', { stage: 'checks' }), 'CI en échec');
  assert.equal(on('le chief décide', { state: 'blocked' }), 'Attend une décision');
});
