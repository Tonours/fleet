/** The width that each field was measured at: 0 while it is hidden. */
const widths = new WeakMap<Element, number>();
/** A field shows again, or its column has another width: its text takes other lines. */
const sizes = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    /** It has left with its page, which tells a last size: nothing holds it here. */
    if (!target.isConnected) {
      sizes.unobserve(target);
      widths.delete(target);
    } else if (target.getBoundingClientRect().width !== widths.get(target)) grow(target as HTMLTextAreaElement);
  }
});

/**
 * A field is as high as its text, up to the limit of its style. Call it in a layout effect when the text
 * changes: its width is followed from there. Measured, the field is short for a moment: what holds it keeps
 * its height, or the page and the lists around it would lose their place. Says whether the field got taller.
 */
export function grow(field: HTMLTextAreaElement) {
  if (!widths.has(field)) sizes.observe(field);
  const { width } = field.getBoundingClientRect();
  widths.set(field, width);
  // Hidden, it has no height to measure. That is done when it shows again, before it is painted.
  if (!width) return false;
  const box = field.parentElement!;
  const height = field.offsetHeight;
  // Not a height: in a column too low for it, the box would shrink with the field.
  box.style.minHeight = `${box.offsetHeight}px`;
  // In a grid the row takes what its box keeps, and the field would fill it.
  field.style.alignSelf = 'start';
  field.style.height = 'auto';
  field.style.height = `${field.scrollHeight + field.offsetHeight - field.clientHeight}px`;
  field.style.alignSelf = '';
  box.style.minHeight = '';
  return field.offsetHeight > height;
}
