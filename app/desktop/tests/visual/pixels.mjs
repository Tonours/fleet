// Chromium decodes its own opaque screenshots. Count a pixel once even if several channels changed.
export function pixels(left, right) {
  if (left.width !== right.width || left.height !== right.height) throw new Error('Different image sizes');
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

export function requireMatch(expected, counts) {
  const failures = expected.filter((name) => counts[name] !== 0);
  if (failures.length) throw new Error('Changed or missing scenes: ' + failures.join(', '));
}
