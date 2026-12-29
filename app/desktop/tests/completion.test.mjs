import assert from 'node:assert/strict';
import test from 'node:test';
import { called, completed, naming, offered } from '../src/completion.ts';

test('a name is written after a slash that starts a word, up to the caret', () => {
  const at = (text) => naming(text.replace('|', ''), text.indexOf('|'));
  assert.deepEqual(at('/|'), { from: 0, query: '' });
  assert.deepEqual(at('lance /Plan|'), { from: 6, query: 'plan' });
  assert.deepEqual(at('ligne\n/pr| sur #12'), { from: 6, query: 'pr' });
  for (const text of ['|/pr', 'src/pr|', '/Users/pr|', 'et/ou|', '/p|r', '/pr |', 'https://x|'])
    assert.equal(at(text), undefined, text);
});

test('the names that start with what is written come first', () => {
  const names = ['adversary', 'pr-council-review', 'review', 'preview', 'plan'].map((name) => ({ name, says: '' }));
  assert.deepEqual(offered(names, 'review').map(({ name }) => name), ['review', 'pr-council-review', 'preview']);
  assert.equal(offered(names, '').length, 5);
  assert.deepEqual(offered(names, 'zzz'), []);
});

test('a skill is written as its harness is asked for it, with one space after it', () => {
  assert.deepEqual(['claude', 'codex', 'pi', undefined].map((kind) => called(kind, 'pr')), ['/pr', '$pr', '/skill:pr', '/pr']);
  assert.deepEqual(completed('lance /p', 6, 8, '/pr'), { text: 'lance /pr ', caret: 10 });
  assert.deepEqual(completed('/p sur #12', 0, 2, '/pr'), { text: '/pr sur #12', caret: 4 });
});
