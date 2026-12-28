import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checksLine, lineCount, patchLines, unfolded } from '../src/pull.ts';

const check = (name, status = 'SUCCESS') => ({ name, status, url: 'https://ci.example.test/' + name });
const green = (n) => Array.from({ length: n }, (_, i) => check('vert ' + i));
const red = (...names) => names.map((name) => check(name, 'FAILURE'));

/** The sentence as it reads. A red check in it is a part of its own, which leads to its page. */
const said = (items, partial = false, moment = undefined) =>
  checksLine({ items, partial, summary: null }, moment)
    .map((part) => (typeof part === 'string' ? part : `« ${part.name} »`))
    .join('')
    .replaceAll('\u00a0', ' ');

test('the checks are green in one sentence', () => {
  assert.equal(said(green(8)), 'Les huit contrôles sont verts.');
  assert.equal(said(green(16)), 'Les seize contrôles sont verts.');
  assert.equal(said(green(17)), 'Les 17 contrôles sont verts.');
  assert.equal(said(green(1)), 'Le contrôle est vert.');
});

test('a red check is named after the count of the green ones', () => {
  assert.equal(said([...green(7), ...red('prix')]), 'Sept contrôles sur huit sont verts, « prix » est rouge.');
  assert.equal(said([...green(1), ...red('prix')]), 'Un contrôle sur deux est vert, « prix » est rouge.');
  assert.equal(said(red('prix')), 'Le contrôle « prix » est rouge.');
  assert.equal(
    said([...green(6), ...red('envoi', 'prix')]),
    'Six contrôles sur huit sont verts, « envoi » et « prix » sont rouges.',
  );
  assert.equal(said(red('envoi', 'prix')), 'Les contrôles « envoi » et « prix » sont rouges.');
});

test('every way to fail is red', () => {
  for (const status of ['FAILURE', 'ERROR', 'TIMED_OUT', 'STARTUP_FAILURE', 'ACTION_REQUIRED'])
    assert.equal(said([check('prix', status)]), 'Le contrôle « prix » est rouge.', status);
});

test('only a red check leads to its own page', () => {
  const items = [...red('prix'), ...green(7), check('page', 'CANCELLED')];
  const links = checksLine({ items, partial: false, summary: 'FAILURE' }).filter((part) => typeof part !== 'string');
  assert.deepEqual(links, red('prix'));
});

test('three names at most are said', () => {
  assert.equal(
    said([...green(5), ...red('a', 'b', 'c')]),
    'Cinq contrôles sur huit sont verts, « a », « b » et « c » sont rouges.',
  );
  assert.equal(
    said([...green(4), ...red('a', 'b', 'c', 'd')]),
    'Quatre contrôles sur huit sont verts, « a », « b », « c » et un autre sont rouges.',
  );
  assert.equal(said(red('a', 'b', 'c', 'd', 'e')), 'Les contrôles « a », « b », « c » et deux autres sont rouges.');
});

test('while checks run, the green ones are not counted', () => {
  for (const status of ['IN_PROGRESS', 'QUEUED', 'PENDING', 'WAITING', 'REQUESTED', 'EXPECTED'])
    assert.equal(said([...green(5), check('prix', status)]), 'Un contrôle tourne encore.', status);
  const running = (n) => green(n).map(({ name }) => check(name, 'IN_PROGRESS'));
  assert.equal(said([...green(5), ...running(3)]), 'Trois contrôles tournent encore.');
  assert.equal(
    said([...green(5), ...red('prix'), ...running(2)]),
    'Le contrôle « prix » est rouge, deux autres tournent encore.',
  );
  assert.equal(said([...red('prix'), ...running(1)]), 'Le contrôle « prix » est rouge, un autre tourne encore.');
});

test('what ran at an old reading carries its moment', () => {
  const running = [check('envoi', 'QUEUED'), check('page', 'IN_PROGRESS')];
  assert.equal(said(running, false, 'à 08:10'), 'Deux contrôles tournaient encore à 08:10.');
  assert.equal(said(running, false, 'le 3 déc.'), 'Deux contrôles tournaient encore le 3 déc.');
  assert.equal(
    said([...red('prix'), check('envoi', 'QUEUED')], true, 'à 08:10'),
    'Le contrôle « prix » est rouge, un autre tournait encore à 08:10, d’autres n’ont pas été lus.',
  );
  assert.equal(said(green(8), false, 'à 08:10'), 'Les huit contrôles sont verts.');
});

test('a check that ended without a result is not green', () => {
  assert.equal(
    said([...green(7), check('prix', 'CANCELLED')]),
    'Sept contrôles sur huit sont verts, « prix » n’a pas de résultat.',
  );
  assert.equal(
    said([...green(5), ...red('envoi'), check('prix', 'STALE'), check('page', 'CANCELLED')]),
    'Cinq contrôles sur huit sont verts, « envoi » est rouge, « prix » et « page » n’ont pas de résultat.',
  );
  assert.equal(said([check('prix', 'A_NEW_STATUS')]), 'Le contrôle « prix » n’a pas de résultat.');
});

test('a check that had nothing to do is left out', () => {
  const idle = [check('page', 'SKIPPED'), check('avis', 'NEUTRAL')];
  assert.equal(said([...green(2), ...idle]), 'Les deux contrôles sont verts.');
  assert.equal(said(idle), 'Aucun contrôle n’a tourné.');
  assert.equal(said([]), 'Aucun contrôle n’a tourné.');
});

test('a partial reading never says that all the checks are green', () => {
  assert.equal(said(green(50), true), '50 contrôles sont verts, d’autres n’ont pas été lus.');
  assert.equal(said(green(1), true), 'Un contrôle est vert, d’autres n’ont pas été lus.');
  assert.equal(
    said([...green(7), ...red('prix')], true),
    'Sept contrôles sont verts, « prix » est rouge, d’autres n’ont pas été lus.',
  );
  assert.equal(said([], true), 'Les contrôles n’ont pas tous été lus.');
});

const patch = [
  '@@ -10,4 +10,5 @@ export function rates() {',
  ' const day = today();',
  '-  return cache.get(day);',
  '+  const saved = cache.get(day);',
  '+  return saved;',
  ' }',
  '\\ No newline at end of file',
].join('\n');
const file = (path, more) => ({ path, status: 'modified', partial: false, patch, ...more });

test('the lines of a file are counted in its changes', () => {
  assert.deepEqual(lineCount(file('rates.ts')), { added: 2, removed: 1 });
  assert.deepEqual(lineCount(file('rates.ts', { patch: '@@ -1,0 +1 @@\n+' })), { added: 1, removed: 0 });
});

test('a changed line that starts with two dashes or two pluses is not taken for a header', () => {
  const sql = '@@ -1 +1 @@\n--- the rate of the day\n+++ counter';
  assert.deepEqual(lineCount(file('rates.sql', { patch: sql })), { added: 1, removed: 1 });
});

test('a cut file and a file without its changes have no count', () => {
  assert.equal(lineCount(file('rates.ts', { partial: true })), undefined);
  assert.equal(lineCount(file('logo.png', { partial: true, patch: null })), undefined);
});

test('a line of the changes keeps its sign apart from its code', () => {
  assert.deepEqual(patchLines(patch), [
    { text: '@@ -10,4 +10,5 @@ export function rates() {' },
    { sign: ' ', text: 'const day = today();' },
    { sign: '-', text: '  return cache.get(day);' },
    { sign: '+', text: '  const saved = cache.get(day);' },
    { sign: '+', text: '  return saved;' },
    { sign: ' ', text: '}' },
    { text: '\\ No newline at end of file' },
  ]);
});

test('the files unfolded are the first ones with something to read, then what was chosen', () => {
  const files = [file('logo.png', { partial: true, patch: null }), file('a.ts'), file('b.ts'), file('c.ts')];
  const open = (first, chosen) => [...unfolded(files, first, chosen && new Map(chosen))];
  assert.deepEqual(open(0), []);
  assert.deepEqual(open(1), ['a.ts']);
  assert.deepEqual(open(Infinity), ['a.ts', 'b.ts', 'c.ts']);
  assert.deepEqual(open(1, [['a.ts', false], ['c.ts', true]]), ['c.ts']);
  assert.deepEqual(open(Infinity, [['b.ts', false], ['logo.png', true]]), ['a.ts', 'c.ts']);
});
