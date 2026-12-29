import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { factText, fails, say, span, stations } from '../src/factory.ts';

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
    ...sentences(part('orders/review.rs', '\npub fn turn(', '\n/// What the last review of each axis')),
    ...sentences(part('orders/drive.rs', '\npub fn stalled(', '\n}\n')),
  ];
  // They only join others, or stand inside one.
  const pieces = [', ', '{}: {}', '{}: {why}', '{action}; its PR was not read: {why}', 'no reason given', '; look first at {}', '{} {says}', '`fleet order abandon {} --reason <text>`, then start it again', '{why}. Mend it, then `fleet order retry <id>`'];
  // What stands in the place of each value.
  const filled = (text) =>
    text
      .replace('merge {} on GitHub{look}', 'merge https://github.com/acme/web/pull/7 on GitHub')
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
    .filter((text) => say(text) === text);
  assert.deepEqual(left, []);
});

test('a sentence inside another one is said in French too', () => {
  assert.equal(
    say('sleeps until Fleet wakes it for checks.required: build, test failed'),
    'En veille. Fleet le réveillera pour ceci : contrôles de GitHub : build, test en échec',
  );
  assert.equal(
    say('the threat review failed 2 times: no space left. Mend it, then `fleet order retry web-1`'),
    'La relecture de sécurité a échoué 2 fois : no space left. Corrige la cause, puis relance les relectures',
  );
  assert.equal(
    say('its agent writes the plan; its PR was not read: gh: HTTP 502'),
    'Écrit le plan. Sa PR n’a pas pu être lue : gh: HTTP 502',
  );
  assert.equal(say('something new'), 'something new');
});

test('a piece that failed is told from one that is only to come', () => {
  const piece = (why, state = 'missing') => ({ name: 'checks.required', state, why });
  assert.ok(fails(piece('build failed')));
  assert.ok(fails(piece('round 1 of the logic review has 2 blocking: fix')));
  assert.ok(!fails(piece('the branch has no PR')));
  assert.ok(!fails(piece('build failed', 'waiting')));
});

test('the line shows where an order is, was stopped or ended', () => {
  const order = (phase, ...steps) => ({
    phase, closedAt: ['delivered', 'abandoned'].includes(phase) ? 1 : null, evidence: [{ name: 'review.new', state: 'missing' }],
    tally: { ms: {} }, steps: ['admitted', ...steps].map((phase) => ({ phase, at: 0 })),
  });
  const states = (one) => stations(one).map(({ state }) => state);
  assert.deepEqual(states(order('building', 'planning', 'building')), ['done', 'now', 'next', 'next', 'next']);
  // Back to its checks after a new push.
  assert.deepEqual(states(order('checking', 'planning', 'building', 'reviewing', 'checking')), ['done', 'done', 'now', 'next', 'next']);
  assert.deepEqual(states(order('abandoned', 'planning', 'building', 'abandoned')), ['done', 'stopped', 'next', 'next', 'next']);
  assert.deepEqual(states(order('delivered', 'planning', 'delivered')), ['done', 'done', 'done', 'done', 'done']);
  // A recipe can ask for more than this window knows.
  assert.equal(stations(order('planning', 'planning'))[3].pieces[0].name, 'review.new');
});

test('lengths and facts are said in words', () => {
  const minutes = (n) => span(n * 60_000);
  assert.deepEqual([minutes(0), minutes(5), minutes(60), minutes(125), minutes(1440), minutes(1620)], [
    'moins d’une minute', '5 min', '1 h', '2 h 05', '1 j', '1 j 3 h',
  ]);
  assert.equal(factText({ kind: 'review_end', by: 'daemon', at: 0, axis: 'threat', round: 2, status: 'void' }), 'Relecture de sécurité sans résultat, tour 2');
  assert.equal(factText({ kind: 'plan', by: 'daemon', at: 0, phase: 'building' }), 'Plan remis · Code');
});
