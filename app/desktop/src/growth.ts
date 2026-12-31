/** The width that each field was measured at: 0 while it is hidden. */
const widths = new WeakMap<Element, number>();
/** A field shows again, or its column has another width: its text takes other lines. As wide as it was, it needs no less. */
const sizes = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    /** It has left with its page, which tells a last size: nothing holds it here. */
    if (!target.isConnected) {
      sizes.unobserve(target);
      widths.delete(target);
    } else grow(target as HTMLTextAreaElement, target.getBoundingClientRect().width === widths.get(target));
  }
});
/**
 * Letters whose font comes late are not as wide as what stood in for them: their text takes other lines too. Safari says
 * that a font is asked for, never that it has come: `ready` does. In a frame, so that a window that has just taken
 * another size has its columns in their place.
 */
document.fonts.addEventListener('loading', async () => {
  await document.fonts.ready;
  requestAnimationFrame(() => {
    for (const field of document.querySelectorAll('textarea')) if (widths.has(field)) grow(field);
  });
});

/** What of its text is out of sight, over what shows and under it, and where one is in it: its style draws them. */
function edges(field: HTMLTextAreaElement) {
  const { scrollTop, scrollHeight, clientHeight, style } = field;
  const more = scrollHeight - clientHeight;
  field.toggleAttribute('data-over', scrollTop > 1);
  field.toggleAttribute('data-under', scrollTop < more - 1);
  if (more < 1) return;
  style.setProperty('--part', `${(100 * clientHeight) / scrollHeight}%`);
  style.setProperty('--at', `${(100 * scrollTop) / more}%`);
}
const scrolled = ({ currentTarget }: Event) => edges(currentTarget as HTMLTextAreaElement);

/**
 * A field is as high as its text, up to the limit of its style. Call it in a layout effect when the text
 * changes: its width is followed from there. Measured, the field is short for a moment: what holds it keeps
 * its height, or the page and the lists around it would lose their place. Each measure is one more layout of a page
 * that can hold a long talk: `added` says that the text was only added to at its end, so it needs no less than before.
 * Says whether the field got taller.
 */
export function grow(field: HTMLTextAreaElement, added = false) {
  const taller = fit(field, added);
  edges(field);
  return taller;
}

function fit(field: HTMLTextAreaElement, added: boolean) {
  if (!widths.has(field)) {
    sizes.observe(field);
    field.addEventListener('scroll', scrolled, { passive: true });
  }
  const { width } = field.getBoundingClientRect();
  const same = widths.get(field) === width;
  widths.set(field, width);
  // Hidden, it has no height to measure. That is done when it shows again, before it is painted.
  if (!width) return false;
  const height = field.offsetHeight;
  // What does not fit says how much it needs.
  const more = field.scrollHeight - field.clientHeight;
  if (more > 0) field.style.height = `${height + more}px`;
  if (more > 0 || (added && same)) return field.offsetHeight > height;
  const box = field.parentElement!;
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
