import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fresh, told } from '../src/inHand.ts';
import {
  assess,
  followedReviews,
  grouped,
  intervention,
  reviewFailure,
  reviewGaps,
  reviewPartial,
  unavailable,
  unknownOrder,
} from '../src/reviewState.ts';
import { dayOf } from '../src/works.ts';

function boardOf(overrides = {}) {
  return {
    at: '2026-12-12T09:12:00Z',
    sources: [{ name: 'GitHub', readAt: '2026-12-12T09:10:00Z', stale: false }],
    needsYou: { questions: { items: [], more: 0 }, blocked: { items: [], more: 0 }, trust: { items: [], more: 0 }, unknown: { items: [], more: 0 } },
    threads: { items: [], more: 0 },
    prs: { total: 0, read: 0, readAt: '2026-12-12T09:10:00Z', groups: [], requests: [] },
    desktop: {
      version: 1,
      chiefActions: false,
      feed: { version: 1, cursor: { epoch: 'demo', seq: 0, witness: null }, reset: false, truncated: false, older: false, newer: false, first: null, last: null, events: [], links: {} },
      history: { epoch: 'demo', total: 0, items: [], next: null },
      missions: [],
      agents: [],
      watch: [],
      watchError: false,
      watchMore: 0,
      requestsMore: 0,
      moreLive: 0,
      moreWork: 0,
      dialogue: true,
      decisions: true,
      proofs: false,
      reviewRequest: false,
      orders: false,
      lines: false,
      personalDetail: true,
      agentSend: false,
    },
    ...overrides,
  };
}

test('grouped and assess surface alerts, unknown revision order, and followed reviews', () => {
  const board = boardOf({
    prs: {
      total: 0,
      read: 0,
      readAt: '2026-12-12T09:10:00Z',
      groups: [],
      requests: [{ repo: 'atelier/docs', number: 42, title: 'Corriger les exemples', author: 'Camille' }],
    },
    desktop: {
      ...boardOf().desktop,
      watch: [
        { repo: 'atelier/portail', number: 19, sha: 'aaaa1111', seenSha: 'bbbb2222', seenAt: '2026-12-12T09:00:00Z', state: 'failed' },
        { repo: 'atelier/portail', number: 20, sha: 'cccc3333', seenSha: 'cccc3333', seenAt: '2026-12-12T09:00:00Z', state: 'done' },
      ],
      history: {
        epoch: 'demo',
        total: 1,
        next: null,
        items: [
          {
            id: 'run-1',
            repo: 'atelier/portail',
            number: 21,
            head: 'dddd4444',
            at: '2026-12-12T09:05:00Z',
            state: 'done',
            verdict: 'clean',
            approved: false,
            posted: true,
            delivery: 'unavailable',
            verifying: false,
            attempts: null,
            note: null,
          },
        ],
      },
    },
  });

  const assessed = grouped(board).map(assess);
  const failed = assessed.find((a) => a.group.number === 19);
  assert.ok(failed);
  assert.deepEqual(failed.causes, [reviewFailure, unknownOrder]);
  assert.match(intervention(failed.causes), /échec/i);
  assert.match(intervention(failed.causes), /Confirmer la révision/);

  const quiet = assessed.find((a) => a.group.number === 20);
  assert.ok(quiet);
  assert.deepEqual(quiet.causes, []);
  assert.equal(quiet.done, true);

  const slack = assessed.find((a) => a.group.number === 21);
  assert.ok(slack);
  assert.deepEqual(slack.causes, [unavailable]);

  const followed = followedReviews(board);
  assert.equal(followed.get('personal:atelier/portail#19'), false);
  assert.equal(followed.get('personal:atelier/portail#20'), true);
  assert.equal(followed.get('personal:atelier/portail#21'), false);

  const day = dayOf({ board, agents: [], waits: [], orders: [] });
  assert.ok(day.waits.some((w) => w.key === 'pull:reviews:atelier/docs#42' && w.gesture === 'read'));
  assert.ok(day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#19' && w.gesture === 'read' && w.mark === 'destructive'));
  assert.ok(day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#21' && w.gesture === 'read' && w.mark === 'warning'));
  assert.ok(!day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#20'));
});

test('reviewPartial and told never report a review as lost when requestsMore > 0', () => {
  const full = boardOf();
  assert.equal(reviewPartial(full), false);
  assert.deepEqual(reviewGaps(full.desktop, false), []);

  const partial = boardOf({ desktop: { ...full.desktop, requestsMore: 12 } });
  assert.equal(reviewPartial(partial), true);
  assert.deepEqual(reviewGaps(partial.desktop, false), ['12 demandes hors du tableau de bord']);

  const day = dayOf({ board: partial, agents: [], waits: [], orders: [] });
  const tab = {
    id: 'pr:personal:atelier/docs#99',
    pr: 'personal:atelier/docs#99',
    name: 'PR hors extrait',
    page: { to: 'pull', space: 'reviews' },
  };
  const state = told(tab, day, { requestsPartial: true });
  assert.notEqual(state.word, 'Introuvable');
  assert.equal(state.word, 'Liste partielle');
  assert.match(state.says, /partielle/);

  const remembered = new Map([[tab.id, 'À relire']]);
  assert.equal(told(tab, day, { requestsPartial: true, remembered }).word, 'À relire');
  assert.equal(told(tab, day, { requestsPartial: false }).word, 'Introuvable');
});

test('fresh keeps the remembered title of a review tab when only a fallback PR id remains', () => {
  const board = boardOf({
    desktop: {
      ...boardOf().desktop,
      history: {
        epoch: 'demo',
        total: 1,
        next: null,
        items: [
          {
            id: 'r20',
            repo: 'atelier/docs',
            number: 20,
            head: 'aaaa1111',
            at: '2026-12-12T09:05:00Z',
            state: 'failed',
            verdict: 'failed',
            approved: false,
            posted: false,
            delivery: 'done',
            verifying: false,
            attempts: null,
            note: null,
          },
        ],
      },
    },
  });
  const day = dayOf({ board, agents: [], waits: [], orders: [] });
  const tabs = [{ id: 'pr:personal:atelier/docs#20', pr: 'personal:atelier/docs#20', name: 'Traduire le menu', page: { to: 'pull', space: 'reviews' } }];
  const updated = fresh(tabs, day.waits, false);
  assert.equal(updated[0].name, 'Traduire le menu');
});
