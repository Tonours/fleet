import assert from 'node:assert/strict';
import { test } from 'node:test';
import { isLine } from '../src/correction.ts';
import { lineCount, lineless, patchLines, sizeOf } from '../src/pull.ts';

const sha = (ch, suffix = '') => (ch.repeat(40 - suffix.length) + suffix).slice(0, 40);

const bus = new EventTarget();
const priorWindow = Object.getOwnPropertyDescriptor(globalThis, 'window');
Object.defineProperty(globalThis, 'window', { configurable: true, value: bus });

/** Creates an isolated mock `localStorage` sharing the test `window` `storage` event bus. */
function withStorage(run) {
  const priorStorage = Object.getOwnPropertyDescriptor(globalThis, 'localStorage');
  const data = new Map();
  let failRead = false;
  let failWrite = false;
  const storage = {
    get length() {
      if (failRead) throw new Error('storage refused');
      return data.size;
    },
    getItem(key) {
      if (failRead) throw new Error('storage refused');
      return data.has(key) ? data.get(key) : null;
    },
    setItem(key, value) {
      if (failWrite) throw new Error('quota exceeded');
      data.set(key, String(value));
    },
    removeItem(key) {
      if (failWrite) throw new Error('quota exceeded');
      data.delete(key);
    },
    key(i) {
      return [...data.keys()][i] ?? null;
    },
  };
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: storage });
  const dispatchStorage = (key = 'fleet:read-heads') => {
    const event = new Event('storage');
    Object.defineProperty(event, 'key', { value: key });
    Object.defineProperty(event, 'storageArea', { value: storage });
    bus.dispatchEvent(event);
  };
  return Promise.resolve()
    .then(() =>
      run({
        data,
        storage,
        dispatchStorage,
        setFailRead: (v) => {
          failRead = v;
        },
        setFailWrite: (v) => {
          failWrite = v;
        },
      }),
    )
    .finally(() => {
      if (priorStorage) Object.defineProperty(globalThis, 'localStorage', priorStorage);
      else delete globalThis.localStorage;
    });
}
test.after(() => {
  if (priorWindow) Object.defineProperty(globalThis, 'window', priorWindow);
  else delete globalThis.window;
});

test('readHeads records valid 40-char hex SHAs, normalizes case, and rejects malformed inputs', async () => {
  await withStorage(async ({ data }) => {
    const { createReadHeadsStore, parseReadHeads } = await import('../src/readHeads.ts');
    const store = createReadHeadsStore('fleet:test-valid', 10);
    store.record('atelier/portail#42', 'A'.repeat(40));
    assert.equal(store.headOf('atelier/portail#42'), 'a'.repeat(40));
    store.record('atelier/portail#42', 'not-a-sha');
    store.record('atelier/portail#42', 'a'.repeat(39));
    store.record('atelier/portail#42', 'g'.repeat(40));
    store.record('', 'b'.repeat(40));
    assert.equal(store.headOf('atelier/portail#42'), 'a'.repeat(40));
    assert.equal(store.get().size, 1);

    assert.equal(parseReadHeads('{broken json').size, 0);
    assert.equal(parseReadHeads(JSON.stringify([['ok/repo#1', 'b'.repeat(40)], ['bad', 'short'], [123, 'c'.repeat(40)]])).size, 1);
    assert.ok(data.get('fleet:test-valid')?.includes('a'.repeat(40)));
  });
});

test('readHeads bounds entries by recency and refreshes touched pull requests', async () => {
  await withStorage(async () => {
    const { createReadHeadsStore, MAX_READ_HEADS } = await import('../src/readHeads.ts');
    assert.equal(MAX_READ_HEADS, 500);
    const store = createReadHeadsStore('fleet:test-bound', 3);
    store.record('o/r#1', sha('1'));
    store.record('o/r#2', sha('2'));
    store.record('o/r#3', sha('3'));
    store.record('o/r#1', sha('a'));
    store.record('o/r#4', sha('4'));
    assert.deepEqual([...store.get()], [
      ['o/r#3', sha('3')],
      ['o/r#1', sha('a')],
      ['o/r#4', sha('4')],
    ]);
    assert.equal(store.headOf('o/r#2'), undefined);
  });
});

test('readHeads keeps updates in memory when storage is refused and replays once writable', async () => {
  await withStorage(async ({ data, setFailRead, setFailWrite }) => {
    const { createReadHeadsStore } = await import('../src/readHeads.ts');
    const key = 'fleet:test-refused';
    const store = createReadHeadsStore(key, 3);
    store.record('o/r#1', sha('1'));
    assert.equal(store.refused(), false);

    setFailWrite(true);
    store.record('o/r#2', sha('2'));
    assert.equal(store.refused(), true);
    assert.equal(store.headOf('o/r#2'), sha('2'));
    assert.equal(data.get(key), JSON.stringify([['o/r#1', sha('1')]]));

    setFailRead(true);
    store.record('o/r#3', sha('3'));
    store.record('o/r#4', sha('4'));
    store.record('o/r#5', sha('5'));
    assert.equal(store.refused(), true);
    assert.equal(store.get().size, 3);
    assert.equal(store.headOf('o/r#5'), sha('5'));

    setFailRead(false);
    setFailWrite(false);
    store.record('o/r#6', sha('6'));
    assert.equal(store.refused(), false);
    assert.deepEqual([...store.get()], [
      ['o/r#4', sha('4')],
      ['o/r#5', sha('5')],
      ['o/r#6', sha('6')],
    ]);
    assert.equal(data.get(key), JSON.stringify([
      ['o/r#4', sha('4')],
      ['o/r#5', sha('5')],
      ['o/r#6', sha('6')],
    ]));
  });
});

test('two windows merge read heads without overwriting each other and sync on storage event', async () => {
  await withStorage(async ({ dispatchStorage }) => {
    const { createReadHeadsStore } = await import('../src/readHeads.ts');
    const key = 'fleet:test-two-windows';
    const winA = createReadHeadsStore(key, 10);
    const winB = createReadHeadsStore(key, 10);

    assert.equal(winA.headOf('o/r#1'), undefined);
    assert.equal(winB.headOf('o/r#1'), undefined);

    winA.record('o/r#1', sha('1'));
    winB.record('o/r#2', sha('2'));
    assert.equal(winB.headOf('o/r#1'), sha('1'));
    assert.equal(winB.headOf('o/r#2'), sha('2'));

    dispatchStorage(key);
    assert.equal(winA.headOf('o/r#1'), sha('1'));
    assert.equal(winA.headOf('o/r#2'), sha('2'));
  });
});

test('patchLines never invents line numbers for unnumbered hunks and disables line remarks on them', () => {
  const unnumbered = [
    '@@ export function rates() {',
    ' const day = today();',
    '-  return cache.get(day);',
    '+  return fresh(day);',
    '@@',
    '-old',
    '+new',
  ].join('\n');
  const lines = patchLines(unnumbered);
  assert.deepEqual(lines, [
    { text: 'export function rates() {' },
    { sign: ' ', text: 'const day = today();' },
    { sign: '-', text: '  return cache.get(day);' },
    { sign: '+', text: '  return fresh(day);' },
    { sign: '-', text: 'old' },
    { sign: '+', text: 'new' },
  ]);
  for (const line of lines) {
    assert.equal(isLine(line), false);
    assert.equal('same' in line, false);
  }
  assert.deepEqual(lineCount({ path: 'rates.ts', status: 'modified', partial: false, patch: unnumbered }), {
    added: 2,
    removed: 2,
  });

  const mixed = ['@@ unnumbered()', '+a', '@@ -20,1 +20,2 @@ numbered()', ' keep', '+added'].join('\n');
  const mixedLines = patchLines(mixed);
  assert.deepEqual(mixedLines, [
    { text: 'unnumbered()' },
    { sign: '+', text: 'a' },
    { was: 20, now: 20, sign: ' ', text: 'keep' },
    { now: 21, sign: '+', text: 'added' },
  ]);
  assert.equal(isLine(mixedLines[1]), false);
  assert.equal(isLine(mixedLines[3]), true);

  assert.deepEqual(patchLines('+headerless\n-old'), [
    { sign: '+', text: 'headerless' },
    { sign: '-', text: 'old' },
  ]);
});

test('absent files are recognized before image extension and keep sizeOf whole when non-partial', () => {
  const absentText = { path: 'src/old.ts', status: 'absent', partial: false, patch: null };
  const absentImage = { path: 'img/old.png', status: 'absent', partial: false, patch: null };
  const absentCut = { path: 'src/cut.ts', status: 'absent', partial: true, patch: null };
  const modified = { path: 'src/a.ts', status: 'modified', partial: false, patch: '@@ -1 +1,2 @@\n a\n+b' };
  assert.equal(lineless(absentText), 'absent');
  assert.equal(lineless(absentImage), 'absent');
  assert.deepEqual(sizeOf([modified, absentText, absentImage]), { added: 1, removed: 0, whole: true });
  assert.deepEqual(sizeOf([modified, absentCut]), { added: 1, removed: 0, whole: false });
});
