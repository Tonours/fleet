import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  assemble, inOpenFence, joinPastes, lineCount, normalizePaste, parsePastes, pastedLimit, pasteLabel, readAhead, shouldFold,
  splitAhead,
} from '../src/pasted.ts';
import { limited } from '../src/writing.ts';

test('folding triggers at 25 lines or 1,500 characters, and a final newline does not count as a line', () => {
  assert.equal(lineCount('ligne\n'.repeat(24)), 24);
  assert.equal(lineCount('ligne\n'.repeat(25)), 25);
  assert.equal(shouldFold('ligne\n'.repeat(23) + 'fin'), false);
  assert.equal(shouldFold('ligne\n'.repeat(24)), false, '24 lines plus trailing newline is still 24 lines');
  assert.equal(shouldFold('ligne\n'.repeat(24) + 'fin'), true);
  assert.equal(shouldFold('ligne\r\n'.repeat(24) + 'fin'), true);
  assert.equal(shouldFold('a'.repeat(1499)), false);
  assert.equal(shouldFold('a'.repeat(1500)), true);
  assert.equal(shouldFold('😀'.repeat(1499)), false, 'counts unicode characters, not UTF-16 code units');
  assert.equal(shouldFold('😀'.repeat(1500)), true);
  assert.equal(normalizePaste('a\r\nb\rc\n'), 'a\nb\nc\n');
});

test('paste labels report lines without counting a trailing newline, and characters for one line', () => {
  assert.equal(pasteLabel('a\n'.repeat(25)).replace(/\s/gu, ' '), '25 lignes');
  assert.equal(pasteLabel('a\n'.repeat(24) + 'b').replace(/\s/gu, ' '), '25 lignes');
  assert.equal(pasteLabel('a\n'.repeat(1200) + 'b').replace(/\s/gu, ' '), '1 201 lignes');
  assert.equal(pasteLabel('x'.repeat(1500)).replace(/\s/gu, ' '), '1 500 caractères');
});

test('inOpenFence detects open backtick and tilde fences while ignoring closed fences and inline triple backticks', () => {
  assert.equal(inOpenFence('```ts\n', 6), true);
  assert.equal(inOpenFence('~~~sh\necho hi\n', 14), true);
  assert.equal(inOpenFence('```ts\ncode\n```\n', 15), false);
  assert.equal(inOpenFence('````\n```\n', 9), true, '3 backticks do not close a 4-backtick fence');
  assert.equal(inOpenFence('```inline```\n', 13), false, 'backtick in info string is inline code, not a fence');
  assert.equal(inOpenFence('hello\nworld', 11), false);
  assert.equal(inOpenFence('```ts\ncode\n```', 14), false, 'backtick fence closed on the caret line');
  assert.equal(inOpenFence('~~~sh\nhi\n~~~  ', 14), false, 'tilde fence closed on the caret line with trailing spaces');
  assert.equal(inOpenFence('```ts\ncode\n``', 13), true, 'incomplete closing fence on the caret line stays open');
  assert.equal(inOpenFence('```ts\ncode\n```foo', 14), true, 'closing ticks followed by text on the same line do not close the fence');
});

test('assemble joins words then chips in paste order with blank lines, and no leading blank line when words are empty', () => {
  assert.equal(assemble('Bonjour', []), 'Bonjour');
  assert.equal(assemble('Avant', [{ id: '1', text: 'P1' }]), 'Avant\n\nP1');
  assert.equal(
    assemble('Avant', [
      { id: '1', text: 'P1' },
      { id: '2', text: 'P2' },
    ]),
    'Avant\n\nP1\n\nP2',
  );
  assert.equal(assemble('', [{ id: '1', text: 'SEUL' }]), 'SEUL');
  assert.equal(
    assemble('', [
      { id: '1', text: 'P1' },
      { id: '2', text: 'P2' },
    ]),
    'P1\n\nP2',
  );
});

test('joinPastes preserves words and chips in order', () => {
  assert.deepEqual(joinPastes('Un', [{ id: '1', text: 'P1' }], 'Deux', [{ id: '2', text: 'P2' }]), {
    words: 'Un\n\nDeux',
    pastes: [{ id: '1', text: 'P1' }, { id: '2', text: 'P2' }],
  });
  assert.deepEqual(joinPastes('', [{ id: '1', text: 'P1' }], 'Deux', []), {
    words: 'Deux',
    pastes: [{ id: '1', text: 'P1' }],
  });
});

test('pastedLimit keeps the full limit message, marks overflowing chips, and bounds field tinting', () => {
  const huge = 'x'.repeat(8300);
  const pastes = [{ id: 'p1', text: huge }];
  const words = 'Début';
  const full = limited(assemble(words, pastes), { bytes: 8192 });
  const mapped = pastedLimit(words, pastes, full, 8192);
  assert.equal(mapped.limit.says, full.says);
  assert.equal(mapped.limit.from, words.length, 'plain words fit; nothing in textarea is tinted');
  assert.equal(mapped.over.has('p1'), true);

  const longWords = 'a'.repeat(8200);
  const full2 = limited(assemble(longWords, [{ id: 'p2', text: 'y'.repeat(100) }]), { bytes: 8192 });
  const mapped2 = pastedLimit(longWords, [{ id: 'p2', text: 'y'.repeat(100) }], full2, 8192);
  assert.equal(mapped2.limit.from, 8192);
  assert.equal(mapped2.over.has('p2'), true);
});

test('parsePastes ignores legacy at offsets and malformed entries, and N4 keeps :next:draft strings only while rich drafts stay whole', () => {
  assert.deepEqual(parsePastes(null), []);
  assert.deepEqual(parsePastes('{bad'), []);
  assert.deepEqual(
    parsePastes(JSON.stringify([{ id: '1', text: 'ok', at: 42 }, { id: '2', text: 9 }, null])),
    [{ id: '1', text: 'ok' }],
  );
  assert.deepEqual(splitAhead('', []), { plain: null, rich: null });
  assert.deepEqual(splitAhead('Suite', []), { plain: 'Suite', rich: null });
  const rich = splitAhead('Suite', [{ id: '1', text: 'P1' }]);
  assert.equal(rich.plain, null, ':next:draft never holds an object');
  assert.deepEqual(rich.rich, { words: 'Suite', pastes: [{ id: '1', text: 'P1' }] });
  assert.deepEqual(readAhead('Suite', null), { words: 'Suite', pastes: [] });
  assert.deepEqual(readAhead(null, rich.rich), { words: 'Suite', pastes: [{ id: '1', text: 'P1' }] });
  assert.deepEqual(readAhead('Autre', rich.rich), { words: 'Suite\n\nAutre', pastes: [{ id: '1', text: 'P1' }] });
});
