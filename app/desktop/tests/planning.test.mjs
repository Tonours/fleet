import assert from 'node:assert/strict';
import { test } from 'node:test';
import { linearTicket } from '../src/planning.ts';

test('T23 · a Linear ticket follows the rule of the daemon', () => {
  const team = 'A'.repeat(32);
  for (const [text, expected] of [
    ['ENG-42', 'ENG-42'],
    ['eng-42', 'ENG-42'],
    ['Regarde ENG-42, puis ENG-43.', 'ENG-42'],
    ['Regarde (ENG-42).', 'ENG-42'],
    ['https://linear.app/demo/issue/eng-42/titre-du-ticket?x=1#y', 'ENG-42'],
    ['Voir https://linear.app/demo/issue/ENG-42.', 'ENG-42'],
    [team + '-' + '9'.repeat(13), team + '-' + '9'.repeat(13)],
    // Refused by the daemon.
    ['A-0', undefined],
    ['ENG-042', undefined],
    [team + 'A-1', undefined],
    ['ENG-' + '9'.repeat(14), undefined],
    ['1NG-42', undefined],
    ['https://linear.app/demo/project/ENG-42', undefined],
    ['https://linear.app//issue/ENG-42', undefined],
    ['https://linear.app/demo/issue/A-0', undefined],
    ['http://linear.app/demo/issue/ENG-42', undefined],
    ['https://linear.app.example/demo/issue/ENG-42', undefined],
    ['https://example.com/linear.app/demo/issue/ENG-42', undefined],
    ['https://user@linear.app/demo/issue/ENG-42', undefined],
    // A sentence is not searched for words that only look like an identifier.
    ['un fichier utf-8 reste un fichier', undefined],
    ['', undefined],
  ])
    assert.equal(linearTicket(text), expected, text);
});
