import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  ADDED_SCENES,
  DAY_SCENES,
  MANIFESTS,
  RETIRED_SCENES,
  SIZES,
  THEMES,
  WORKS_SCENES,
  detectManifest,
  expectedManifestScenes,
  planComparison,
  sceneRole,
} from './manifests.mjs';
import { comparisonExitCode, evaluateComparison, pixels, requireMatch, requirePresent } from './pixels.mjs';

const image = { width: 2, height: 1, data: Uint8ClampedArray.of(0, 0, 0, 255, 255, 255, 255, 255) };

function zeroCounts(scenes) {
  return Object.fromEntries([...scenes].map((key) => [key, 0]));
}

test('identical images pass and a missing scene fails', () => {
  const { count, diff } = pixels(image, structuredClone(image));
  assert.equal(count, 0);
  assert.ok(diff.every((v) => v === 0));
  requireMatch(['1280-light-personal'], { '1280-light-personal': count });
  requirePresent(['1280-light-personal'], { '1280-light-personal': count });
  assert.throws(
    () => requireMatch(['1280-light-personal', '1280-light-reviews'], { '1280-light-personal': count }),
    /1280-light-reviews/,
  );
  assert.throws(
    () => requirePresent(['1280-light-personal', '1280-light-reviews'], { '1280-light-personal': count }),
    /1280-light-reviews/,
  );
  assert.throws(() => requirePresent(['a'], { a: -1 }), /a/);
  assert.throws(() => requirePresent(['a'], { a: Number.NaN }), /a/);
});

test('one level on any single channel fails the gate and unequal sizes throw', () => {
  for (const offset of [4, 5, 6, 7]) {
    const mutated = structuredClone(image);
    mutated.data[offset]--;
    const { count, diff } = pixels(image, mutated);
    assert.equal(count, 1, 'channel offset ' + offset);
    assert.equal(diff[3], 0);
    assert.equal(diff[7], 255);
    assert.throws(() => requireMatch(['1280-light-chief'], { '1280-light-chief': count }), /1280-light-chief/);
  }
  const multiChannel = structuredClone(image);
  multiChannel.data[4]--;
  multiChannel.data[6]--;
  assert.equal(pixels(image, multiChannel).count, 1);
  assert.throws(() => pixels(image, { ...multiChannel, width: 1, height: 2 }), /Different image sizes/);
  assert.throws(() => pixels(image, { ...multiChannel, width: 3, height: 1 }), /Different image sizes/);
  assert.throws(
    () => pixels(image, { width: 2, height: 1, data: new Uint8ClampedArray(4) }),
    /Invalid image buffer length/,
  );
});

test('manifests use stable roles, detect exact navigation layouts and reject unknown ones', () => {
  assert.equal(detectManifest(['Fil', 'Avec Fleet', 'Flotte', 'Mes PR', 'Reviews']), MANIFESTS['five-space']);
  assert.equal(detectManifest(['Fleet', 'Mes PR', 'Reviews']), MANIFESTS['three-space']);
  assert.equal(detectManifest(['Aujourd’hui', 'Fleet', 'Mes PR', 'Reviews']), MANIFESTS['four-space']);
  assert.equal(detectManifest(['Aujourd’hui', 'Fleet', 'Mes PR', 'Reviews'], 'Travaux ouverts'), MANIFESTS['in-hand']);
  assert.equal(detectManifest(['Aujourd’hui', 'Mes PR', 'Reviews'], 'Travaux ouverts'), MANIFESTS['chief-beside']);
  assert.equal(detectManifest(['Aujourd’hui', 'Usine', 'Mes PR', 'Reviews'], 'Travaux ouverts'), MANIFESTS['chief-beside-factory']);
  assert.equal(detectManifest(['Aujourd’hui', 'Reviews'], 'Travaux ouverts'), MANIFESTS['no-personal']);
  assert.equal(detectManifest(['Aujourd’hui', 'Usine', 'Reviews'], 'Travaux ouverts'), MANIFESTS['no-personal-factory']);
  assert.equal(detectManifest(['Aujourd’hui'], 'Travaux ouverts'), MANIFESTS['day-pulls']);
  assert.equal(detectManifest(['Aujourd’hui', 'Usine'], 'Travaux ouverts'), MANIFESTS['day-pulls-factory']);
  assert.throws(() => detectManifest(['Aujourd’hui', 'Fleet', 'Mes PR'], 'Travaux ouverts'), /Unknown desktop navigation layout/);
  assert.throws(() => detectManifest([]), /Empty navigation/);
  assert.throws(() => detectManifest(['Fleet', 'Mes PR']), /Unknown desktop navigation layout/);
  assert.throws(() => detectManifest(['Mes PR', 'Fleet', 'Reviews']), /Unknown desktop navigation layout/);
  assert.throws(() => detectManifest(['Fil', 'Mes PR', 'Reviews']), /Unknown desktop navigation layout/);

  for (const manifest of Object.values(MANIFESTS)) {
    for (const role of manifest.roles) {
      assert.doesNotMatch(role, /^\d+$/, 'role must not be a numeric tab position: ' + role);
    }
  }
  assert.deepEqual(
    ['chief', 'personal', 'reviews', 'compare', 'zoom', 'conversation', 'search', 'help', 'personal-pr', 'personal-comments', 'personal-ci', 'personal-files', 'personal-demo'].filter(
      (role) => !MANIFESTS['three-space'].roleSet.has(role),
    ),
    [],
  );

  assert.equal(sceneRole('1280-light-chief'), 'chief');
  assert.equal(sceneRole('1280-dark-chief-1'), 'chief');
  assert.equal(sceneRole('1440-light-personal-comments'), 'personal-comments');
  assert.equal(sceneRole('1920-dark-personal-content-0'), 'personal');
  assert.equal(sceneRole('bad-key'), null);
});

test('same-manifest comparison is strictly zero-diff and catches missing scenes or single-pixel regressions', () => {
  const manifest = MANIFESTS['three-space'];
  const scenes = expectedManifestScenes(manifest, SIZES, THEMES);
  scenes.add('1280-light-chief-1');
  const plan = planComparison({
    baseManifest: manifest,
    headManifest: manifest,
    baseScenes: scenes,
    headScenes: scenes,
  });
  assert.equal(plan.kind, 'same-manifest');
  assert.equal(plan.reviewRequired, false);
  assert.deepEqual(plan.strict, plan.comparable);

  const ok = evaluateComparison({
    plan,
    repeatCounts: zeroCounts(scenes),
    changeCounts: zeroCounts(scenes),
  });
  assert.equal(ok.reviewRequired, false);
  assert.equal(comparisonExitCode(ok), 0);
  assert.deepEqual(ok.changed, []);
  assert.equal(ok.unchanged.length, scenes.size);

  // Single changed pixel fails strictly.
  const onePixelDiff = { ...zeroCounts(scenes), '1280-light-chief': 1 };
  assert.throws(
    () => evaluateComparison({ plan, repeatCounts: zeroCounts(scenes), changeCounts: onePixelDiff }),
    /1280-light-chief/,
  );

  // Missing scene on head fails strictly.
  const missingHead = new Set(scenes);
  missingHead.delete('1440-dark-help');
  const missingPlan = planComparison({
    baseManifest: manifest,
    headManifest: manifest,
    baseScenes: scenes,
    headScenes: missingHead,
  });
  const missingCounts = zeroCounts(missingHead);
  assert.throws(
    () => evaluateComparison({ plan: missingPlan, repeatCounts: zeroCounts(scenes), changeCounts: missingCounts }),
    /1440-dark-help/,
  );

  // Unstable base repeat fails even when changes are zero.
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: { ...zeroCounts(scenes), '1920-light-reviews': 1 },
        changeCounts: zeroCounts(scenes),
      }),
    /1920-light-reviews/,
  );

  assert.throws(
    () => planComparison({
      baseManifest: manifest, headManifest: manifest, baseScenes: scenes, headScenes: scenes, sameCommit: true,
    }),
    /same commit/,
  );

  // Self-comparison is refused.
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: zeroCounts(scenes),
        changeCounts: zeroCounts(scenes),
        leftLabel: 'head',
        rightLabel: 'head',
      }),
    /against itself/,
  );
});

test('five-space to three-space transition records retired replacements and keeps strict completeness and repeat gates', () => {
  const baseManifest = MANIFESTS['five-space'];
  const headManifest = MANIFESTS['three-space'];
  const baseScenes = expectedManifestScenes(baseManifest, SIZES, THEMES);
  baseScenes.add('1280-light-feed-1');
  baseScenes.add('1280-light-conversation-space-1');
  baseScenes.add('1280-light-fleet-1');
  const headScenes = expectedManifestScenes(headManifest, SIZES, THEMES);
  headScenes.add('1280-light-chief-1');

  const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
  assert.equal(plan.kind, 'manifest-transition');
  assert.equal(plan.reviewRequired, true);
  assert.equal(plan.comparable.length, 11 * SIZES.length * THEMES.length);
  assert.deepEqual(Object.keys(plan.retired).sort(), Object.keys(RETIRED_SCENES).sort());
  assert.deepEqual(Object.keys(plan.added).sort(), Object.keys(ADDED_SCENES).sort());
  assert.ok(plan.retired.feed.scenes.includes('1280-light-feed-1'));
  assert.ok(plan.retired['conversation-space'].scenes.includes('1280-light-conversation-space-1'));
  assert.ok(plan.added.conversation.scenes.includes('1280-light-conversation'));
  assert.ok(plan.added.chief.scenes.includes('1280-light-chief-1'));

  const intentionalDiffs = Object.fromEntries(plan.comparable.map((key) => [key, 42]));
  const result = evaluateComparison({
    plan,
    repeatCounts: zeroCounts(baseScenes),
    headRepeatCounts: zeroCounts(headScenes),
    changeCounts: intentionalDiffs,
  });
  assert.equal(result.reviewRequired, true);
  assert.equal(comparisonExitCode(result), 2);
  assert.equal(comparisonExitCode(evaluateComparison({
    plan,
    repeatCounts: zeroCounts(baseScenes),
    headRepeatCounts: zeroCounts(headScenes),
    changeCounts: zeroCounts(plan.comparable),
  })), 2, 'new scenes still need review even if every shared pixel matches');
  assert.equal(result.changed.length, plan.comparable.length);
  assert.deepEqual(result.unchanged, []);

  // Negative: missing shared scene or unequal-size failure (omitted from counts) fails the transition.
  const droppedShared = { ...intentionalDiffs };
  delete droppedShared['1280-light-search'];
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: zeroCounts(baseScenes),
        headRepeatCounts: zeroCounts(headScenes),
        changeCounts: droppedShared,
      }),
    /1280-light-search/,
  );

  // Negative: unstable base repeat fails the transition.
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: { ...zeroCounts(baseScenes), '1280-light-feed': 1 },
        headRepeatCounts: zeroCounts(headScenes),
        changeCounts: intentionalDiffs,
      }),
    /1280-light-feed/,
  );

  // Negative: unstable head repeat fails the transition.
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: zeroCounts(baseScenes),
        headRepeatCounts: { ...zeroCounts(headScenes), '1280-light-chief': 1 },
        changeCounts: intentionalDiffs,
      }),
    /1280-light-chief/,
  );

  // Negative: skipping head repeat verification fails the transition.
  assert.throws(
    () =>
      evaluateComparison({
        plan,
        repeatCounts: zeroCounts(baseScenes),
        changeCounts: intentionalDiffs,
      }),
    /head repeat/,
  );

  // Negative: reverse transition, same-commit transition, unmapped retired/added roles and wrong-manifest scenes fail.
  assert.throws(
    () => planComparison({ baseManifest: headManifest, headManifest: baseManifest, baseScenes: headScenes, headScenes: baseScenes }),
    /Unsupported manifest transition/,
  );
  assert.throws(
    () => planComparison({ baseManifest, headManifest, baseScenes, headScenes, sameCommit: true }),
    /same commit/,
  );
  const incompleteRetired = { ...RETIRED_SCENES };
  delete incompleteRetired.feed;
  assert.throws(
    () => planComparison({ baseManifest, headManifest, baseScenes, headScenes, retiredMap: incompleteRetired }),
    /Unmapped retired scene role: feed/,
  );
  const incompleteAdded = { ...ADDED_SCENES };
  delete incompleteAdded.chief;
  assert.throws(
    () => planComparison({ baseManifest, headManifest, baseScenes, headScenes, addedMap: incompleteAdded }),
    /Unmapped added scene role: chief/,
  );
  const wrongRoleHead = new Set([...headScenes, '1280-light-feed']);
  assert.throws(
    () => planComparison({ baseManifest, headManifest, baseScenes, headScenes: wrongRoleHead }),
    /does not match manifest three-space/,
  );
});

test('the day is added to the three spaces, which are still compared one by one', () => {
  const [baseManifest, headManifest] = [MANIFESTS['three-space'], MANIFESTS['four-space']];
  const [baseScenes, headScenes] = [baseManifest, headManifest].map((manifest) => expectedManifestScenes(manifest, SIZES, THEMES));
  const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
  assert.equal(plan.reviewRequired, true);
  assert.deepEqual(plan.comparable, [...baseScenes].sort());
  assert.deepEqual(plan.retired, {});
  assert.deepEqual(Object.keys(plan.added), Object.keys(DAY_SCENES));
  assert.equal(plan.added.day.scenes.length, SIZES.length * THEMES.length);

  const counts = zeroCounts(plan.comparable);
  const result = evaluateComparison({ plan, repeatCounts: zeroCounts(baseScenes), headRepeatCounts: zeroCounts(headScenes), changeCounts: counts });
  assert.equal(comparisonExitCode(result), 2, 'a new scene needs eyes even when nothing else changed');
  delete counts['1440-dark-chief'];
  assert.throws(
    () => evaluateComparison({ plan, repeatCounts: zeroCounts(baseScenes), headRepeatCounts: zeroCounts(headScenes), changeCounts: counts }),
    /1440-dark-chief/,
  );
  assert.throws(() => planComparison({ baseManifest: MANIFESTS['five-space'], headManifest, baseScenes: expectedManifestScenes(MANIFESTS['five-space']), headScenes }), /Unsupported manifest transition/);
  assert.throws(() => planComparison({ baseManifest, headManifest, baseScenes, headScenes, addedMap: {} }), /Unmapped added scene role: day/);
});

test('the works in hand are added to the four spaces, which stay behind another bar', () => {
  const [baseManifest, headManifest] = [MANIFESTS['four-space'], MANIFESTS['in-hand']];
  assert.deepEqual(headManifest.spaces, baseManifest.spaces);
  assert.notEqual(headManifest.bar, baseManifest.bar);
  const [baseScenes, headScenes] = [baseManifest, headManifest].map((manifest) => expectedManifestScenes(manifest, SIZES, THEMES));
  const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
  assert.equal(plan.reviewRequired, true);
  assert.deepEqual(plan.comparable, [...baseScenes].sort());
  assert.deepEqual(plan.retired, {});
  assert.deepEqual(Object.keys(plan.added), Object.keys(WORKS_SCENES));
  assert.equal(plan.added.works.scenes.length, SIZES.length * THEMES.length);
  const result = evaluateComparison({ plan, repeatCounts: zeroCounts(baseScenes), headRepeatCounts: zeroCounts(headScenes), changeCounts: zeroCounts(plan.comparable) });
  assert.equal(comparisonExitCode(result), 2);
});

test('Fleet space retires from the bar, with or without Usine, while old manifests keep working', () => {
  const baseManifest = MANIFESTS['in-hand'];
  const baseScenes = expectedManifestScenes(baseManifest, SIZES, THEMES);

  for (const [id, expectedAdded] of [
    ['chief-beside', []],
    ['chief-beside-factory', ['factory']],
  ]) {
    const headManifest = MANIFESTS[id];
    assert.ok(headManifest, id);
    const headScenes = expectedManifestScenes(headManifest, SIZES, THEMES);
    const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
    assert.equal(plan.kind, 'manifest-transition');
    assert.equal(plan.reviewRequired, true);
    assert.deepEqual(Object.keys(plan.retired), ['chief']);
    assert.deepEqual(plan.retired.chief.replacedBy, ['day', 'conversation']);
    assert.deepEqual(Object.keys(plan.added), expectedAdded);
    const result = evaluateComparison({
      plan,
      repeatCounts: zeroCounts(baseScenes),
      headRepeatCounts: zeroCounts(headScenes),
      changeCounts: zeroCounts(plan.comparable),
    });
    assert.equal(comparisonExitCode(result), 2);
  }
});

test('Mes PR space retires from the bar, with or without Usine, while old manifests keep working', () => {
  for (const [from, to] of [
    ['chief-beside', 'no-personal'],
    ['chief-beside-factory', 'no-personal-factory'],
  ]) {
    const baseManifest = MANIFESTS[from];
    const headManifest = MANIFESTS[to];
    const baseScenes = expectedManifestScenes(baseManifest, SIZES, THEMES);
    const headScenes = expectedManifestScenes(headManifest, SIZES, THEMES);
    const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
    assert.equal(plan.kind, 'manifest-transition');
    assert.equal(plan.reviewRequired, true);
    assert.deepEqual(Object.keys(plan.retired), ['personal']);
    assert.deepEqual(plan.retired.personal.replacedBy, ['day', 'personal-pr']);
    assert.deepEqual(Object.keys(plan.added), []);
    const result = evaluateComparison({
      plan,
      repeatCounts: zeroCounts(baseScenes),
      headRepeatCounts: zeroCounts(headScenes),
      changeCounts: zeroCounts(plan.comparable),
    });
    assert.equal(comparisonExitCode(result), 2);
  }
});

test('Usine space retires from the bar into day-pulls while old manifests keep working', () => {
  for (const [from, expectedRetired] of [
    ['day-pulls-factory', ['factory']],
    ['no-personal-factory', ['reviews', 'factory']],
    ['chief-beside-factory', ['personal', 'reviews', 'factory']],
  ]) {
    const baseManifest = MANIFESTS[from];
    const headManifest = MANIFESTS['day-pulls'];
    const baseScenes = expectedManifestScenes(baseManifest, SIZES, THEMES);
    const headScenes = expectedManifestScenes(headManifest, SIZES, THEMES);
    const plan = planComparison({ baseManifest, headManifest, baseScenes, headScenes });
    assert.equal(plan.kind, 'manifest-transition');
    assert.equal(plan.reviewRequired, true);
    assert.deepEqual(Object.keys(plan.retired).sort(), [...expectedRetired].sort());
    assert.deepEqual(plan.retired.factory.replacedBy, ['day']);
    assert.deepEqual(Object.keys(plan.added), []);
    const result = evaluateComparison({
      plan,
      repeatCounts: zeroCounts(baseScenes),
      headRepeatCounts: zeroCounts(headScenes),
      changeCounts: zeroCounts(plan.comparable),
    });
    assert.equal(comparisonExitCode(result), 2);
  }
});
