import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { changes, compared, mistakes, receiptOf, refusal, rows, ruled, sameLine, slugOf, troubleOf, written } from '../src/line.ts';
import { age, costIn, costOf, draftOf, dueReviews, factText, factTone, fails, isContested, outageOf, ranked, readBy, restsOn, sameAs, say, span, studyState } from '../src/factory.ts';
import { briefly, cautionOf, detailed, flowOf, heardOf, leftOf, optionalOf, owedOf, provedOf, rereads, stateOf } from '../src/flow.ts';
import { causeOf } from '../src/holds.ts';
import { cases, evidence, halts, order as whole, row } from './factory.ts';

const daemon = (file) => readFileSync(new URL('../../../crates/fleet/src/daemon/' + file, import.meta.url), 'utf8');
/** The part of a file from one item to the next one. */
const part = (file, from, to) => {
  const source = daemon(file);
  const start = source.indexOf(from);
  assert.ok(start >= 0, `« ${from} » has left ${file}`);
  const end = to ? source.indexOf(to, start) : source.length;
  assert.ok(end > start, `« ${to} » has left ${file}`);
  return source.slice(start, end);
};
/** It has a cause that this window knows. */
const holds = (text) => {
  const cause = causeOf({ hold: text, action: text, evidence: [], pr: null });
  return !!cause && cause.kind !== 'unknown';
};
/** The sentences of a Rust source: its texts with a space. A line that ends with a backslash goes on. */
const sentences = (source) =>
  [...source.replace(/^\s*\/\/.*$/gm, '').matchAll(/"((?:[^"\\]|\\.)*)"/gs)]
    .map(([, text]) => text.replace(/\\\n\s*/g, ''))
    .filter((text) => text.includes(' '));

test('every sentence of the daemon about an order has its French words', () => {
  const written = [
    ...sentences(part('orders.rs', '    fn summary(', '    /// One order in full')),
    ...sentences(part('orders.rs', '\nfn next(', '\n}\n')),
    ...sentences(part('orders/judge.rs', '\nfn checks(', '\npub fn judge(')),
    ...sentences(part('orders/pending.rs', '\npub fn told(', '\nfn reviews(')),
    ...sentences(part('orders/review.rs', '\npub fn turn(', '\n/// What the last review of each axis')),
    ...sentences(part('orders/drive.rs', '\npub fn lost(', '/// Whether a wake asked for')),
    ...sentences(part('orders/look.rs', '    pub fn told(', '\n    }\n')),
  ];
  // They only join others, or stand inside one.
  const pieces = [', ', '; ', '{woken} times', '{}: {}', '{}: {why}', '{action}; its PR was not read: {why}', 'no reason given', '; look first at {}', ' and {} more', '{} {says}', '`fleet order abandon {} --reason <text>`, then start it again', '{why}. Mend it, then `fleet order retry <id>`', ', which gives for each a test that failed on the commit reviewed and passes now, or what was tried'];
  // What stands in the place of each value.
  const filled = (text) =>
    text
      .replace('merge {} on GitHub{look}{waivers}{others}', 'merge https://github.com/acme/web/pull/7 on GitHub')
      .replace(/^(; .*?)(: )?$/, (_, tail, names) => `merge x on GitHub${tail}${names ? ': lint' : ''}`)
      .replace('woken {times}', 'woken 3 times')
      .replace('{said}, and some still run', '3 is among too many checks to read, and some still run')
      .replace('{said}; awaited since', '3 runs; awaited since')
      .replace('blocking {objections}', 'blocking objections')
      .replace('takes {}', 'takes https://github.com/acme/web/pull/7')
      .replace(/the (?:\{\}) (?=review)|(?<=\{\} |last )\{\}(?= review)/g, (found) => (found.startsWith('the') ? 'the logic ' : 'logic'))
      .replace(/: \{(?:work|abandon|why)?\}$/, ': checks.required: missing')
      .replace(/for \{work\}$/, 'for checks.required: missing')
      .replace(/^its thread (failed|is \w+): .*$/, 'its thread $1: do this')
      .replace(/\{\w*\}/g, '3');
  const seen = written.filter((text) => !pieces.includes(text));
  assert.ok(seen.length > 35, String(seen.length));
  const left = seen
    .map((text) => (/^(?:failed|was skipped|is among|has not run|runs)/.test(text) ? `build ${text}` : filled(text)))
    .filter((text) => say(text) === text && ![text, `${text}. Mend it, then \`fleet order retry <id>\``].some(holds));
  assert.deepEqual(left, []);
});

test('a refusal of what the window asks has its French words', () => {
  const written = [
    ...sentences(part('orders.rs', '    pub async fn start(', '    fn started(')),
    ...sentences(part('orders/expected.rs', 'pub fn taken(', '\n}\n')),
    ...sentences(part('orders.rs', '    pub async fn retry(', '\n    }\n')),
    ...sentences(part('orders.rs', '    pub fn abandon(', '\n    }\n')),
    ...sentences(part('orders.rs', '    pub fn suspend(', '    /// What the agent of an order may know')),
    ...sentences(part('orders/study.rs', '    fn study(', '    /// What the script is told')).filter((text) => /refused/.test(text)),
    ...sentences(part('orders/study.rs', '    pub(super) fn study_now(', '    pub(super) fn set_aside(')).filter((text) => /refused|the target changed|the target is not bound/.test(text)),
    ...sentences(part('orders/learning.rs', '    fn observe(', '    pub(super) fn assessment(')),
    ...sentences(part('orders/follow.rs', '    pub(super) async fn assess_work(', '\n    }\n')),
  ].filter((text) => !/^the order closed while/.test(text));
  assert.ok(written.length >= 6, String(written.length));
  const left = written.map((text) => text.replace(/\{\w*\}/g, '3')).filter((text) => refusal(text) === text);
  assert.deepEqual(left, []);
  assert.equal(refusal('thread start refused: web/export is already a live thread (web-1)'), 'Un agent porte déjà ce nom. Choisis-en un autre');
  assert.match(refusal('thread start refused: web/export is held by resolved thread web-1 (merged): start it under another slug'), /^Un agent porte déjà ce nom/);
  assert.match(refusal('order web-1 is recorded, but its thread did not start: no worktree; see `fleet order show web-1`'), /^L’ordre est enregistré.* : no worktree\./);
  assert.equal(refusal('order workflow refused: the line of web changed since it was read: read it again'), 'Ces étapes ont changé entre-temps');
  assert.equal(refusal('mustNotChange takes one line of up to 300 characters'), '« À ne pas changer » tient en une ligne de 300 caractères au plus, sans tabulation');
  assert.match(refusal('order start refused: order web-1 carries this request without these expectations'), /^Un ordre porte déjà cette demande, sans ces attentes/);
});

const plain = { threatAlways: false, keep: [], reviewers: [], wakes: null, steps: [], guidance: [], dismissed: [] };

test('a line is compared part by part, and its mistakes are said before it is sent', () => {
  assert.deepEqual(changes(plain, plain, 3), []);
  assert.deepEqual(changes(plain, { ...plain, wakes: 1, keep: ['db'] }, 3), ['keep', 'wakes']);
  assert.ok(sameLine({ ...plain, steps: [{ ask: 'Run lint', name: 'lint' }] }, { ...plain, steps: [{ name: 'lint', ask: 'Run lint' }] }, 3));
  assert.ok(sameLine(plain, { ...plain, wakes: 3 }, 3));
  assert.ok(!sameLine(plain, { ...plain, dismissed: ['lint'] }, 3));
  assert.deepEqual(rows.keep({ ...plain, keep: ['db'] }, { keep: ['scripts'] }), ['scripts, db']);
  assert.match(rows.stop(plain, { wakes: 3 })[0], /trois essais/);
  assert.deepEqual(compared(['a', 'b', 'c'], ['a', 'd', 'c']), [
    { text: 'a', is: 'kept' }, { text: 'b', is: 'gone' }, { text: 'd', is: 'new' }, { text: 'c', is: 'kept' },
  ]);
  assert.equal(changes(plain, { ...plain, keep: ['(rien)'] }, 3).length, 1);
  assert.deepEqual(mistakes(plain), []);
  assert.equal(mistakes({ ...plain, keep: ['a/b', 'Db', 'db'], steps: [{ name: 'x', ask: '' }], guidance: ['y'.repeat(301)] }).length, 4);
  assert.equal(mistakes({ ...plain, guidance: ['npm\tci'] }).length, 1);
  assert.deepEqual(written({ ...plain, keep: ' db \n\n', guidance: '', steps: [{ name: ' ', ask: '' }] }, []), { ...plain, keep: ['db'] });
});

test('each rule counts characters, its mark counts positions in the field', () => {
  const full = 'é'.repeat(299) + '🍏';
  const start = 'un\n  \n  ' + full;
  assert.equal(ruled(start).past, '');
  assert.deepEqual(ruled(start + '🍎  \ntrois'), { from: start.length, past: '🍎', says: 'Consigne 2 : 1 caractère de trop, 300 au plus' });
  assert.equal(ruled('a\n'.repeat(10) + '  plus').past, 'plus');
  assert.match(ruled('a\n'.repeat(5000)).says, /^4990 consignes de trop/);
});

test('a log pasted in a line is read once', (t) => {
  const log = Array.from({ length: 300 }, (_, i) => `GET /api/contacts/${i} 200`);
  const lower = t.mock.method(String.prototype, 'toLowerCase');
  assert.deepEqual(mistakes({ ...plain, guidance: [...log, 'get /api/contacts/7 200'] }), [
    'Dix consignes au plus',
    '« get /api/contacts/7 200 » est écrit deux fois',
  ]);
  assert.ok(lower.mock.callCount() < 2 * log.length);
});

test('a submission that waits for GitHub is told with its time', () => {
  const told = say('hands 1a2b3c over again by itself, not before 2026-12-31T19:35:05.000Z: gh: API rate limit exceeded');
  assert.match(told, /^Reprend seul la remise de cette version, au plus tôt .*\d\d:\d\d : gh: API rate limit exceeded$/);
  for (const kind of ['pending', 'dropped']) assert.notEqual(factText({ kind }), kind);
});

test('every trouble that the daemon counts has its French words', () => {
  const kinds = [...part('orders/lessons.rs', '    fn kind(&self)', '    fn value(').matchAll(/=> "(\w+)"/g)].map(([, kind]) => kind);
  assert.ok(kinds.length >= 5);
  for (const kind of kinds) assert.notEqual(troubleOf({ id: 'x', kind, value: 'y' }), 'x', kind);
});

test('the name of an order comes from its request, within what Fleet takes', () => {
  assert.equal(slugOf('## Réparer l’export : CSV\nplus'), 'reparer-l-export-csv');
  assert.equal(slugOf('2 bugs'), '2-bugs');
  assert.equal(slugOf('…'), '');
  assert.ok(slugOf('anticonstitutionnellement anticonstitutionnellement').length <= 30);
});

test('a sentence inside another one is said in French too', () => {
  assert.equal(
    say('sleeps until Fleet wakes it for checks.required: build, test failed'),
    'En veille. Fleet le réveillera pour ceci : contrôles de GitHub : build, test en échec',
  );
  assert.equal(
    say('its agent writes the plan; its PR was not read: gh: HTTP 502'),
    'Écrit le plan. Sa PR n’a pas pu être lue : gh: HTTP 502',
  );
  const english = (why) => halts(why).hold;
  const refused = (why) => say(english(why));
  assert.match(refused('/a.b/app/fleet is gone'), /^La commande de Fleet ne se lance plus\. .+ Remets ce fichier en place, l’ordre repartira seul : \/a\.b\/app\/fleet$/);
  assert.match(refused('fleet timed out after 10000 ms'), /^La commande de Fleet ne se lance plus\. .+ L’ordre repartira seul dès qu’elle marchera : fleet timed out after 10000 ms$/);
  assert.match(say(`${english('/a/fleet is gone')}; its PR was not read: gh: HTTP 502`), /seul : \/a\/fleet\. Sa PR n’a pas pu être lue : gh: HTTP 502$/);
  assert.equal(
    say('checks.required: macos failed; lint, test was skipped, which is no pass; docs has not run on this commit'),
    'Contrôles de GitHub : macos en échec ; lint, test a été sauté, ce qui ne prouve rien ; docs n’a pas tourné sur ce commit',
  );
  const since = '2026-12-31T16:07:49.981Z';
  assert.match(
    say(`checks.required: macos waits for earlier checks on this commit: test (1), lint, 2 more; awaited since ${since}`),
    /^Contrôles de GitHub : macos attend la fin des contrôles précédents : test \(1\), lint et 2 de plus\. Attente depuis le \S+ \S+/,
  );
  assert.match(
    say(`checks.required: macos is among too many checks to read, and some still run: lint, 2 more; awaited since ${since}`),
    /^Contrôles de GitHub : macos se perd parmi trop de contrôles, dont certains tournent encore : lint et 2 de plus\. Attente depuis le /,
  );
  assert.match(say(`checks.required: test runs; awaited since ${since}`), /^Contrôles de GitHub : test en cours\. Attente depuis le /);
  assert.match(
    say(`a long wait on GitHub since ${since}: its CI has not ended on the last commit of PR #7, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end`),
    /^Longue attente de GitHub depuis le .+ PR #7, .+ L’ordre repart seul/,
  );
  assert.equal(say('something new'), 'something new');
});

test('what Fleet’s own command holds is one outage for its owner, however many orders it holds', () => {
  const board = { desktop: { missions: [] } };
  const held = (id, waitsSince, own) => ({ ...order('building', { ...halts('/a.b/app/fleet is gone'), ...own }), id, waitsSince });
  const merge = { ...order('ready', { who: 'owner', action: 'merge x on GitHub', waitsSince: 8 }), id: 'merge' };
  const open = [held('b', 9), merge, held('c', 7), { ...order('building'), id: 'goes on' }, held('d', 11)];
  const { held: all, ...said } = outageOf(open);
  assert.deepEqual(all.map(({ id }) => id), ['b', 'c', 'd']);
  assert.deepEqual(said, { since: 7, file: '/a.b/app/fleet', failure: undefined });
  assert.deepEqual(ranked(open).map(({ id }) => id), ['merge', 'b', 'c', 'goes on', 'd'], 'none of them waits for its owner by itself');
  assert.equal(outageOf([merge]), undefined);
  // It can be there and not run, and its PR can be unread as well.
  const slow = halts('fleet timed out after 10000 ms');
  const failed = (own) => { const { file, failure } = outageOf([held('e', 3, own)]); return [file, failure]; };
  assert.deepEqual(failed({ ...slow, action: `${slow.action}; its PR was not read: gh: HTTP 502` }), [undefined, 'fleet timed out after 10000 ms']);
  // What it answers can end like the words of a file that is gone.
  assert.deepEqual(failed(halts('fleet: the licence of this machine is gone')), [undefined, 'fleet: the licence of this machine is gone']);
  const other = '/a.b/app/fleet answers /opt/other/fleet is gone';
  assert.deepEqual(failed(halts(other)), [undefined, other]);
  // Each order has the cause of its own last try: the last of them says how the command is now.
  const tried = [{ ...held('g', 3), movedAt: 1 }, { ...held('h', 5, slow), movedAt: 2 }];
  for (const orders of [tried, tried.toReversed()]) assert.equal(outageOf(orders).failure, 'fleet timed out after 10000 ms');
  // Until its PR is read again, an order does not try the command: what it says of it can be over.
  assert.equal(outageOf([held('i', 3, { who: 'fleet', action: 'reads the PR again; the last try failed: gh: HTTP 502' })]), undefined);
  // Put aside, an order waits for its owner to take it up again.
  assert.equal(outageOf([held('f', 3, { who: 'nobody', suspended: 'later', action: 'suspended, `fleet order resume f` takes it up again: later' })]), undefined);
  // Structured hold data identifies a Fleet command outage without parsing the sentence.
  const structured = held('j', 4, {
    hold: 'reworded outage sentence',
    action: 'reworded outage sentence',
    held: { kind: 'command', machine: 'atelier', file: '/opt/fleet/bin/fleet', install: 'plugin' },
  });
  const structuredOutage = outageOf([structured]);
  assert.equal(structuredOutage.file, '/opt/fleet/bin/fleet');
  assert.equal(structuredOutage.failure, undefined);
  assert.equal(structuredOutage.machine, 'atelier');
  assert.equal(structuredOutage.install, 'plugin');
  // An unknown future kind still falls back to the sentence for outage detection.
  const futureOutage = held('k', 4, { held: { kind: 'futureHold', machine: 'atelier' } });
  assert.equal(outageOf([futureOutage]).file, '/a.b/app/fleet');
});

test('an order that waits for Fleet’s own command is stopped where its agent is, and is not its owner’s to move', () => {
  assert.equal(marks(order('building', halts())), 'done stopped next next next');
  assert.equal(marks(order('reviewing', { ...halts(), evidence: [{ name: 'checks.required', state: 'given' }, refused] })), 'done stopped again bad next');
  assert.equal(told(order('building', halts())).join(' '), 'Cet ordre attend la commande de Fleet. Elle ne se lance plus. Il repartira seul avec elle.');
  const unread = { ...halts(), action: `${halts().action}; its PR was not read: gh: HTTP 502` };
  assert.equal(
    told(order('building', unread)).join(' '),
    'Cet ordre attend la commande de Fleet. Elle ne se lance plus. Sa PR n’a pas pu être lue non plus : gh: HTTP 502. Il repartira seul une fois les deux revenues.',
  );
});

test('a piece that failed is told from one that is only to come', () => {
  const piece = (why, state = 'missing') => ({ name: 'checks.required', state, why });
  assert.ok(fails(piece('build failed')));
  assert.ok(fails(piece('build failed; lint has not run on this commit')));
  assert.ok(fails(piece('round 1 of the logic review has 2 blocking: fix')));
  assert.ok(!fails(piece('the branch has no PR')));
  assert.ok(!fails(piece('build failed', 'waiting')));
});

const order = (phase, more = {}, ...entered) => ({
  phase, who: 'agent', action: 'its agent builds the change', closedAt: ['delivered', 'abandoned'].includes(phase) ? 1 : null,
  evidence: [{ name: 'review.new', state: 'missing' }], pr: null, tally: { ms: Object.fromEntries(entered.map((phase) => [phase, 1])) }, ...more,
});
const marks = (one) => flowOf(one).steps.map(({ mark }) => mark).join(' ');
const word = (one) => stateOf(one, 'Claude').word;
/** The two sentences of its page. */
const told = (one, by = 'Claude') => (({ now, then }) => [now, then.replaceAll('\u00a0', ' ')])(stateOf(one, by));
const refused = { name: 'review.logic', state: 'missing', why: 'round 2 of the logic review has 3 blocking: mend or refute them' };

test('the way shows where an order is, was stopped or ended', () => {
  assert.equal(marks(order('building')), 'done now next next next');
  assert.equal(marks(order('checking', { who: 'github' })), 'done done now next next');
  assert.equal(marks(order('ready', { who: 'owner' })), 'done done done done mine');
  assert.equal(marks(order('abandoned', { who: 'nobody' }, 'planning', 'building')), 'done stopped next next next');
  assert.equal(marks(order('delivered', { who: 'nobody' })), 'done done done done done');
  // A recipe can ask for more than this window knows.
  assert.equal(flowOf(order('planning')).steps[3].pieces[0].name, 'review.new');
});

test('an order whose PR is merged says merged, and that nothing is deployed', () => {
  const merged = order('delivered', { who: 'nobody' });
  assert.equal(word(merged), 'Fusionné');
  assert.deepEqual(told(merged), ['Cet ordre est fusionné.', 'Fleet s’arrête là et ne déploie rien.']);
});

test('each thing that the daemon says of an order has one word, one mark, one act and one sentence', () => {
  const failed = evidence({ 'checks.required': { state: 'missing', why: 'Tests failed' }, 'review.logic': refused });
  for (const { phases, own, now, then: next, listed = next, ...says } of cases)
    for (const phase of phases) {
      const one = whole('web-1', phase, 0, own);
      const name = `${phase}: ${one.action}`;
      const { now: said, then, ...state } = stateOf(one, 'Claude');
      const { cause, ...told } = state;
      assert.deepEqual({ act: undefined, ...told, now: said }, { act: undefined, ...says, now }, name);
      assert.doesNotMatch(state.word, /\d{3}/, name);
      if (next) assert.equal(then, next, name);
      assert.deepEqual(stateOf(row(one), 'Claude'), { ...state, now, then: listed ?? then }, `${name}, in a list, which gives no why`);
      if (one.who === 'nobody') continue;
      const mine = one.who === 'owner';
      assert.equal(/Tu n’as rien à faire\.$/.test(then), !mine, `${name}: ${then}`);
      if (mine && !['stalled', 'reserved'].includes(cause?.kind)) assert.deepEqual(stateOf({ ...one, evidence: failed }, 'Claude'), { ...state, now, then }, `${name}, after a failure`);
    }
});

test('while a contested version is checked, its page announces a decision, and nothing while it is read again', () => {
  const then = (n, own) => {
    const pieces = [{ name: 'checks.required', state: 'waiting', why: 'Tests runs' }, answered('logic', n)];
    return told(order('checking', { who: 'github', action: 'checks.required: Tests runs', evidence: pieces, ...own }))[1];
  };
  assert.equal(then(1), 'Seul Claude a répondu à 1 objection grave. Ensuite : ta décision sur l’objection. Tu n’as rien à faire.');
  assert.equal(then(2), 'Seul Claude a répondu à 2 objections graves. Ensuite : ta décision sur les objections. Tu n’as rien à faire.');
  const read = { phase: 'reviewing', who: 'fleet', action: 'reads the PR again; the last try failed: no login', evidence: [{ name: 'checks.required', state: 'unread' }, answered()] };
  assert.doesNotMatch(then(1, read), /Ensuite|décision/);
  assert.match(told(order('checking', { who: 'github', evidence: [answered()] }), 'Son agent')[1], /^Seul son agent a répondu/);
  const mends = { who: 'agent', evidence: [{ name: 'checks.required', state: 'missing', why: 'Tests failed' }, answered()], action: 'checks.required: Tests failed' };
  assert.equal(then(1, mends), 'Ensuite : nouveaux contrôles, puis ta décision sur l’objection. Tu n’as rien à faire.');
  // As in the daemon: what comes after the decision does not delay it, another review still to be given does.
  const checks = { name: 'checks.required', state: 'waiting', why: 'Tests runs' };
  const after = ['base.current', 'plan.archived'].map((name) => ({ name, state: 'missing' }));
  assert.match(then(1, { evidence: [checks, answered(), ...after] }), /Ensuite : ta décision sur l’objection\./);
  const due = { name: 'review.threat', state: 'waiting', why: 'round 2 starts once the checks pass' };
  assert.equal(then(1, { evidence: [checks, answered(), due] }), 'Seul Claude a répondu à 1 objection grave. Ensuite : un autre agent relit le changement. Tu n’as rien à faire.');
  assert.equal(then(1, { ...mends, evidence: [...mends.evidence, due] }), 'Ensuite : nouveaux contrôles, puis la relecture. Tu n’as rien à faire.');
  const tests = { name: 'review.attack_tests', state: 'missing', why: 'the threat review lists 2 attack tests: keep them in the suite' };
  assert.equal(
    then(1, { evidence: [checks, answered(), tests] }),
    'Seul Claude a répondu à 1 objection grave. Ensuite : Claude complète la PR, puis ta décision sur l’objection. Tu n’as rien à faire.',
  );
});

test('while its checks run, an order announces another review only when one is due', () => {
  const then = (...reviews) => told(order('checking', { who: 'github', action: 'checks.required: Tests runs', evidence: [{ name: 'checks.required', state: 'waiting', why: 'Tests runs' }, ...reviews] }))[1];
  assert.equal(then({ name: 'review.logic', state: 'waiting', why: 'round 1 starts once the checks pass' }), 'Ensuite : un autre agent relit le changement. Tu n’as rien à faire.');
  assert.equal(then({ name: 'review.logic', state: 'missing', why: 'the change moved since the last logic review: `fleet order submit`' }), 'Ensuite : un autre agent relit le changement. Tu n’as rien à faire.');
  assert.equal(then({ name: 'review.logic', state: 'given' }, { name: 'review.threat', state: 'declared' }), 'Sans défaut, la PR sera à toi. Tu n’as rien à faire.');
  assert.equal(then({ name: 'review.logic', state: 'unread' }), 'Ensuite : la relecture. Tu n’as rien à faire.');
});

test('after its last round, a review that refuses the change leaves the decision to its owner', () => {
  const last = 'round 2 of the logic review has 1 blocking: fix or refute each, then `fleet order submit` with `--findings`, which gives for each a test that failed on the commit reviewed and passes now, or what was tried';
  const then = (why, ...others) => told(order('reviewing', { action: `review.logic: ${why}`, evidence: [{ name: 'review.logic', state: 'missing', why }, ...others] }))[1];
  assert.equal(then(last), 'Ensuite : nouveaux contrôles, puis ta décision. Tu n’as rien à faire.');
  assert.equal(then(last.split(', which')[0]), 'Ensuite : nouveaux contrôles, puis une autre relecture. Tu n’as rien à faire.');
  const due = { name: 'review.threat', state: 'waiting', why: 'round 2 starts once the checks pass' };
  assert.equal(then(last, due), 'Ensuite : nouveaux contrôles, puis une autre relecture. Tu n’as rien à faire.');
  assert.equal(then(last, { name: 'review.threat', state: 'missing' }), 'Ensuite : nouveaux contrôles, puis la relecture. Tu n’as rien à faire.', 'a list does not say why it is missing');
  const failed = { name: 'checks.required', state: 'missing', why: 'Tests failed' };
  const mends = order('checking', { action: 'checks.required: Tests failed', evidence: [{ name: 'checks.local', state: 'missing' }, failed, { name: 'review.logic', state: 'missing', why: last }] });
  assert.equal(told(mends)[1], 'Ensuite : nouveaux contrôles, puis ta décision. Tu n’as rien à faire.', 'its new version is not handed over yet');
});

test('a page whose own reading fails announces no more than what the list says', () => {
  const checks = { name: 'checks.required', state: 'waiting', why: 'Tests runs' };
  const read = order('checking', { who: 'github', action: 'checks.required: Tests runs', evidence: [checks, answered()] });
  const listed = { ...read, evidence: read.evidence.map(({ name, state }) => ({ name, state })) };
  assert.equal(told(listed)[1], 'Ensuite : la relecture. Tu n’as rien à faire.');
  assert.match(told(detailed(listed, read))[1], /ta décision sur l’objection/);
  // Checked again on the same commit since: what the order waits for now is fresher than its last reading.
  const again = { ...listed, phase: 'reviewing', who: 'agent', action: 'review.logic: round 3 of the logic review has 2 blocking: fix or refute each' };
  assert.equal(word(detailed(again, read)), 'Corrige un défaut');
  assert.equal(told(detailed(again, read))[0], 'La relecture a trouvé 2 points bloquants. Claude les corrige.');
  // A review that runs while another one is missing, nothing says why: it promises nothing.
  const runs = { ...listed, phase: 'reviewing', who: 'fleet', action: 'review.threat: round 1 runs', evidence: [...listed.evidence.slice(1), { name: 'review.threat', state: 'waiting' }] };
  assert.deepEqual(told(runs), ['Un autre agent relit le changement.', 'Tu n’as rien à faire.']);
});

test('what sent an earlier version back says nothing of the one that was pushed since', () => {
  const read = order('reviewing', { pr: { head: 'a' }, evidence: [{ name: 'checks.required', state: 'given' }, refused], action: `review.logic: ${refused.why}` });
  const pushed = {
    ...read, phase: 'checking', pr: { head: 'b' }, action: 'checks.required: Tests has not run on this commit',
    evidence: [{ name: 'checks.required', state: 'missing' }, { name: 'review.logic', state: 'missing' }],
  };
  const now = detailed(pushed, read);
  assert.equal(marks(now), 'done now next next next');
  assert.equal(word(now), 'Complète la PR');
  assert.equal(flowOf(now).from, undefined);
  assert.equal(marks(detailed({ ...pushed, pr: read.pr }, read)), 'done now again bad next', 'the version that was read');
  // An older daemon does not say the commit: an order that moved since can propose another one.
  const older = { ...read, pr: { number: 7 }, movedAt: 1 };
  assert.equal(marks(detailed({ ...pushed, pr: older.pr, movedAt: 2 }, older)), 'done now next next next');
  assert.equal(marks(detailed({ ...pushed, pr: older.pr, movedAt: 1 }, older)), 'done now again bad next', 'the version that was read');
  // Its agent can answer in words alone: the same commit, handed over again, is judged anew.
  const checked = { ...pushed, who: 'github', pr: read.pr, action: 'checks.required: Tests runs', evidence: [{ name: 'checks.required', state: 'waiting' }, { name: 'review.logic', state: 'missing' }] };
  assert.equal(told(detailed(checked, read))[1], 'Ensuite : Claude corrige ce qu’une relecture a déjà trouvé. Tu n’as rien à faire.');
  assert.equal(told(detailed({ ...checked, tally: { ...read.tally, versions: 2 } }, read))[1], 'Ensuite : la relecture. Tu n’as rien à faire.');
  // Without a PR there is no version yet.
  const plan = { name: 'plan.ready', state: 'missing', why: 'no READY plan was handed over' };
  assert.deepEqual(detailed({ evidence: [{ name: 'plan.ready', state: 'missing' }], pr: null, movedAt: 2 }, { evidence: [plan], pr: null, movedAt: 1 }).evidence, [plan]);
});

test('what its owner expects waits for a review, has its word, or has none', () => {
  const heard = (phase, own) => heardOf(order(phase, { expectations: [{ name: 'expected', text: 'Un total', state: 'unchecked', place: null }], ...own }));
  const logic = (state, why) => [{ name: 'review.logic', state, why }];
  assert.equal(heard('checking', { evidence: logic('missing') }), 'next');
  assert.equal(heard('reviewing', { evidence: logic('waiting', 'round 1 runs') }), 'next');
  assert.equal(heard('checking', { evidence: logic('missing', 'the change moved since the last logic review: it starts again') }), 'next', 'it read another version');
  for (const [what, evidence] of Object.entries({ given: logic('given'), refused: [refused], contested: [answered()] })) assert.equal(heard('reviewing', { evidence }), 'read', what);
  const settle = '1 blocking objection that only its agent answered: `fleet order retry x` has the change checked again';
  assert.equal(heard('reviewing', { who: 'owner', hold: settle, action: settle, evidence: logic('missing') }), 'read', 'as a list tells it');
  assert.equal(heard('checking', { evidence: logic('missing'), expectations: [{ name: 'expected', text: 'Un total', state: 'shown', place: 'a.ts:1' }] }), 'read');
  // An older reading of the PR says nothing of the version of now.
  assert.equal(heard('ready', { stale: true, evidence: logic('unread') }), 'again');
  assert.equal(heard('reviewing', { stale: true, evidence: [answered()] }), 'again');
  assert.equal(heard('checking', { stale: true, evidence: logic('missing') }), 'next');
  assert.equal(heard('delivered', { closedAt: 1, evidence: logic('given') }), 'read');
  assert.equal(heard('delivered', { closedAt: 1, evidence: logic('waiting') }), 'never');
  assert.equal(heard('abandoned', { closedAt: 1, evidence: logic('given') }), 'never');
});

test('a step that was given on a PR that Fleet reads again is not told as done', () => {
  const again = (evidence) => flowOf(order('ready', { who: 'fleet', action: 'reads the PR again after its start', evidence })).steps.filter(rereads).map(({ phase }) => phase);
  const given = (...names) => names.map((name) => ({ name, state: 'given' }));
  const unread = (...names) => names.map((name) => ({ name, state: 'unread' }));
  assert.deepEqual(again([...given('plan.ready'), ...unread('checks.local', 'checks.required', 'review.logic')]), ['building', 'checking', 'reviewing']);
  assert.deepEqual(again(given('plan.ready', 'checks.local', 'checks.required', 'review.logic')), []);
});

test('the reviews are over once nothing but the word of its owner is left of them', () => {
  const owed = (...others) => owedOf(order('checking', { who: 'github', action: 'checks.required: Tests runs', evidence: [{ name: 'checks.required', state: 'waiting', why: 'Tests runs' }, ...others] }));
  assert.equal(owed({ name: 'review.logic', state: 'given' }), 'nothing');
  assert.equal(owed(answered()), 'decision');
  assert.equal(owed(answered(), { name: 'review.attack_tests', state: 'missing', why: 'the threat review lists 2 attack tests: keep them in the suite' }), 'decision');
  assert.equal(owed(answered(), { name: 'review.threat', state: 'missing' }), 'unsure', 'nothing says why it is missing');
  assert.equal(owed(answered(), { name: 'review.threat', state: 'waiting', why: 'round 2 starts once the checks pass' }), 'review');
});

test('a change that is refused is back at the code, and the step that refused it says so', () => {
  const review = order('reviewing', { evidence: [{ name: 'checks.required', state: 'given' }, refused], action: `review.logic: ${refused.why}` });
  assert.equal(marks(review), 'done now again bad next');
  assert.equal(flowOf(review).from, 'reviewing');
  assert.equal(word(review), 'Corrige un défaut');
  assert.equal(told(review)[0], 'La relecture a trouvé 3 points bloquants. Claude les corrige.');
  const checks = order('checking', { evidence: [{ name: 'checks.required', state: 'missing', why: 'Tests failed' }], action: 'checks.required: Tests failed' });
  assert.equal(marks(checks), 'done now bad next next');
  assert.equal(word(checks), 'Répare un échec');
  // A review that gave up waits for the owner where it is.
  assert.equal(marks(order('reviewing', { who: 'owner', evidence: [refused], action: 'the logic review still blocks after 3 rounds. Mend it, then `fleet order retry x`' })), 'done done done mine next');
  // Its agent asks while it mends.
  assert.equal(marks(order('reviewing', { who: 'owner', evidence: [refused], action: 'answer its question: `fleet answer x`' })), 'done mine again bad next');
  // What was given stays given while its agent completes the rest.
  assert.equal(marks(order('reviewing', { evidence: [{ name: 'checks.required', state: 'given' }, { name: 'plan.archived', state: 'missing', why: 'the plan is not archived with `x`' }] })), 'done now done next next');
});

test('what goes on is one sentence, then what comes next and that its owner has nothing to do', () => {
  assert.match(told(order('building'), 'Codex').join(' '), /^Codex écrit le code\. Ensuite : .* Tu n’as rien à faire\.$/);
});

/** An order that its owner can merge, with what each of these changes of it. */
const merging = (own) => order('ready', { who: 'owner', action: 'merge x on GitHub', evidence: evidence(), ...own });
/** What is left to look at, as one reads it. */
const left = (one, files) => leftOf(one, files).map((it) => ({ ...it, says: it.says.replaceAll('\u00a0', ' ') }));
const lines = (one, files) => left(one, files).map(({ says }) => says);
const settles = '1 blocking objection that only its agent answered: `fleet order retry x` has the change checked again, or merge the PR as it is';

test('a merge is offered on the word of the daemon, and never on the phase alone', () => {
  assert.equal(stateOf(merging(), 'Claude').act, 'Fusionner');
  /** The phase can predate the decision the daemon makes when it reads the order. */
  for (const [action, act, own] of [
    ['PR #7 is closed: reopen it or abandon the order', 'Débloquer'],
    ['its thread is gone: `fleet order abandon x --reason <text>`, then start it again', 'Débloquer'],
    ['answer its question: `fleet answer x`', 'Répondre'],
    ['Fleet is paused: `fleet resume` has its question answered', undefined],
    [settles, 'Trancher', { hold: settles }],
  ]) {
    const one = merging({ action, remarks: 2, ...own });
    const { word, act: offered } = stateOf(one, 'Claude');
    assert.equal(offered, act, action);
    assert.doesNotMatch(word, /^Prêt/, action);
    if (!own) assert.deepEqual([leftOf(one), provedOf(one)], [[], []], action);
  }
});

test('who merges or settles an objection reads what the change does to its tests and to its CI, and where', () => {
  const five = ['a', 'b', 'c', 'd', 'e'].map((name) => `${name}.test.ts`);
  for (const [weakened, says, brief] of [
    [['tests/login.test.ts (deleted)'], ['La PR supprime un fichier de tests : tests/login.test.ts'], 'Un fichier de tests supprimé'],
    [['a.test.ts (deleted)', 'b.test.ts (deleted)'], ['La PR supprime 2 fichiers de tests : a.test.ts, b.test.ts'], '2 fichiers de tests supprimés'],
    [['src/a.rs (adds `#[ignore`)', 'a.test.ts (adds `test.only`)'], ['La PR ajoute de quoi empêcher des tests de tourner : src/a.rs (#[ignore), a.test.ts (test.only)'], 'Des tests empêchés de tourner'],
    [
      [...five.map((name) => `${name} (deleted)`), '3 more'],
      [`La PR supprime 5 fichiers de tests : ${five.join(', ')}`, 'La PR compte 3 autres points de ce genre'],
      '5 fichiers de tests supprimés, 3 autres points de ce genre',
    ],
    [['a.test.ts (deleted)', '1 more'], ['La PR supprime un fichier de tests : a.test.ts', 'La PR compte 1 autre point de ce genre'], 'Un fichier de tests supprimé, 1 autre point de ce genre'],
    [
      ['a.test.ts (deleted)', 'marks not looked for: its diff cannot be read'],
      ['La PR supprime un fichier de tests : a.test.ts', 'La PR n’a pas pu être lue en entier : regarde si elle empêche des tests de tourner'],
      'Un fichier de tests supprimé, une PR lue en partie',
    ],
    [['.github/workflows/ci.yml (CI)', '2 more (CI)'], ['La PR change sa CI : .github/workflows/ci.yml et 2 de plus'], 'Une CI changée'],
    [
      ['a.test.ts (deleted)', 'b.test.ts (adds `it.skip`)', 'Jenkinsfile (CI)'],
      ['La PR supprime un fichier de tests : a.test.ts', 'La PR ajoute de quoi empêcher des tests de tourner : b.test.ts (it.skip)', 'La PR change sa CI : Jenkinsfile'],
      'Un fichier de tests supprimé, des tests empêchés de tourner, une CI changée',
    ],
    [['a word of a newer daemon'], ['La PR touche à ce qui la vérifie : a word of a newer daemon'], 'Ses vérifications touchées'],
  ]) {
    for (const one of [merging({ pr: { weakened } }), order('reviewing', { who: 'owner', action: settles, hold: settles, pr: { weakened } })]) {
      assert.deepEqual(lines(one), says);
      assert.equal(briefly(left(one)), brief);
      for (const { to, tone } of left(one)) assert.deepEqual([to, tone], ['building', 'warning'], 'its files are there');
    }
    assert.equal(word(merging({ pr: { weakened } })), 'Prêt, à regarder');
  }
});

test('what nothing proves of a merge is named, the gravest first, each with the part that tells it', () => {
  const caution = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less';
  const expects = (...states) => states.map((state, i) => ({ name: i ? 'mustNotChange' : 'expected', text: `Point ${i + 1}.`, state, place: null }));
  const optional = { failed: ['visuel'], more: 0, running: false, whole: true };
  /** What is to look at, its few words, its part, and whether it is to look at before. */
  for (const [own, says, brief, to, first] of [
    [{ expectations: expects('contradicted', 'shown') }, 'Contredit par la relecture : Point 1', 'Une attente contredite', 'result', true],
    [{ expectations: expects('contradicted', 'contradicted') }, 'Contredit par la relecture : Point 1 ; Point 2', '2 attentes contredites', 'result', true],
    [{ expectations: expects('shown', 'unchecked') }, 'Non vérifié : Point 2', 'Une attente non vérifiée', 'result', true],
    [{ expectations: expects('unchecked', 'unchecked') }, 'Non vérifié : Point 1 ; Point 2', '2 attentes non vérifiées', 'result', true],
    [{ action: 'merge x on GitHub; includes 1 Chief-approved waiver' }, 'Le Chief a levé une objection grave', 'Une objection levée par le Chief', 'reviewing', true],
    [{ action: 'merge x on GitHub; includes 3 Chief-approved waivers; others still run' }, 'Le Chief a levé 3 objections graves', '3 objections levées par le Chief', 'reviewing', true],
    [{ caution }, 'main n’exige aucun contrôle', 'Aucun contrôle exigé', 'checking', true],
    [{ caution: 'a word of a newer daemon' }, 'a word of a newer daemon', 'Une preuve plus faible', 'checking', true],
    [{ pr: { weakened: [], checks: [{ name: 'build', state: 'passed' }, { name: 'tests', state: 'failed' }] } }, 'Contrôles exigés, 1 réussi sur 2', '1 contrôle exigé en défaut', 'checking', true],
    [{ pr: { weakened: [], optional } }, 'Contrôle facultatif en échec : visuel', 'Visuel en échec', 'checking', true],
    [{ pr: { weakened: [], optional: { ...optional, failed: ['a', 'b', 'c'], more: 2 } } }, 'Contrôles facultatifs en échec : a, b, c et 2 de plus', '5 contrôles facultatifs en échec', 'checking', true],
    [{ pr: { weakened: [], optional: { ...optional, failed: [], whole: false } } }, 'Ses contrôles facultatifs n’ont pas tous été lus', 'Des contrôles facultatifs non lus', 'checking', true],
    [{ pr: { weakened: [], optional: { ...optional, failed: [], running: true } } }, 'Des contrôles facultatifs sont encore en cours', 'Des contrôles facultatifs en cours', 'checking', false],
    [{ remarks: 1 }, '1 remarque à lire', '1 remarque à lire', 'reviewing', false],
    [{ remarks: 3 }, '3 remarques à lire', '3 remarques à lire', 'reviewing', false],
    [{ evidence: evidence({ 'review.threat': { state: 'declared' } }) }, 'Pas de relecture de sécurité : son agent la dit inutile', 'Pas de relecture de sécurité', 'reviewing', false],
    [{ evidence: evidence({ 'review.attack_tests': { state: 'declared' } }) }, 'Tests d’attaque gardés : seul son agent le dit', 'Tests d’attaque non vérifiés', 'reviewing', false],
  ]) {
    const one = merging(own);
    assert.deepEqual(left(one).map(({ says, to, tone }) => [says, to, !!tone]), [[says, to, first]]);
    assert.equal(briefly(left(one)), brief);
    assert.equal(word(one), first ? 'Prêt, à regarder' : 'Prêt à fusionner', says);
    assert.equal(stateOf(one, 'Claude').mark, first ? 'warning' : 'attention');
  }
  const all = merging({
    caution, remarks: 2, expectations: expects('contradicted', 'unchecked'), action: 'merge x on GitHub; includes 1 Chief-approved waiver', evidence: evidence({ 'review.threat': { state: 'declared' } }),
    pr: { weakened: ['a.test.ts (deleted)'], optional },
  });
  assert.equal(
    briefly(leftOf(all, { left: 2, apart: false })),
    'Une attente contredite, un fichier de tests supprimé, une objection levée par le Chief, aucun contrôle exigé, une attente non vérifiée, visuel en échec, 2 remarques à lire, 2 fichiers à lire, pas de relecture de sécurité',
  );
  assert.equal(briefly([]), '');
});

test('nothing is said to be left where its owner decides of nothing', () => {
  const own = { remarks: 3, expectations: [{ name: 'expected', text: 'Point.', state: 'unchecked', place: null }], pr: { weakened: ['a.test.ts (deleted)'] } };
  assert.equal(leftOf(merging(own)).length, 3);
  assert.equal(leftOf(order('reviewing', { who: 'owner', action: settles, hold: settles, ...own })).length, 3);
  for (const more of [{ who: 'fleet', action: 'reads the PR again after its start' }, { phase: 'reviewing' }, { phase: 'delivered', who: 'nobody', closedAt: 1 }, { suspended: 'later' }, { action: 'answer its question: `fleet context --question q1`' }])
    assert.deepEqual(leftOf(merging({ ...own, ...more })), [], JSON.stringify(more));
  assert.deepEqual(leftOf(merging({ remarks: 0 })), []);
});

test('what proves a merge is told from what was read, and never more', () => {
  const checks = (...states) => ({ weakened: [], checks: states.map((state, i) => ({ name: `c${i}`, state })) });
  const caution = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less';
  const both = 'Relecture : rien de bloquant';
  assert.deepEqual(provedOf(merging({ pr: checks('passed', 'passed', 'passed') })), ['Contrôles exigés, 3 sur 3', both]);
  assert.deepEqual(provedOf(merging({ pr: { weakened: [] } })), ['Contrôles exigés réussis', both], 'an older daemon names none of them');
  assert.deepEqual(provedOf(merging({ pr: checks('passed', 'failed') })), [both]);
  assert.deepEqual(provedOf(merging({ caution, pr: checks('passed') })), ['1 contrôle a tourné et passe', both]);
  assert.deepEqual(provedOf(merging({ caution, pr: checks('passed', 'passed', 'skipped') })), ['2 contrôles ont tourné et passent', both]);
  assert.deepEqual(provedOf(merging({ caution, pr: { weakened: [] } })), ['Les contrôles qui ont tourné passent', both]);
  const without = (...names) => evidence().filter(({ name }) => !names.includes(name));
  assert.deepEqual(provedOf(merging({ evidence: evidence({ 'review.threat': { state: 'declared' } }) })), ['Contrôles exigés réussis', 'Relecture de la logique : rien de bloquant']);
  assert.deepEqual(provedOf(merging({ evidence: without('review.logic', 'review.threat') })), ['Contrôles exigés réussis'], 'nobody reviewed it');
  assert.deepEqual(provedOf(merging({ action: 'merge x on GitHub; includes 1 Chief-approved waiver' })), ['Contrôles exigés réussis', 'Relecture : rien d’autre de bloquant'], 'the review said that it was');
  assert.deepEqual(provedOf(merging({ evidence: without('checks.required') })), [both]);
  assert.deepEqual(provedOf(order('reviewing', { who: 'owner', action: settles, hold: settles, pr: checks('passed'), evidence: evidence({ 'review.logic': { state: 'missing' } }) })), ['Contrôles exigés, 1 sur 1'], 'one still objects');
  for (const own of [{ phase: 'delivered', who: 'nobody', closedAt: 1 }, { who: 'fleet', action: 'reads the PR again after its start' }]) assert.deepEqual(provedOf(merging(own)), []);
});

test('nothing is left to read of a change once all its files are, and only those of the version that is merged', () => {
  const one = merging({});
  assert.deepEqual(lines(one), [], 'nobody knows');
  assert.deepEqual(lines(one, { left: 1, apart: false }), ['1 fichier à lire']);
  assert.deepEqual(lines(one, { left: 3, apart: false }), ['3 fichiers à lire']);
  assert.ok(!provedOf(one, { left: 3, apart: false }).some((says) => /lire/.test(says)));
  assert.deepEqual(lines(one, { left: 0, apart: false }), []);
  assert.ok(provedOf(one, { left: 0, apart: false }).includes('Plus aucun fichier à lire'), 'what a tool wrote is not to read, and is not said to be');
  assert.deepEqual(leftOf(one, { apart: false }), [{ says: 'Fichiers pas tous lus ici', brief: 'fichiers pas tous lus ici', to: 'building' }], 'they are on their way, or on GitHub alone');
  assert.ok(!provedOf(one, { apart: false }).some((says) => /lire/.test(says)));
  for (const n of [undefined, 0, 3]) {
    assert.deepEqual(leftOf(one, { left: n, apart: true }), [
      { says: 'Les fichiers affichés sont ceux d’une autre version', brief: 'fichiers d’une autre version', to: 'building', tone: 'warning' },
    ]);
    assert.ok(!provedOf(one, { left: n, apart: true }).some((says) => /lire/.test(says)));
  }
});

test('an order whose base requires no check says that its proof is weaker', () => {
  const caution = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less: one that the change removes or turns off would not be missed';
  const pr = { weakened: ['a.test.ts (deleted)', '.github/workflows/ci.yml (CI)'] };
  assert.equal(cautionOf(order('building')), undefined);
  assert.equal(cautionOf(order('delivered', { caution, pr })), undefined);
  assert.equal(
    cautionOf(order('planning', { caution })),
    'Preuve plus faible : main n’exige aucun contrôle sur GitHub. Fleet compte tous ceux qui tournent sur la PR, mais ne verrait pas qu’elle en retire ou en désactive un.',
  );
  assert.match(cautionOf(order('checking', { caution, pr })), / Cette PR change sa CI\u00a0: \.github\/workflows\/ci\.yml\.$/);
  /** Once the order is ready, the foot names the files. */
  const ready = merging({ caution, pr });
  assert.doesNotMatch(cautionOf(ready), /change sa CI/);
  assert.deepEqual(lines(ready), ['La PR supprime un fichier de tests : a.test.ts', 'La PR change sa CI : .github/workflows/ci.yml', 'main n’exige aucun contrôle']);
  // Before Fleet takes it out of draft, put aside, or while its agent asks something else, nothing else does.
  const hold = '1 blocking objection that only its agent answered: `fleet order retry x` has the change checked again';
  for (const other of [
    { who: 'fleet', action: 'takes https://github.com/acme/web/pull/7 out of draft' },
    { who: 'owner', action: 'merge x on GitHub', suspended: 'later' },
    { phase: 'reviewing', who: 'owner', action: hold, hold, suspended: 'later' },
    { phase: 'reviewing', who: 'owner', action: 'answer its question: `fleet answer x`', hold },
    { phase: 'reviewing', who: 'fleet', action: 'reads the PR again after its start', hold },
  ])
    assert.match(cautionOf(order('ready', { ...other, caution, pr })), /change sa CI\u00a0: \.github\/workflows\/ci\.yml\.$/);
});

test('of what waits for the owner the oldest comes first, and the others stay in their order', () => {
  const row = (id, who, movedAt, waitsSince) => ({ id, who, createdAt: 0, movedAt, waitsSince });
  const orders = [
    row('its agent', 'agent', 9), row('new', 'owner', 1, 8), row('its reviewer', 'fleet', 5), row('old', 'owner', 9, 2), row('of an older daemon', 'owner', 4),
  ];
  assert.deepEqual(ranked(orders).map(({ id }) => id), ['old', 'of an older daemon', 'new', 'its agent', 'its reviewer']);
});

test('a long wait on GitHub is not counted for its owner, nor put before what goes on', async () => {
  const { dayOf } = await import('../src/works.ts');
  const said = 'a long wait on GitHub since 2026-12-15T05:00:00.000Z: its CI has not ended on the last commit of PR #7, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end';
  const goes = { ...order('building'), id: 'goes on' };
  const long = { ...order('checking', { who: 'owner', action: said, hold: said, waitsSince: 1 }), id: 'long' };
  const merge = { ...order('ready', { who: 'owner', action: 'merge x on GitHub', waitsSince: 8 }), id: 'merge' };
  const asks = { ...order('building', { who: 'owner', action: 'answer its question: `fleet context --question q1`', waitsSince: 9 }), id: 'asks' };
  const open = [long, goes, asks, merge];
  assert.deepEqual(ranked(open).map(({ id }) => id), ['merge', 'asks', 'goes on', 'long']);
  const board = { sources: [], needsYou: { questions: { items: [], more: 0 } }, desktop: { agents: [], missions: [], history: { items: [] } }, prs: null };
  const day = dayOf({ board, agents: [], waits: [], orders: open.map((one) => ({ ...one, project: 'web', slug: one.id })) });
  assert.deepEqual(day.waits.map(({ order }) => order).sort(), ['asks', 'merge']);
  assert.deepEqual(day.going.map(({ order }) => order).sort(), ['goes on', 'long']);
});

test('the checks that nothing requires are told beside the merge, and nowhere else', () => {
  const read = (own) => ({ failed: [], more: 0, running: false, whole: true, ...own });
  const merge = (optional, more = {}) => order('ready', { who: 'owner', action: 'merge x on GitHub', pr: { weakened: [], optional }, ...more });
  const says = (optional, more) => optionalOf(merge(optional, more));
  assert.equal(says(undefined), undefined, 'an older daemon');
  assert.equal(says(read()), undefined);
  assert.deepEqual(says(read({ failed: ['compare'] })), { tone: 'attention', words: 'Contrôle facultatif en échec : compare', brief: 'compare en échec' });
  assert.deepEqual(says(read({ failed: ['a', 'b', 'c', 'd', 'e'], more: 2, running: true })), {
    tone: 'attention', words: 'Contrôles facultatifs en échec : a, b, c, d, e et 2 de plus. Des contrôles facultatifs sont encore en cours',
    brief: '7 contrôles facultatifs en échec, des contrôles facultatifs en cours',
  });
  assert.deepEqual(says(read({ running: true })), { tone: undefined, words: 'Des contrôles facultatifs sont encore en cours', brief: 'des contrôles facultatifs en cours' });
  assert.deepEqual(says(read({ whole: false })), { tone: 'attention', words: 'Ses contrôles facultatifs n’ont pas tous été lus', brief: 'des contrôles facultatifs non lus' });
  const merged = { phase: 'delivered', who: 'nobody', closedAt: 1 };
  const over = says(read({ failed: ['compare'], running: true, whole: false }), merged);
  assert.equal(over.tone, 'warning');
  assert.equal(over.words, 'Contrôle facultatif en échec : compare. Ses contrôles facultatifs n’ont pas tous été lus. Des contrôles facultatifs étaient encore en cours');
  for (const more of [{ who: 'fleet', action: 'reads the PR again after its start' }, { phase: 'abandoned', who: 'nobody', closedAt: 1 }])
    assert.equal(says(read({ failed: ['compare'] }), more), undefined, more.who);
  assert.equal(
    say('merge x on GitHub; look first at a.test.ts; look first at its optional checks that failed: compare, lint and 2 more; others still run'),
    'Fusionne la PR sur GitHub. Regarde d’abord a.test.ts. Contrôles facultatifs en échec : compare, lint et 2 de plus. Des contrôles facultatifs sont encore en cours',
  );
});

test('lengths and facts are said in words', () => {
  const minutes = (n) => span(n * 60_000);
  assert.deepEqual([minutes(0), minutes(5), minutes(60), minutes(125), minutes(1440), minutes(1620)], [
    'moins d’une minute', '5 min', '1 h', '2 h 05', '1 j', '1 j 3 h',
  ]);
  assert.deepEqual([age(-5), age(4_200), age(120_000)], ['0 s', '4 s', '2 min']);
  assert.equal(factText({ kind: 'review_end', by: 'daemon', at: 0, axis: 'threat', round: 2, status: 'void' }), 'Relecture de sécurité sans résultat, tour 2');
  assert.equal(factText({ kind: 'plan', by: 'daemon', at: 0, phase: 'building' }), 'Plan remis · Code');
  assert.equal(factText({ kind: 'review_end', by: 'daemon', at: 0, axis: 'logic', round: 1, status: 'complete' }), 'Relecture de la logique rendue, tour 1', 'an older daemon');
  const ended = (blocking, remarks) => factText({ kind: 'review_end', by: 'daemon', at: 0, axis: 'threat', round: 2, status: 'complete', blocking, remarks });
  for (const [blocking, remarks, says] of [
    [2, undefined, '2 objections graves'],
    [2, 0, '2 objections graves'],
    [1, 2, '1 objection grave, 2 remarques'],
    [0, 0, 'rien de bloquant'],
    [0, 1, 'rien de bloquant, 1 remarque'],
    [0, 3, 'rien de bloquant, 3 remarques'],
  ])
    assert.equal(ended(blocking, remarks), `Relecture de sécurité, tour 2 : ${says}`);
});

test('a list, which gives no why, still tells which step sent the change back', () => {
  const whole = order('reviewing', { evidence: [{ name: 'checks.required', state: 'given' }, refused], action: `review.logic: ${refused.why}` });
  const row = { ...whole, evidence: whole.evidence.map(({ name, state }) => ({ name, state })) };
  assert.equal(marks(row), marks(whole));
  assert.equal(flowOf(row).from, 'reviewing');
  const asleep = { ...row, action: `sleeps until Fleet wakes it for ${row.action}; its PR was not read: timeout` };
  assert.equal(marks(asleep), marks(whole));
  // Its own reading has every why, also when the agent asks something. A piece that moved since keeps its new state.
  const asking = { ...row, who: 'owner', action: 'answer its question: `fleet context --question q1`' };
  assert.equal(flowOf(asking).from, undefined);
  assert.equal(flowOf(detailed(asking, whole)).from, 'reviewing');
  const step = order('building', { evidence: [{ name: 'step.change-log', state: 'missing' }], action: 'step.change-log: this version was not handed over' });
  assert.equal(flowOf(step).steps[1].pieces[0].why, 'this version was not handed over');
  const mended = { ...row, evidence: row.evidence.map(({ name }) => ({ name, state: 'given' })) };
  assert.deepEqual(detailed(mended, whole).evidence.map(({ state }) => state), ['given', 'given']);
});

const answered = (axis = 'logic', n = 1) => ({ name: `review.${axis}`, state: 'missing', why: `round 2 of the ${axis} review has ${n} blocking, which only its agent answered` });
const contested = (n, evidence) => {
  const hold = `${n} blocking objection${n > 1 ? 's' : ''} that only its agent answered: \`fleet order retry web-1\` has the change checked again, or merge its PR on GitHub as it is`;
  return order('reviewing', { who: 'owner', hold, action: hold, evidence });
};

/** The line of a list, as `page.rs` writes it: a piece is its name and its state alone. */
const listed = (one) => ({ ...one, evidence: one.evidence.map(({ name, state }) => ({ name, state })) });

test('a fact has the sign of what it changes', () => {
  const tone = (kind, more) => factTone({ kind, by: 'daemon', at: 0, ...more });
  const ended = (blocking, status = 'complete') => tone('review_end', { axis: 'logic', round: 1, status, blocking });
  assert.deepEqual([ended(0), ended(1), ended(undefined, 'void'), ended(undefined)], ['success', 'destructive', 'warning', 'next'], 'an older daemon does not say what it found');
  assert.deepEqual(['reviewing', 'ready', 'delivered'].map((phase) => tone('pull', { phase })), ['success', 'success', 'success']);
  assert.deepEqual(['admitted', 'planning', 'building', 'checking'].map((phase) => tone('phase', { phase })), ['next', 'next', 'next', 'next']);
  assert.equal(tone('plan', { phase: 'building' }), 'success');
  assert.equal(tone('phase', { phase: 'abandoned' }), 'muted');
  assert.deepEqual(['stalled', 'lost', 'back'].map((kind) => tone(kind)), ['warning', 'destructive', 'success']);
  assert.deepEqual(['review', 'wake', 'retry', 'suspend', 'resume', 'what a later daemon says'].map((kind) => tone(kind)), Array(6).fill('next'));
});

test('what a review left is one of four things, the same in the list, the sentences, the evidence and the journal', () => {
  const review = (state, why) => [{ name: 'review.logic', state, why }];
  const ended = (round, blocking) => ({ kind: 'review_end', by: 'daemon', at: 0, axis: 'logic', round, status: 'complete', blocking });
  const failed = 'the logic review failed 2 times: no login';
  const wrong = 'round 2 of the logic review has 1 blocking: fix or refute each, then `fleet order submit` with `--findings`';
  for (const [name, one, list, now, then, why, fact, journal] of [
    [
      'favourable', order('ready', { who: 'owner', action: 'merge https://github.com/acme/web/pull/7 on GitHub', evidence: review('given') }),
      'Prêt à fusionner', 'Il ne manque que ta fusion.', /^$/, undefined,
      ended(1, 0), 'Relecture de la logique, tour 1 : rien de bloquant',
    ],
    [
      'answered', contested(1, [answered()]),
      'Une objection', 'Seul son agent a répondu à 1 objection grave.', /^Fais vérifier sa réponse, ou fusionne la PR sur GitHub telle quelle\.$/,
      'Le tour 2 de la relecture de la logique a 1 objection grave, et seul son agent y a répondu',
      ended(2, 1), 'Relecture de la logique, tour 2 : 1 objection grave',
    ],
    [
      'PR not read', order('reviewing', { who: 'fleet', action: 'reads the PR again after its start', evidence: review('unread') }),
      'Relit la PR', 'Relit la PR après son démarrage.', /Tu n’as rien à faire\.$/, undefined,
      { ...ended(2), status: 'void' }, 'Relecture de la logique sans résultat, tour 2',
    ],
    [
      'no reviewer', order('reviewing', { who: 'owner', action: `${failed}. Mend it, then \`fleet order retry web-1\``, evidence: review('missing', failed) }),
      'Relecture en panne', 'La relecture n’a pas pu se faire, deux fois.', /^$/, 'La relecture de la logique a échoué 2 fois : no login',
      { ...ended(2), status: 'void' }, 'Relecture de la logique sans résultat, tour 2',
    ],
    [
      'new version', order('reviewing', { action: `review.logic: ${wrong}`, evidence: review('missing', wrong) }),
      'Corrige un défaut', 'La relecture a trouvé 1 point bloquant. Claude le corrige.', /^Ensuite : nouveaux contrôles/,
      'Le tour 2 de la relecture de la logique a 1 point bloquant à corriger ou à réfuter',
      { kind: 'submit', by: 'agent', at: 0 }, 'Version remise',
    ],
  ]) {
    const flow = flowOf(one);
    assert.equal(word(one), list, name);
    const said = told(one);
    assert.equal(said[0], now, name);
    assert.match(said[1], then, name);
    const piece = flow.steps[3].pieces[0];
    assert.equal(piece.why && say(piece.why), why, name);
    assert.equal(isContested(piece), name === 'answered', name);
    assert.equal(factText(fact), journal, name);
  }
});

test('an order to arbitrate waits at the review, and counts what both reviews object to', () => {
  const both = contested(3, [answered(), answered('threat', 2)]);
  assert.equal(marks(both), 'done done done mine next');
  assert.equal(flowOf(both).from, undefined);
  assert.equal(word(both), '3 objections');
  assert.equal(told(both)[0], 'Seul son agent a répondu à 3 objections graves.');
  assert.equal(say(answered('threat', 2).why), 'Le tour 2 de la relecture de sécurité a 2 objections graves, et seul son agent y a répondu');
  assert.equal(marks(listed(both)), marks(both), 'a list, which gives no why');
  assert.equal(word(listed(both)), word(both), 'a list, which gives no why');
  const aside = { ...both, who: 'nobody', hold: null, suspended: 'Plus tard.', action: 'suspended' };
  assert.equal(marks(aside), 'done done done stopped next');
  assert.equal(word(aside), 'Suspendu');
  assert.ok(flowOf(aside).steps[3].pieces.every(isContested), 'nothing is lifted while it is put aside');
});

test('an order to arbitrate names the checks that nothing requires beside what it asks, once', () => {
  const held = contested(1, [answered()]);
  const optional = { failed: ['compare'], more: 0, running: false, whole: true };
  const one = { ...held, action: `${held.hold}; look first at its optional checks that failed: compare`, pr: { weakened: [], optional } };
  assert.deepEqual(lines(one), ['Contrôle facultatif en échec : compare']);
  assert.deepEqual(told(one), told(held));
  assert.equal(word(one), word(held));
});

test('an order merged before its review was given says so, in the list as on its page', () => {
  const logic = (state, why) => ({ name: 'review.logic', state, why });
  for (const [review, mark] of [
    [answered(), 'stopped'],
    [answered('threat'), 'stopped'],
    [logic('missing', 'round 1 of the logic review has 2 blocking: fix or refute each, then `fleet order submit` with `--findings`'), 'stopped'],
    [logic('waiting', 'round 1 starts once the required checks pass'), 'stopped'],
    [logic('given'), 'done'],
    [logic('declared'), 'done'],
  ]) {
    const plan = { name: 'plan.archived', state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' };
    const merged = order('delivered', { who: 'nobody', evidence: [review, plan] });
    for (const one of [merged, listed(merged)]) assert.equal(marks(one), `done done done ${mark} done`, `${review.name} ${review.state}`);
  }
  const red = order('delivered', { who: 'nobody', evidence: [{ name: 'checks.required', state: 'missing', why: 'tests failed' }, logic('given')] });
  for (const one of [red, listed(red)]) assert.equal(marks(one), 'done done stopped done done', 'nor did it wait for its checks');
  const ready = order('ready', { who: 'fleet', action: 'reads the PR again after its start', evidence: [logic('unread')] });
  assert.equal(marks(listed(ready)), 'done done done done now', 'given, for the PR as last read');
});

test('the list says when Fleet reads the PR again, and not that a review goes on', () => {
  const says = (phase, action) => word(order(phase, { who: 'fleet', action }));
  assert.equal(says('ready', 'reads the PR again after its start'), 'Relit la PR');
  assert.equal(says('reviewing', 'reads the PR again; the last try failed: gh: HTTP 502'), 'Relit la PR');
  assert.equal(says('reviewing', 'review.logic: round 1 runs'), 'En relecture');
  assert.equal(says('reviewing', 'review.logic: round 3 runs'), 'Relecture, tour 3', 'one that found something came before');
  assert.equal(says('ready', 'takes https://github.com/acme/web/pull/7 out of draft'), 'Fleet s’en occupe');
});

test('the cost of an order says when more was used, and of a step whether it used none', () => {
  const plain = (text) => text.replace(/\s/g, ' ');
  const says = (total, whole = true) => plain(costOf({ cost: { total, steps: {}, whole } }));
  assert.equal(says(812), '812');
  assert.equal(says(1_240_300), '1 240 300');
  assert.equal(says(2_430_000, false), 'au moins 2 430 000');
  assert.equal(says(0, false), 'pas encore comptés');
  assert.equal(costOf({}), 'pas encore comptés');
  const step = (cost, phase) => plain(costIn({ cost }, phase));
  const cost = { total: 1_598_000, steps: { building: 1_240_000 }, whole: true };
  assert.equal(step(cost, 'building'), '1 240 000');
  assert.equal(step(cost, 'checking'), 'aucun');
  assert.equal(step({ ...cost, whole: false }, 'checking'), 'non compté', 'nobody knows');
  assert.equal(step({ ...cost, total: 0 }, 'building'), '', 'nothing is counted yet');
});

test('a study says what it read, and that the rest is unknown', () => {
  const told = { orders: 10, projects: { api: 3, web: 7 }, tools: { claude: 6, codex: 3, unknown: 1 }, traces: { none: 2, part: 1, unknown: 1, whole: 6 } };
  assert.deepEqual(readBy(told), [
    ['Projet', 'web pour 7 ordres, api pour 3'],
    ['Agent', 'Claude Code pour 6 ordres, Codex pour 3, inconnu pour 1'],
    ['Traces', 'lues pour 6 ordres, seulement le journal pour 2, lues en partie pour 1, lecture inconnue pour 1'],
  ]);
  assert.equal(readBy({ ...told, tools: { claude: 10, codex: 1 } })[1][1], 'Claude Code pour 10 ordres, Codex pour 1 (un ordre qui change d’agent compte pour chacun)');
  assert.deepEqual(readBy({ orders: 1, projects: { web: 1 }, tools: { gemini: 1 }, traces: { skimmed: 1 } }).map(([, text]) => text), ['web pour 1 ordre', 'gemini pour 1 ordre', 'skimmed pour 1 ordre']);
  for (const untold of [undefined, null]) {
    const rows = readBy({ orders: 10, projects: untold, tools: untold, traces: untold });
    assert.deepEqual(rows, [['Projet', 'inconnu'], ['Agent', 'inconnu'], ['Traces', 'détail inconnu']]);
  }
});

test('an improvement names each order it rests on once, with its project', () => {
  const quoted = (study, ...orders) => ({ study, evidence: orders.map(([order, project, id]) => ({ id, order, project, quote: 'q' })) });
  const all = { last: { id: 'study-2', orders: 2 }, earlier: [{ id: 'study-1', orders: 10 }] };
  const twice = [['export', 'web'], ['export', 'api'], ['export', 'web']];
  assert.equal(restsOn(quoted('study-1', ...twice), all), 'S’appuie sur 2 des 10 ordres lus : export (web), export (api).');
  assert.equal(restsOn(quoted('study-2', ...twice), all), 'S’appuie sur 2 ordres : export (web), export (api).');
  const again = [['export', 'web', 'o-1'], ['export', 'web', 'o-2'], ['export', 'web', 'o-1']];
  assert.equal(restsOn(quoted('study-1', ...again), all), 'S’appuie sur 2 des 10 ordres lus : export (web), export (web).', 'two orders can share a name');
  assert.equal(restsOn(quoted(undefined, ['export']), { last: { orders: 10 } }), 'S’appuie sur 1 ordre : export.', 'an older daemon names no study: the last one may be another');
});

test('a study that found nothing says so, whatever an earlier one found', () => {
  const last = { id: 'study-2', status: 'complete', orders: 10, startedAt: 1, endedAt: 2, reason: null, model: null, partial: 0 };
  const said = (...improvements) => studyState({ last, improvements }, () => 'hier');
  assert.equal(said({ study: 'study-1' }), '10 ordres analysés hier. Rien à proposer.');
  assert.equal(said({ study: 'study-1' }, { study: 'study-2' }), '10 ordres analysés hier.');
  assert.equal(said({}), '10 ordres analysés hier.');
});

test('a block holds an order only when it is whole', () => {
  const block = (text) => [`\`\`\`ordre\n${text}\n\`\`\``, text];
  const words = 'projet: web\nnom: menu-clavier\n\n# Ouvrir le menu\n\nAu clavier.';
  const draft = draftOf(...block(words));
  assert.deepEqual(draft, { project: 'web', slug: 'menu-clavier', task: '# Ouvrir le menu\n\nAu clavier.' });
  const placed = draftOf(...block(words.replace('nom:', 'dépôt: /work/My web \nnom:')));
  assert.deepEqual(placed, { ...draft, repo: '/work/My web' });
  assert.equal(draftOf(...block(words.replace('nom:', 'dépôt: team/web\nnom:'))), undefined);
  // Still being written, or cut by the daemon.
  assert.equal(draftOf('```ordre\n' + words, words), undefined);
  for (const end of ['~~~', '``']) assert.equal(draftOf(`\`\`\`ordre\n${words}\n${end}`, words), undefined);
  assert.equal(draftOf(`\`\`\`\`ordre\n${words}\n\`\`\``, words), undefined);
  for (const wrong of ['projet: web\n\nSans nom', 'projet: web\nnom: Menu Clavier\n\nMajuscules', 'projet: web\nnom: vide\n\n '])
    assert.equal(draftOf(...block(wrong)), undefined, wrong);
  const order = { project: 'web', slug: 'menu-clavier', title: 'Ouvrir le menu', phase: 'building' };
  assert.equal(sameAs(order, draft), true);
  assert.equal(sameAs({ ...order, phase: 'abandoned' }, draft), false);
  assert.equal(sameAs({ ...order, title: 'Autre chose' }, draft), false);
  // Started again, or another order that has such a name by itself.
  assert.equal(sameAs({ ...order, slug: 'menu-clavier-r2', asked: 'menu-clavier' }, draft), true);
  assert.equal(sameAs({ ...order, slug: 'menu-clavier-r2' }, draft), false);
  assert.equal(sameAs({ ...order, repo: '/work/My web' }, placed), true);
  assert.equal(sameAs({ ...order, repo: '/work/api' }, placed), false);
});

test('what an act left behind it is told from what was there before', () => {
  const from = 10_000_000;
  const source = daemon('orders.rs');
  const asked = (kind, at = from + 1, by = 'owner') => ({ order: whole('export', 'reviewing', from, { facts: [{ kind, by, at }] }) });
  for (const kind of ['retry', 'suspend', 'resume']) {
    assert.ok(source.includes(`.step_order(&order, order.phase, "${kind}", "owner", `), kind);
    const act = { act: kind, id: 'export', reason: 'Demain' };
    assert.equal(receiptOf(act, asked(kind), from), 'export');
    for (const other of [asked(kind, from), asked(kind, null), asked(kind, from + 1, 'daemon'), asked('phase')])
      assert.equal(receiptOf(act, other, from), undefined, kind);
  }
  const abandon = { act: 'abandon', id: 'export', reason: 'Plus utile' };
  assert.equal(receiptOf(abandon, { order: whole('export', 'abandoned', from) }, from), 'export');
  assert.equal(receiptOf(abandon, asked('phase'), from), undefined);

  const start = { act: 'start', project: 'web', slug: 'menu', task: 'Ouvrir le menu' };
  const list = (own = {}, closed = false) => {
    const rows = [row(whole('menu-1', 'admitted', from, { slug: 'menu', title: 'Ouvrir le menu', createdAt: from, ...own }))];
    return { open: closed ? [] : rows, closed: closed ? rows : [] };
  };
  assert.equal(receiptOf(start, list(), from), 'menu-1');
  assert.equal(receiptOf(start, list({}, true), from), 'menu-1');
  for (const other of [{ createdAt: from - 1 }, { title: 'Fermer le menu' }, { project: 'api' }, { slug: 'menus' }]) assert.equal(receiptOf(start, list(other), from), undefined);

  const study = (study) => ({ open: [], closed: [], ...(study && { study: { every: 10, unread: 0, last: null, improvements: [], ...study } }) });
  assert.equal(receiptOf({ act: 'study' }, study({ last: { id: 'study-2', startedAt: from } }), from), 'study-2');
  for (const other of [undefined, {}, { last: { id: 'study-1', startedAt: from - 1 } }, { last: { id: 'study-1' } }]) assert.equal(receiptOf({ act: 'study' }, study(other), from), undefined);
  const improvements = [{ id: 'a', state: 'started', work: 'menu-1' }, { id: 'b', state: 'dismissed' }, { id: 'c', state: 'open' }];
  const found = (act, id) => receiptOf({ act, id }, study({ improvements }), from);
  assert.deepEqual(['a', 'b', 'c', 'd'].map((id) => found('improve', id)), ['menu-1', undefined, undefined, undefined]);
  assert.deepEqual(['a', 'b', 'c', 'd'].map((id) => found('dismiss', id)), [undefined, 'b', undefined, undefined]);
});

test('a lost learning reply needs the matching decision on a newer revision', () => {
  const found = (change, state, fields, revision = 7) => receiptOf(
    { act: 'learn', id: 'i1-1', revision: 5, change },
    { study: { improvements: [{ id: 'i1-1', state, work: state === 'started' ? 'work' : null, learning: { revision, ...fields } }] } },
    1000,
  );
  const dismiss = { kind: 'dismiss', reason: 'later' };
  assert.equal(found(dismiss, 'dismissed', { reason: 'costly' }), undefined);
  assert.equal(found(dismiss, 'dismissed', { reason: 'later' }, 5), undefined);
  assert.equal(found(dismiss, 'dismissed', { reason: 'later' }), 'i1-1');
  assert.equal(found({ kind: 'launch' }, 'dismissed', { reason: 'later' }), undefined);
  assert.equal(found({ kind: 'launch' }, 'started', { edited: false, reportIncluded: false }), 'work');
  assert.equal(found({ kind: 'launch', request: 'My new brief' }, 'started', { edited: true, reportIncluded: false }), undefined);
  assert.equal(found({ kind: 'launch', includeReport: true }, 'started', { edited: false, reportIncluded: false }), undefined);
  assert.equal(found({ kind: 'activate' }, 'started', { activatedAt: null }), undefined);
  assert.equal(found({ kind: 'activate' }, 'started', { activatedAt: 900 }), 'i1-1');
  const verdict = { value: 'helped', finding: 'Fewer calls', orders: ['one'] };
  const change = { kind: 'verdict', verdict: verdict.value, finding: verdict.finding, orders: verdict.orders };
  assert.equal(found(change, 'started', { verdict }), 'i1-1');
  for (const other of [{ finding: 'Changed' }, { orders: [] }, { orders: ['two'] }, { value: 'harmed' }]) {
    assert.equal(found(change, 'started', { verdict: { ...verdict, ...other } }), undefined);
  }
});

test('a lost outcome reply can only be verified on the order with the matching owner observation', () => {
  const change = { kind: 'outcome', cause: 'execution', outcome: 'escaped', pr: 7 };
  const receipt = (fields, sent = change, id = 'o1', phase = 'delivered') => receiptOf(
    { act: 'learn', id: 'o1', revision: 4, change: sent },
    { order: { id, phase, facts: [], learning: { revision: 6, source: 'owner', ...change, ...fields } } }, 1000);
  assert.equal(receipt({}), 'o1');
  assert.equal(receipt({}, change, 'o2'), undefined);
  for (const other of [{ revision: 4 }, { source: null }, { cause: 'unknown' }, { outcome: 'corrected' }, { pr: 8 }]) {
    assert.equal(receipt(other), undefined);
  }
  const restart = { ...change, outcome: 'unknown', pr: undefined, restart: 'o2' };
  const abandoned = { outcome: 'abandoned', pr: null, restart: 'o2', restartSource: 'owner' };
  assert.equal(receipt(abandoned, restart, 'o1', 'abandoned'), 'o1');
  assert.equal(receipt({ ...abandoned, restartSource: 'request' }, restart, 'o1', 'abandoned'), undefined);
});

test('the Chief is told to write an order as the window reads it', () => {
  const told = daemon('conversation.rs').match(/```ordre[^]*?```/)[0].replace(/\\n/g, '\n');
  assert.match(told, /^```ordre\nprojet: <[^>]+>\ndépôt: <[^>]+>\nnom: <[^>]+>\n\n</);
});

test('an absent denominator or partial cost never looks like a measured zero', async () => {
  const { measure, interval, stageOf, awaitsReview } = await import('../src/learning.ts');
  const none = { metrics: { check: { eligible: 0, affected: 0, unknown: 2 } }, cost: { whole: 0, tokens: 0, missing: 1, partial: 1 } };
  assert.equal(measure('check', none), 'Non mesuré');
  assert.equal(measure('cost', none), 'Non mesuré');
  assert.equal(measure('plan', none), 'Non mesuré');
  const some = { metrics: { check: { eligible: 4, affected: 0, interval: [0, 0.4899] } }, cost: { whole: 2, tokens: 32 } };
  assert.equal(measure('check', some), '0 sur 4');
  assert.equal(measure('cost', some), '16 par ordre');
  assert.equal(interval('check', some), '0–49 %');
  assert.equal(interval('plan', some), undefined);
  const merged = { stage: 'merged', bound: true };
  assert.equal(stageOf(merged), 'à activer');
  assert.equal(awaitsReview(merged), true);
  assert.equal(awaitsReview({ ...merged, bound: false }), false);
  assert.equal(awaitsReview({ ...merged, bound: false, needsConfirmation: true }), true);
  assert.equal(awaitsReview({ stage: 'observing', horizon: 10, comparison: { after: { orders: 9 } } }), false);
  assert.equal(awaitsReview({ stage: 'observing', horizon: 10, comparison: { after: { orders: 10 } } }), true);
  const active = { stage: 'observing', activatedAt: 1, horizon: 10 };
  const day = 86_400_000;
  assert.equal(awaitsReview(active, 29 * day + 1), false);
  assert.equal(awaitsReview(active, 30 * day + 1), true);
  assert.equal(awaitsReview({ ...active, activatedAt: null }, 60 * day), false);
  assert.equal(awaitsReview({ ...active, comparison: { after: { orders: 1, scanned: 40 } } }, day), true);
  assert.equal(awaitsReview({ ...active, comparison: { after: { orders: 0, truncated: true } } }, day), true);
  assert.equal(awaitsReview({ stage: 'unknown', canVerify: true, bound: true }), true);
  assert.equal(awaitsReview({ stage: 'unknown', canVerify: true, bound: false }), false);
  assert.equal(awaitsReview({ stage: 'unknown', canVerify: true, bound: false, needsConfirmation: true }), true);
  assert.equal(stageOf({ stage: 'evaluated', verdict: { value: 'harmed' } }), 'effet négatif');
  assert.equal(awaitsReview(undefined), false);
});

test('owner feedback has a comprehensible refusal and never reuses a different thread with the same id', async () => {
  const { improvingOf } = await import('../src/factory.ts');
  const board = { desktop: { missions: [{ members: [{ id: 'old' }] }] } };
  const legacy = { state: 'started', work: 'old', learning: { stage: 'unknown', workKind: null } };
  assert.equal(improvingOf({ study: { improvements: [legacy] } }, board)[0]?.member.id, 'old');
  for (const stage of ['merged', 'unknown', 'abandoned', 'observing', 'evaluated']) {
    const one = { state: 'started', work: 'old', learning: { stage, workKind: 'thread' } };
    assert.deepEqual(improvingOf({ study: { improvements: [one] } }, board), []);
  }
  assert.match(refusal('the assessment changed, read it again before deciding'), /changé/);
  assert.match(refusal('the observations changed, repeat the experiment'), /essai/);
});

test('a newer board cannot substitute another project or generation for the launched thread', async () => {
  const { improvingOf } = await import('../src/factory.ts');
  const member = { id: 'reused', project: 'api', generation: 'first', state: 'working', pr: { state: 'OPEN', number: 12 } };
  const board = { desktop: { missions: [{ members: [member] }] } };
  for (const stage of ['working', 'blocked', 'unknown']) {
    const learning = { stage, workKind: 'thread', pr: 12 };
    const one = { state: 'started', target: 'web', work: member.id, learning };
    const page = { study: { improvements: [one] } };
    member.project = 'api';
    assert.deepEqual(improvingOf(page, board), []);
    member.project = 'web';
    assert.equal(improvingOf(page, board)[0]?.member, member);
    learning.workGeneration = 'first';
    member.generation = 'second';
    assert.deepEqual(improvingOf(page, board), []);
    member.generation = 'first';
    assert.equal(improvingOf(page, board)[0]?.member, member);
  }
});

test('witness labels preserve the id for ambiguous names and missing metadata', async () => {
  const { witnessName } = await import('../src/learning.ts');
  const same = { slug: 'menu', project: 'web' };
  const progress = { witnesses: { o1: same, o2: same, o3: { ...same, project: 'api' } } };
  assert.equal(witnessName(progress, 'o1'), 'menu (web) · o1');
  assert.equal(witnessName(progress, 'o2'), 'menu (web) · o2');
  assert.equal(witnessName(progress, 'o3'), 'menu (api)');
  assert.equal(witnessName(progress, 'o4'), 'o4');
  assert.equal(witnessName({}, 'o4'), 'o4');
});

test('an ended thread with an outstanding PR remains visible and counts once alongside due reviews', async () => {
  const { improvingOf } = await import('../src/factory.ts');
  const { dayOf } = await import('../src/works.ts');
  const member = {
    id: 'old',
    project: 'web',
    state: 'resolved',
    fact: 'done',
    pr: { state: 'OPEN', number: 12, url: 'https://github.com/acme/web/pull/12' },
  };
  const board = {
    at: '2026-01-01T10:00:00Z',
    sources: [],
    needsYou: { questions: { items: [], more: 0 } },
    desktop: { agents: [], missions: [{ members: [member], decisions: [] }], history: { version: 1, epoch: 'e', reset: false, total: 0, items: [], next: null } },
    prs: null,
  };
  const one = { id: 'a', target: 'web', title: 'Améliorer les tests', state: 'started', work: 'old', learning: { stage: 'unknown', workKind: 'thread', bound: true, canVerify: true, pr: 12 } };
  const closed = { id: 'b', target: 'web', title: 'Autre règle', state: 'started', work: 'prior', learning: { stage: 'merged', workKind: 'order', bound: true } };
  const page = { study: { improvements: [one, closed] } };
  assert.deepEqual(improvingOf(page, board).map((x) => x.one.id), ['a']);
  assert.deepEqual(dueReviews(page.study, board.at).map((x) => x.id), ['a', 'b']);

  // Without PR list read: the ended improvement thread waits once for the owner.
  const withoutPrs = dayOf({ board, agents: [], waits: [], orders: [], improving: improvingOf(page, board) });
  assert.equal(withoutPrs.waits.length, 1);

  // With the same PR also present in board.prs: still counts once, never twice.
  const withPrsBoard = {
    ...board,
    prs: {
      total: 1,
      read: 1,
      readAt: board.at,
      groups: [{ key: 'merge', items: [{ repo: 'acme/web', number: 12, title: 'Improve', fact: 'Ready to merge', head: null, updatedAt: null, forYou: true }] }],
      requests: [],
    },
  };
  const withPrs = dayOf({ board: withPrsBoard, agents: [], waits: [], orders: [], improving: improvingOf(page, withPrsBoard) });
  assert.equal(withPrs.waits.length, 1);

  // Alongside halted orders: one outage plus one waiting improvement.
  const open = ['c', 'd', 'e'].map((id) => ({ ...order('building', halts('/app/fleet is gone')), id }));
  const halted = dayOf({ board, agents: [], waits: [], orders: open, improving: improvingOf(page, board) });
  assert.equal(halted.waits.length + (halted.outage ? 1 : 0), 2);

  one.learning.canVerify = false;
  assert.deepEqual(dueReviews(page.study, board.at).map((x) => x.id), ['b']);
  one.learning.pruned = true;
  assert.deepEqual(improvingOf(page, board), []);
  assert.equal(dayOf({ board, agents: [], waits: [], orders: [], improving: improvingOf(page, board) }).waits.length, 0);
  closed.learning.stage = 'evaluated';
  assert.deepEqual(dueReviews(page.study, board.at), []);
});
