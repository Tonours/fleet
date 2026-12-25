/** Fields whose text changed while they were hidden. */
const hidden = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    hidden.unobserve(target);
    grow(target as HTMLTextAreaElement);
  }
});

/**
 * A field is as high as its text, up to the limit of its style. Call it in a layout effect.
 * Measured, the field is short for a moment: what holds it keeps its height, or the page and the lists around
 * it would lose their place. Says whether the field got taller.
 */
export function grow(field: HTMLTextAreaElement) {
  if (!field.getClientRects().length) {
    // It has no height to measure. That is done when it shows again, before it is painted.
    hidden.observe(field);
    return false;
  }
  const box = field.parentElement!;
  const height = field.offsetHeight;
  // Not a height: in a column too low for it, the box would shrink with the field.
  box.style.minHeight = `${box.offsetHeight}px`;
  field.style.height = 'auto';
  field.style.height = `${field.scrollHeight}px`;
  box.style.minHeight = '';
  return field.offsetHeight > height;
}
