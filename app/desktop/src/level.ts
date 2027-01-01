/** What is said of a line, by its places from the top of the margin where it stands. */
export interface Level {
  /** Where it would be level with its line. */
  at: number;
  /** Where that line ends. */
  end: number;
  height: number;
}

/**
 * Where each one stands in the margin, from the first line to the last: level with its line, under what is `over` them all,
 * and `gap` under the one before. A foot covers the end of the margin, `foot` high: one whose line is down there goes up
 * over it, so each has a room to move in, `from` there, and stands at its end. `raise` is what those under it take over the
 * foot when it does. None goes past the `end` of the margin, as far as they have the room.
 */
export function levels(all: readonly Level[], over: number, foot: number, gap: number, end = Infinity) {
  let last = end;
  const most = all.map(({ height }) => height).reduceRight<number[]>((tops, height) => {
    tops.unshift(last - height);
    last = tops[0] - gap;
    return tops;
  }, []);
  let free = over;
  const tops = all.map(({ at, height }, i) => {
    const top = Math.max(Math.min(at, most[i]), free);
    free = top + height + gap;
    return top;
  });
  /** The highest that each one goes, from the last one: those that would touch go up together. */
  const up: number[] = [];
  const raise: number[] = [];
  for (let i = all.length - 1; i >= 0; i--) {
    const { end, height } = all[i];
    const touches = i + 1 < all.length && up[i + 1] < tops[i] + height + gap;
    raise[i] = touches ? raise[i + 1] + all[i + 1].height + gap : 0;
    up[i] = end - foot - raise[i] - height;
  }
  free = over;
  return all.map(({ height }, i) => {
    const from = Math.min(tops[i], Math.max(up[i], free));
    free = from + height + gap;
    return { from, room: tops[i] - from + height, raise: raise[i] };
  });
}
