import assert from 'node:assert/strict';
import { test } from 'node:test';
import { sourceFreshness } from '../src/board.ts';
import { fresh, told } from '../src/inHand.ts';
import {
  assess,
  followedReviews,
  grouped,
  intervention,
  reviewFailure,
  reviewGaps,
  reviewPartial,
  reviewRequestLimit,
  reviewRequestsCapped,
  unavailable,
  unknownOrder,
} from '../src/reviewState.ts';
import { dayOf, titleOf, worksIn } from '../src/works.ts';

function boardOf(overrides = {}) {
  return {
    at: '2026-12-12T09:12:00Z',
    sources: [{ name: 'GitHub', readAt: '2026-12-12T09:10:00Z', stale: false }],
    needsYou: {
      questions: { items: [], more: 0 },
      blocked: { items: [], more: 0 },
      trust: { items: [], more: 0 },
      unknown: { items: [], more: 0 },
      proposals: { items: [], more: 0 },
      effects: { items: [], more: 0 },
    },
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
  assert.ok(!day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#19'));
  assert.ok(!day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#21'));
  assert.ok(!day.waits.some((w) => w.key === 'pull:reviews:atelier/portail#20'));

  const requestedAlert = boardOf({
    ...board,
    prs: {
      ...board.prs,
      requests: [
        { repo: 'atelier/docs', number: 42, title: 'Corriger les exemples', author: 'Camille' },
        { repo: 'atelier/portail', number: 19, title: 'PR demandée en échec', author: 'Nora' },
      ],
    },
  });
  const dayWithAlert = dayOf({ board: requestedAlert, agents: [], waits: [], orders: [] });
  assert.ok(dayWithAlert.waits.some((w) => w.key === 'pull:reviews:atelier/portail#19' && w.mark === 'destructive'));
});

test('M1 + L2 · 50-request cap and partial observations mark reviewPartial, titleOf and freshness', () => {
  const requests = Array.from({ length: reviewRequestLimit }, (_, i) => ({
    repo: 'atelier/docs',
    number: i + 1,
    title: `Demande ${i + 1}`,
    author: 'Camille',
  }));
  const capped = boardOf({ prs: { total: 0, read: 0, readAt: '2026-12-12T09:10:00Z', groups: [], requests } });
  assert.equal(reviewRequestsCapped(capped), true);
  assert.equal(reviewPartial(capped), true);
  assert.deepEqual(reviewGaps(capped.desktop, false, true), ['Liste limitée aux 50 plus anciennes']);
  const freshness = sourceFreshness(capped, { now: Date.parse('2026-12-12T09:12:00Z'), reading: false, error: null });
  assert.ok(freshness.partialReasons.some((line) => line.includes('50 plus anciennes')));

  const day = dayOf({ board: capped, agents: [], waits: [], orders: [] });
  assert.match(titleOf(day, true, true), /^Au moins /);
  assert.match(titleOf({ waits: day.waits.slice(0, 1), outage: null }, true, true), /^Au moins un travail t’attend$/);

  const watchPartial = boardOf({ desktop: { ...boardOf().desktop, watchMore: 2 } });
  assert.equal(reviewPartial(watchPartial), true);
});

test('M6 + L1 · review alerts surface on held and own PR rows without double counting', () => {
  const board = boardOf({
    prs: {
      total: 1,
      read: 1,
      readAt: '2026-12-12T09:10:00Z',
      groups: [
        {
          key: 'merge',
          label: 'À fusionner',
          items: [
            {
              repo: 'atelier/portail',
              number: 55,
              title: 'Ma PR prête',
              fact: 'Prête à fusionner',
              forYou: true,
              mine: true,
            },
          ],
        },
      ],
      requests: [],
    },
    desktop: {
      ...boardOf().desktop,
      watch: [
        { repo: 'atelier/portail', number: 55, sha: 'aaaa1111', seenSha: 'aaaa1111', seenAt: '2026-12-12T09:00:00Z', state: 'failed' },
        { repo: 'atelier/docs', number: 77, sha: 'bbbb2222', seenSha: 'bbbb2222', seenAt: '2026-12-12T09:00:00Z', state: 'failed' },
      ],
      missions: [
        {
          id: 'm-1',
          name: 'Mission',
          project: 'docs',
          state: 'running',
          decisions: [],
          members: [
            {
              id: 't-77',
              slug: 'agent-77',
              project: 'docs',
              state: 'working',
              stage: 'progress',
              fact: 'Working',
              note: null,
              generation: 'g-77',
              session: 's-77',
              wake: null,
              activity: null,
              pr: { repo: 'atelier/docs', number: 77, state: 'OPEN', url: 'https://github.com/atelier/docs/pull/77' },
              pane: { agent: null, harness: 'Codex', state: 'working' },
            },
          ],
        },
      ],
    },
  });
  const agents = [
    {
      key: 't-77',
      project: 'docs',
      pull: { repo: 'atelier/docs', number: 77 },
      thread: { member: 't-77' },
      exactRef: { target: 'local', connection: 'c1', epoch: 'demo', mission: 'm-1', member: 't-77' },
    },
  ];
  const day = dayOf({ board, agents, waits: [], orders: [] });
  const own = day.waits.find((w) => w.pr === 'personal:atelier/portail#55');
  assert.ok(own);
  assert.match(own.says, /Échec de la relecture/);

  const held = [...day.waits, ...day.going].filter((w) => w.pr === 'personal:atelier/docs#77');
  assert.equal(held.length, 1);
  assert.match(held[0].says, /Échec de la relecture/);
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
  const row = { ...worksIn(dayOf({ board: boardOf({ prs: { total: 0, read: 0, groups: [], requests: [{ repo: 'atelier/docs', number: 20, title: 'Autre titre', author: 'Nora' }] } }), agents: [], waits: [], orders: [] }))[0], at: 3 };
  assert.equal(row.pr, 'personal:atelier/docs#20');
  assert.equal(fresh(tabs, [row], false)[0].name, 'Autre titre');
  const [updated] = fresh(tabs, [...worksIn(day), { ...row, name: 'atelier/docs#20' }], false);
  assert.deepEqual([updated.name, updated.at], ['Traduire le menu', 3]);
});

test('a review without a conclusion is followed still, and never said done', () => {
  const run = { id: 'r1', repo: 'atelier/docs', number: 20, head: 'a'.repeat(40), at: '2026-12-12T09:05:00Z', state: 'done', approved: false, posted: true, delivery: 'done', verifying: false, attempts: null, note: null };
  const followed = (verdict) =>
    followedReviews(boardOf({ desktop: { ...boardOf().desktop, history: { epoch: 'demo', total: 1, next: null, items: [{ ...run, verdict }] } } })).get('personal:atelier/docs#20');
  assert.equal(followed('inconclusive'), false);
  assert.equal(followed('commented'), true);
});

test('N3 · failed automatic review on a waiting-for-others own PR promotes it once to waits and never leaves Rien ne t’attend', () => {
  const board = boardOf({
    prs: {
      total: 14,
      read: 14,
      requests: [],
      groups: [
        {
          key: 'waiting',
          items: Array.from({ length: 14 }, (_, i) => ({
            repo: 'atelier/web',
            number: 50 + i,
            title: `Attend ${i}`,
            fact: 'Awaiting review',
            forYou: false,
          })),
        },
      ],
    },
    desktop: {
      ...boardOf().desktop,
      watch: [
        {
          repo: 'atelier/web',
          number: 63,
          sha: 'c'.repeat(40),
          seenSha: 'c'.repeat(40),
          seenAt: '2026-12-12T09:05:00Z',
          updatedAt: '2026-12-12T09:05:00Z',
          state: 'failed',
        },
      ],
    },
  });
  const day = dayOf({ board, agents: [], waits: [], orders: [] });
  assert.equal(day.waits.length, 1);
  assert.equal(day.waits[0].pr, 'personal:atelier/web#63');
  assert.match(day.waits[0].says, /Échec de la relecture/);
  assert.equal(day.going.some((w) => w.pr === 'personal:atelier/web#63'), false);
  assert.notEqual(titleOf(day, true), 'Rien ne t’attend');
  assert.equal(titleOf(day, true), 'Un travail t’attend');
});

test('M5 · unsent corrections preserve a review failure alert on the same PR row', () => {
  const board = boardOf({
    prs: {
      total: 1,
      read: 1,
      requests: [],
      groups: [
        {
          key: 'feedback',
          items: [{ repo: 'atelier/web', number: 5, title: 'Mienne', fact: 'Changes requested', forYou: true }],
        },
      ],
    },
    desktop: {
      ...boardOf().desktop,
      watch: [
        {
          repo: 'atelier/web',
          number: 5,
          sha: 'x',
          seenSha: 'x',
          seenAt: '2026-12-12T09:00:00Z',
          state: 'failed',
        },
      ],
    },
  });
  const day = dayOf({ corrections: new Map([['personal:atelier/web#5', 2]]), board, agents: [], waits: [], orders: [] });
  assert.equal(day.waits.length, 1);
  assert.match(day.waits[0].says, /2 corrections non envoyées/);
  assert.match(day.waits[0].says, /Échec de la relecture/);
});
