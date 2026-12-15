// Chromium decodes its own opaque screenshots. Count a pixel once even if several channels changed.
export function pixels(left, right) {
  if (left.width !== right.width || left.height !== right.height) throw new Error('Different image sizes');
  const expectedLength = left.width * left.height * 4;
  if (left.data.length !== expectedLength || right.data.length !== expectedLength)
    throw new Error('Invalid image buffer length');
  const diff = new Uint8ClampedArray(left.data.length);
  let count = 0;
  for (let i = 0; i < diff.length; i += 4) {
    if (
      left.data[i] !== right.data[i] ||
      left.data[i + 1] !== right.data[i + 1] ||
      left.data[i + 2] !== right.data[i + 2] ||
      left.data[i + 3] !== right.data[i + 3]
    ) {
      count++;
      diff.set([220, 32, 90, 255], i);
    }
  }
  return { count, diff };
}

export function requirePresent(expected, counts) {
  const missing = expected.filter((name) => !Number.isInteger(counts[name]) || counts[name] < 0);
  if (missing.length) throw new Error('Missing or invalid scenes: ' + missing.join(', '));
}

export function requireMatch(expected, counts) {
  const failures = expected.filter((name) => counts[name] !== 0);
  if (failures.length) throw new Error('Changed or missing scenes: ' + failures.join(', '));
}

export function evaluateComparison({
  plan,
  repeatCounts,
  headRepeatCounts,
  changeCounts,
  leftLabel = 'base',
  rightLabel = 'head',
}) {
  if (leftLabel === rightLabel) throw new Error('Cannot compare a build against itself');
  requireMatch(plan.baseScenes, repeatCounts);
  if (plan.kind === 'manifest-transition') {
    if (!headRepeatCounts) throw new Error('Manifest transition requires head repeat verification');
    requireMatch(plan.headScenes, headRepeatCounts);
  }
  requirePresent(plan.comparable, changeCounts);
  if (plan.strict.length) requireMatch(plan.strict, changeCounts);
  const changed = plan.comparable.filter((name) => changeCounts[name] > 0);
  const unchanged = plan.comparable.filter((name) => changeCounts[name] === 0);
  return {
    kind: plan.kind,
    from: plan.from,
    to: plan.to,
    reviewRequired: plan.reviewRequired,
    comparable: plan.comparable,
    changed,
    unchanged,
    retired: plan.retired,
    added: plan.added,
  };
}

// An intentional layout change can produce complete evidence without earning a green check.
export function comparisonExitCode(transition) {
  return transition.reviewRequired ? 2 : 0;
}
