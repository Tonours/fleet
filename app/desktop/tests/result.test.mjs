import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  handed,
  isPoint,
  leftToSend,
  letterBack,
  nextNumber,
  placed,
  pointLabel,
  readCorrections,
  told,
  unsentOf,
  withdrawn,
  written,
} from '../src/correction.ts';
import { changedBand, clampShare, livePictureFor, pointMoved, reanchorPoint, selectProofs, widthOf } from '../src/result.ts';

const headA = '1'.repeat(40);
const headB = '2'.repeat(40);

/** Creates an RGBA raster filled with one colour and optional horizontal bands painted in another. */
function raster(width, height, fill = [245, 245, 246, 255], bands = []) {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < data.length; i += 4) {
    data[i] = fill[0];
    data[i + 1] = fill[1];
    data[i + 2] = fill[2];
    data[i + 3] = fill[3];
  }
  for (const { from, to, color } of bands) {
    for (let y = from; y < to; y++) {
      for (let x = 0; x < width; x++) {
        const offset = (y * width + x) * 4;
        data[offset] = color[0];
        data[offset + 1] = color[1];
        data[offset + 2] = color[2];
        data[offset + 3] = color[3];
      }
    }
  }
  return { width, height, data };
}

test('changedBand frames the vertical band that changed with padding, and returns null otherwise', () => {
  const before = raster(400, 400);
  const after = raster(400, 400, [245, 245, 246, 255], [{ from: 100, to: 140, color: [24, 24, 27, 255] }]);
  const band = changedBand(before, after);
  assert.ok(band);
  // Pad is max(24, round(400 * 0.04)) = 24 px: [76, 164] of 400.
  assert.equal(band.top, 76 / 400);
  assert.equal(band.bottom, 164 / 400);
  assert.equal(band.height, (164 - 76) / 400);

  // Identical images need no framing.
  assert.equal(changedBand(before, before), null);
  // Different dimensions cannot be compared pixel by pixel.
  assert.equal(changedBand(before, raster(300, 400)), null);
  // Images that are already short stay whole.
  assert.equal(changedBand(raster(400, 120), raster(400, 120, [245, 245, 246, 255], [{ from: 20, to: 40, color: [0, 0, 0, 255] }])), null);
  // A change spanning most of the page stays whole (>= 80%).
  const wideChange = raster(400, 400, [245, 245, 246, 255], [{ from: 20, to: 380, color: [0, 0, 0, 255] }]);
  assert.equal(changedBand(before, wideChange), null);
});

test('widthOf gives clear names priority over pixel width and affirms nothing when unsure', () => {
  const ui = (scenario, title) => ({ check: { scenario, title, kind: 'ui', result: 'passed', steps: '' } });
  // Clear phone name wins over 2x (780x1688) and 3x (1170x2532) pixel widths.
  assert.equal(widthOf(ui('search-phone', 'Filtres sur téléphone'), { width: 780, height: 1688 }), 'phone');
  assert.equal(widthOf(ui('search-phone', 'Filtres sur téléphone'), { width: 1170, height: 2532 }), 'phone');
  assert.equal(widthOf(ui('mobile', 'Navigation sur mobile'), { width: 1170, height: 2532 }), 'phone');
  assert.equal(widthOf(ui('search-desk', 'Vue ordinateur'), { width: 480, height: 800 }), 'desk');

  // Neutral names: 1x phone (<= 500), landscape desktop (>= 768), and tall desktop (1440x2600).
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 960, height: 540 }), 'desk');
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 1440, height: 2600 }), 'desk');
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 390, height: 844 }), 'phone');
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 420, height: 300 }), 'phone');

  // Ambiguous or retina-portrait neutral names affirm nothing.
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 780, height: 1688 }), undefined);
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 1170, height: 2532 }), undefined);
  assert.equal(widthOf(ui('search', 'Filtres'), { width: 600, height: 800 }), undefined);
  assert.equal(widthOf(ui('search', 'Filtres de recherche')), undefined);
});

test('selectProofs exposes every UI capture with images as a slot and labels ambiguous or duplicate widths by name', () => {
  const img = [{ digest: 'a'.repeat(64), bytes: 100 }, { digest: 'b'.repeat(64), bytes: 100 }];
  const current = [
    { id: 1, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'desk', title: 'Recherche', kind: 'ui', result: 'passed', steps: '' } },
    { id: 2, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'phone', title: 'Recherche téléphone', kind: 'ui', result: 'passed', steps: '' } },
    { id: 3, head: headA, role: 'implementation', at: '2026-12-31T10:00:00Z', check: { scenario: 'api', title: 'API', kind: 'api', result: 'passed', steps: '' } },
  ];
  const sizes = new Map([[1, { width: 960, height: 540 }], [2, { width: 390, height: 844 }]]);
  const picked = selectProofs(current, sizes);
  assert.deepEqual(picked.slots.map((s) => [s.proof.id, s.width, s.label]), [
    [1, 'desk', 'Ordinateur'],
    [2, 'phone', 'Téléphone'],
  ]);
  assert.deepEqual(picked.others.map((p) => p.id), [3]);

  // Neutral-named capture beside a desktop one stays reachable with its own name instead of hiding in plain.
  const neutralAndDesk = selectProofs([
    { id: 6, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'filters-390', title: 'Filtres à 390 px', kind: 'ui', result: 'passed', steps: '' } },
    { id: 5, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'filters-desk', title: 'Filtres sur ordinateur', kind: 'ui', result: 'passed', steps: '' } },
  ]);
  assert.deepEqual(neutralAndDesk.slots.map((s) => [s.proof.id, s.width, s.label]), [
    [6, undefined, 'Filtres à 390 px'],
    [5, 'desk', 'Ordinateur'],
  ]);
  assert.deepEqual(neutralAndDesk.others, []);

  // Two neutral captures get their own names.
  const twoNeutral = selectProofs([
    { id: 7, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'a', title: 'Filtres, 1440 px', kind: 'ui', result: 'passed', steps: '' } },
    { id: 8, head: headA, role: 'verification', at: '2026-12-31T10:00:00Z', images: img, check: { scenario: 'b', title: 'Filtres, 390 px', kind: 'ui', result: 'passed', steps: '' } },
  ]);
  assert.deepEqual(twoNeutral.slots.map((s) => [s.proof.id, s.width, s.label]), [
    [7, undefined, 'Filtres, 1440 px'],
    [8, undefined, 'Filtres, 390 px'],
  ]);
});

test('clampShare keeps coordinates in [0, 1] and finite', () => {
  assert.equal(clampShare(-0.5), 0);
  assert.equal(clampShare(1.4), 1);
  assert.equal(clampShare(Number.NaN), 0);
  assert.equal(clampShare(0.33336), 0.3334);
});

test('point corrections share numbering, persistence, message format, and undo with line corrections', () => {
  const point1 = {
    id: 'p1',
    n: 1,
    head: headA,
    point: { width: 'desk', scenario: 'search', title: 'Filtres', at: [0.25, 0.4], digest: 'd1' },
  };
  const line2 = {
    id: 'l2',
    n: 2,
    head: headA,
    file: 'src/search.ts',
    line: { now: 11, sign: '+', text: 'const filters = [];' },
    near: [null, null],
  };
  assert.equal(isPoint(point1), true);
  assert.equal(isPoint(line2), false);
  assert.equal(pointLabel(point1.point), 'image ordinateur, Filtres (25 %, 40 %)');
  assert.equal(pointLabel({ scenario: 'view', title: 'Vue', at: [0.5, 0.5] }), 'image, Vue (50 %, 50 %)');
  assert.equal(nextNumber([point1], headA), 2);
  assert.equal(nextNumber([point1, line2], headA), 3);

  let state = written({ items: [], words: {} }, point1, '« Toutes », pas « Tous ».');
  state = written(state, line2, 'Remets la page à 1.');
  assert.equal(leftToSend(state), 2);
  assert.equal(placed(state.items, []).size, 0);

  // Round-trip persistence keeps valid point corrections and rejects invalid coordinates.
  const restored = readCorrections(JSON.stringify(state));
  assert.deepEqual(restored, state);
  const invalidCoord = readCorrections(
    JSON.stringify({
      items: [{ ...point1, point: { ...point1.point, at: [1.5, 0.2] } }],
      words: { p1: 'Non.' },
    }),
  );
  assert.deepEqual(invalidCoord, { items: [], words: {} });

  // Both leave together in one message in number order.
  const body = told(state.items, state.words, 253, headA);
  assert.equal(
    body,
    [
      'Corrections sur la PR 253, au commit 1111111 :',
      '1. image ordinateur, Filtres (25 %, 40 %)\n   « Toutes », pas « Tous ».',
      '2. src/search.ts:11 `const filters = [];`\n   Remets la page à 1.',
    ].join('\n\n'),
  );
  const back = letterBack(state, { own: 'Merci.', proposals: [] }, 253, headA);
  assert.ok(back);
  assert.deepEqual(back.ids, ['p1', 'l2']);
  assert.equal(back.body, body + '\n\nMerci.');

  // Withdrawal and restoration keep the point and its number.
  const afterWithdraw = withdrawn(state, 'p1');
  assert.deepEqual(unsentOf(afterWithdraw).map((i) => i.id), ['l2']);
  const undone = written(afterWithdraw, point1, '« Toutes », pas « Tous ».');
  assert.deepEqual(undone.items.map((i) => [i.id, i.n]), [['p1', 1], ['l2', 2]]);

  // Handed records the commit it was sent on.
  const sent = handed({ ...state, leaving: { operation: 'op1', to: 'claude', ids: ['p1', 'l2'], told: body, head: headA } });
  assert.deepEqual(sent.items.map((i) => i.sent), [headA, headA]);
});

test('pointMoved compares commit, scenario, title, width, and digest, and flags absent live pictures', () => {
  const one = {
    id: 'p1',
    n: 1,
    head: headA,
    point: { width: 'phone', scenario: 'search-phone', title: 'Filtres', at: [0.5, 0.5], digest: 'aaa' },
  };
  const same = { head: headA, scenario: 'search-phone', title: 'Filtres', width: 'phone', digest: 'aaa' };
  assert.equal(pointMoved(one, headA, same), false);
  assert.equal(pointMoved(one, headB, same), true);
  assert.equal(pointMoved(one, headA, { ...same, head: headB }), true);
  assert.equal(pointMoved(one, headA, { ...same, scenario: 'other-phone' }), true);
  assert.equal(pointMoved(one, headA, { ...same, title: 'Autre titre' }), true);
  assert.equal(pointMoved(one, headA, { ...same, width: 'desk' }), true);
  assert.equal(pointMoved(one, headA, { ...same, digest: 'bbb' }), true);
  assert.equal(pointMoved(one, headA, { ...same, width: undefined }), false, 'not decoded yet');
  assert.equal(pointMoved(one, headA, null), true);
  assert.equal(pointMoved(one, headA, undefined), false);

  // livePictureFor checks head match and scenario match.
  assert.equal(livePictureFor(one, headA, { head: headA, items: [same] }), same);
  assert.equal(livePictureFor(one, headA, { head: headA, items: [{ ...same, scenario: 'other' }] }), null);
  assert.equal(livePictureFor(one, headA, { head: headB, items: [same] }), undefined);

  // reanchorPoint replaces head, scenario, title, width, and digest atomically, and refuses leaving or sent points.
  const baseState = { items: [one], words: { p1: 'Fix' } };
  const target = { head: headB, scenario: 'new-scen', title: 'Nouveau titre', width: 'desk', digest: 'bbb' };
  const movedState = reanchorPoint(baseState, 'p1', target);
  assert.deepEqual(movedState.items[0], {
    id: 'p1',
    n: 1,
    head: headB,
    point: { at: [0.5, 0.5], scenario: 'new-scen', title: 'Nouveau titre', width: 'desk', digest: 'bbb' },
  });
  const leavingState = {
    ...baseState,
    leaving: { operation: 'op1', to: 'claude', ids: ['p1'], told: '...', head: headA },
  };
  assert.equal(reanchorPoint(leavingState, 'p1', target), leavingState);
  const sentState = { items: [{ ...one, sent: headA }], words: { p1: 'Fix' } };
  assert.equal(reanchorPoint(sentState, 'p1', target), sentState);
});
