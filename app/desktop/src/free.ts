/** Between a card and what stands beside it, in pixels. */
export const gap = 12;

/**
 * How far over the foot of its column a card stands on nothing, at the lowest place that has room for it: `own` is its
 * height, and `top` and `bottom` are the edges of what shows of this column. Nothing when it has no such place.
 */
export function freeOver(
  { top, bottom, own }: { top: number; bottom: number; own: number },
  blocks: readonly { top: number; bottom: number }[],
): number | undefined {
  let low = bottom;
  for (const block of [...blocks].sort((a, b) => b.bottom - a.bottom))
    if (block.top < bottom && block.bottom + gap > low - own) low = Math.min(low, block.top - gap);
  return low - own < top + gap ? undefined : bottom - low;
}
