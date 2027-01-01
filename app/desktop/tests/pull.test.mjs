import assert from 'node:assert/strict';
import { test } from 'node:test';
import { byFolder, checksLine, filesSay, folderRow, lineCount, madeByTool, patchLines, showBidi, sizeOf, stripBidi, unfolded, versionOf } from '../src/pull.ts';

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

test('a line of the changes keeps its sign and its number apart from its code', () => {
  assert.deepEqual(patchLines(patch), [
    { same: 9 },
    { was: 10, now: 10, sign: ' ', text: 'const day = today();' },
    { was: 11, sign: '-', text: '  return cache.get(day);' },
    { now: 11, sign: '+', text: '  const saved = cache.get(day);' },
    { now: 12, sign: '+', text: '  return saved;' },
    { was: 12, now: 13, sign: ' ', text: '}' },
    { text: 'Sans retour à la ligne finale' },
  ]);
});

test('the line ends of Windows are not a part of the code', () => {
  assert.deepEqual(patchLines('@@ -1 +1,2 @@\r\n const day = 1; // kept\r\n+const now = 2; // new'), [
    { was: 1, now: 1, sign: ' ', text: 'const day = 1; // kept' },
    { now: 2, sign: '+', text: 'const now = 2; // new' },
  ]);
});

test('a fold says how many lines stayed the same, before a change and between two', () => {
  const folds = (...lines) => patchLines(lines.join('\n')).flatMap(({ same }) => same ?? []);
  assert.deepEqual(folds('@@ -40,1 +40,2 @@', ' a', '+b', '@@ -60,2 +61,1 @@', ' a', '-b'), [39, 19]);
  assert.deepEqual(folds('@@ -1,1 +1,2 @@', ' a', '+b'), [], 'from the first line');
  assert.deepEqual(folds('@@ -0,0 +1,2 @@', '+a', '+b'), [], 'a new file');
  assert.deepEqual(folds('@@ -1,2 +0,0 @@', '-a', '-b'), [], 'a file that leaves');
  assert.deepEqual(folds('@@ -5,2 +4,0 @@', '-a', '-b'), [4], 'a hunk without a line of its own tells the one before it');
});

test('the numbers go on from one change to the next', () => {
  const lines = patchLines(['@@ -5,2 +5,1 @@', ' a', '-b', '@@ -9 +8 @@', '-c', '+d'].join('\n'));
  assert.deepEqual(
    lines.map(({ same, was, now }) => (same ? `(${same})` : `${was ?? ''}/${now ?? ''}`)),
    ['(4)', '5/5', '6/', '(2)', '9/', '/8'],
  );
});

const image = (path, more) => file(path, { partial: true, patch: null, ...more });

test('the size of several files is the one of the lines that show, and says when it is not whole', () => {
  assert.deepEqual(sizeOf([file('a.ts'), file('b.ts')]), { added: 4, removed: 2, whole: true });
  assert.deepEqual(sizeOf([file('a.ts'), file('b.ts', { partial: true })]), { added: 4, removed: 2, whole: false });
  assert.deepEqual(sizeOf([file('a.ts'), image('data.bin')]), { added: 2, removed: 1, whole: false });
  assert.deepEqual(sizeOf([file('a.ts'), image('logo.PNG')]), { added: 2, removed: 1, whole: true }, 'an image has no line');
  assert.deepEqual(sizeOf([file('a.ts'), image('b.ts', { status: 'renamed' })]), { added: 2, removed: 1, whole: false }, 'it can have others');
  assert.deepEqual(sizeOf([file('a.ts'), file('b.sh', { patch: '' })]), { added: 2, removed: 1, whole: false });
});

test('what a tool writes is known by its name', () => {
  for (const path of [
    'package-lock.json',
    'app/desktop/package-lock.json',
    'pnpm-lock.yaml',
    'Cargo.lock',
    'app/uv.lock',
    'go.sum',
    'src/__snapshots__/list.test.ts.snap',
    'tests/list.spec.ts-snapshots/list-linux.png',
    'tests/__screenshots__/list.png',
    'public/app.min.js',
    'public/app.js.map',
    'src/api/__generated__/types.ts',
    'src/api/schema.generated.ts',
    'proto/user_pb2.py',
    'proto/user_pb2_grpc.py',
    'src/client.generated.d.ts',
    'gradle.lockfile',
    'packages.lock.json',
    'src/packages.équipe.lock.json',
    'a b.lock',
    '.terraform.lock.hcl',
    'go.work.sum',
  ])
    assert.equal(madeByTool(path), true, path);
  for (const path of ['package.json', 'src/file-lock.ts', 'bin/with-lock', 'src/user.gen.test.ts', 'src/lock.ts', 'src/block.rs', 'docs/generated.md', 'src/map.ts', 'src/snapshots.ts', 'Cargo.toml'])
    assert.equal(madeByTool(path), false, path);
});

test('up to twelve files are one list, over twelve they are by folder, and what a tool wrote is last', () => {
  const paths = (files, total) => byFolder(files.map((path) => file(path)), total).map(({ folder, made, files }) => [folder, made, files.map(({ path }) => path)]);
  const few = ['Cargo.lock', 'src/a.ts', 'src/theme/b.ts'];
  assert.deepEqual(paths(few, 3), [
    [undefined, false, ['src/a.ts', 'src/theme/b.ts']],
    [undefined, true, ['Cargo.lock']],
  ]);
  assert.deepEqual(paths(['src/a.ts'], 1), [[undefined, false, ['src/a.ts']]]);
  assert.deepEqual(paths(few, 12), paths(few, 3));
  assert.deepEqual(paths([...few, 'src/z.ts', 'README.md'], 13), [
    ['src', false, ['src/a.ts', 'src/z.ts']],
    ['src/theme', false, ['src/theme/b.ts']],
    ['', false, ['README.md']],
    ['', true, ['Cargo.lock']],
  ]);
});

test('the files unfolded are the first ones to read with something to show, then what was chosen', () => {
  const files = [image('logo.png'), file('a.ts'), file('b.ts'), file('c.ts'), file('yarn.lock')];
  const open = (first, chosen, read = []) =>
    [...unfolded(byFolder(files, files.length), first, ({ path }) => read.includes(path), chosen && new Map(chosen))].sort();
  assert.deepEqual(open(0), []);
  assert.deepEqual(open(1), ['a.ts']);
  assert.deepEqual(open(Infinity), ['a.ts', 'b.ts', 'c.ts']);
  assert.deepEqual(open(1, [['a.ts', false], ['c.ts', true]]), ['c.ts']);
  assert.deepEqual(open(Infinity, [['b.ts', false], ['logo.png', true]]), ['a.ts', 'c.ts', 'logo.png']);
  assert.deepEqual(open(1, undefined, ['a.ts']), ['b.ts'], 'the next one to read');
  assert.deepEqual(open(Infinity, undefined, ['a.ts', 'c.ts']), ['b.ts']);
  assert.deepEqual(open(0, [['a.ts', true]], ['a.ts']), ['a.ts'], 'one that was read opens again');
});

test('by folder, the first file to read is unfolded in its folder, and the others wait', () => {
  const files = ['Cargo.lock', 'src/a.ts', 'src/b.ts', 'docs/c.md'].map((path) => file(path));
  const open = (first, chosen, read = []) =>
    [...unfolded(byFolder(files, 13), first, ({ path }) => read.includes(path), chosen && new Map(chosen))];
  assert.deepEqual(open(0), []);
  assert.deepEqual(open(1), ['src/', 'src/a.ts']);
  assert.deepEqual(open(Infinity), ['src/', 'src/a.ts']);
  assert.deepEqual(open(1, undefined, ['src/a.ts', 'src/b.ts']), ['docs/', 'docs/c.md']);
  assert.deepEqual(open(1, [['src/', false]]), ['src/a.ts'], 'its folder folds over it');
});

test('the count says what is left to read, and what Fleet has not received', () => {
  const parts = (total, received, made, left) => filesSay({ total, received, made, left });
  const said = (...counts) => parts(...counts).join('');
  assert.equal(said(4, 4, 0, 4), '4 fichiers à lire');
  assert.equal(said(4, 4, 0, 3), '4 fichiers, 3 à lire');
  assert.equal(said(4, 4, 0, 0), '4 fichiers, tous lus');
  assert.equal(said(1, 1, 0, 1), '1 fichier à lire');
  assert.equal(said(1, 1, 0, 0), '1 fichier, lu');
  assert.equal(said(64, 64, 13, 51), '64 fichiers, dont 13 écrits par un outil, 51 à lire');
  assert.equal(said(5, 5, 1, 4), '5 fichiers, dont 1 écrit par un outil, 4 à lire');
  assert.equal(said(64, 64, 13, 0), '64 fichiers, tous lus sauf 13 écrits par un outil');
  assert.equal(said(2, 2, 2, 0), '2 fichiers, écrits par un outil');
  assert.equal(said(1, 1, 1, 0), '1 fichier, écrit par un outil');
  assert.equal(said(65, 20, 1, 18), '65 fichiers, 18 à lire sur les 20 premiers');
  assert.equal(said(65, 20, 1, 0), '65 fichiers, plus rien à lire sur les 20 premiers');
  assert.equal(said(65, 20, 0, 20), '65 fichiers, 20 à lire sur les 20 premiers');
  assert.equal(said(1217, 1217, 0, 1200), '1\u202f217 fichiers, 1\u202f200 à lire');
  assert.equal(said(2, 2, 1, 1), '2 fichiers, dont 1 écrit par un outil, 1 à lire');
  const left = (...counts) => parts(...counts)[1];
  assert.deepEqual([left(4, 4, 0, 4), left(4, 4, 0, 3), left(65, 20, 1, 18)], ['4 fichiers à lire', '3 à lire', '18 à lire'], 'what is left is a part of its own');
  assert.deepEqual([left(4, 4, 0, 0), left(65, 20, 1, 0), left(2, 2, 2, 0)], ['', '', '']);
});

test('the row of what a tool wrote is the one of no folder', () => {
  const tools = folderRow({ made: true });
  for (const folder of ['', '*', 'src']) assert.notEqual(folderRow({ folder, made: false }), tools, folder);
});

test('another version of a file is another one to read', () => {
  const pull = 'atelier/portail#241';
  const read = versionOf(file('a.ts'), pull, 'c1');
  assert.match(read, /^[0-9a-z]+$/);
  assert.equal(versionOf(file('a.ts'), pull, 'c2'), read, 'another commit left it alone');
  const others = [
    versionOf(file('a.ts', { patch: patch + '\n+' }), pull, 'c1'),
    versionOf(file('b.ts'), pull, 'c1'),
    versionOf(file('a.ts', { status: 'added' }), pull, 'c1'),
    versionOf(file('a.ts'), 'atelier/portail#240', 'c1'),
    versionOf(file('a.ts', { partial: true }), pull, 'c1'),
    versionOf(file('a.ts', { partial: true }), pull, 'c2'),
    versionOf(image('a.ts'), pull, 'c1'),
    versionOf(image('a.ts'), pull, 'c2'),
    versionOf(file('a.ts', { patch: '' }), pull, 'c1'),
    versionOf(file('a.ts', { patch: '' }), pull, 'c2'),
  ];
  assert.equal(new Set([read, ...others]).size, 9, 'past the cut nobody sees what another commit changed');
  // Two letters that make up for each other in a sum of 31.
  assert.notEqual(versionOf(file('a.ts', { patch: 'Aa' }), pull, 'c1'), versionOf(file('a.ts', { patch: 'BB' }), pull, 'c1'));
});

test('stripBidi removes all 12 bidi control marks while preserving real RTL text; showBidi makes them visible', () => {
  const marks = ['\u061C', '\u200E', '\u200F', '\u202A', '\u202B', '\u202C', '\u202D', '\u202E', '\u2066', '\u2067', '\u2068', '\u2069'];
  assert.equal(stripBidi(`a${marks.join('')}b`), 'ab');
  assert.equal(stripBidi('مرحبا بالعالم et שלום'), 'مرحبا بالعالم et שלום');
  assert.equal(showBidi('src/\u202Egpj.ts'), 'src/[U+202E]gpj.ts');
  assert.equal(showBidi('const s = "\u2066x\u2069";'), 'const s = "[U+2066]x[U+2069]";');
  assert.equal(showBidi('مرحبا بالعالم et שלום'), 'مرحبا بالعالم et שלום');
});
