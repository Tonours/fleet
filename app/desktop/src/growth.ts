/** The width that each field was measured at: 0 while it is hidden. */
const widths = new WeakMap<Element, number>();
/** When what is too long will be tinted, in a field that is typed in. */
const later = new WeakMap<Element, ReturnType<typeof setTimeout>>();
/** A field shows again, or its column has another width: its text takes other lines. As wide as it was, it needs no less. */
const sizes = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    const field = target as HTMLTextAreaElement;
    const same = field.getBoundingClientRect().width === widths.get(field);
    /** It has left with its page, which tells a last size: nothing holds it here. */
    if (!field.isConnected) {
      sizes.unobserve(field);
      widths.delete(field);
    } else if (same && later.has(field)) {
      fit(field, true);
      edges(field);
    } else grow(field, same);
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

/** What a field does not say: where its words are. Here they are on the same lines, in a tree that styles nothing else. */
let twin: HTMLElement | undefined;
function twinOf(field: HTMLTextAreaElement, text: string) {
  if (!twin) {
    const host = document.createElement('div');
    host.style.cssText = 'position: fixed; inset: 0 auto auto 0; contain: layout style; visibility: hidden';
    twin = document.createElement('div');
    host.attachShadow({ mode: 'closed' }).append(twin);
    document.documentElement.append(host);
  }
  const { font, letterSpacing, padding, width, tabSize } = getComputedStyle(field);
  Object.assign(twin.style, { boxSizing: 'border-box', whiteSpace: 'pre-wrap', overflowWrap: 'break-word', font, letterSpacing, padding, width, tabSize });
  twin.textContent = text;
  return twin.firstChild!;
}

/** Where the line of the caret stands in its field, from its top edge. */
export function lineOf(field: HTMLTextAreaElement) {
  const { value, selectionStart, selectionEnd, selectionDirection, scrollTop } = field;
  const at = selectionDirection === 'backward' ? selectionStart : selectionEnd;
  const range = document.createRange();
  const next = value[at];
  const prev = value[at - 1];
  if (next !== undefined && next !== '\n') {
    const words = twinOf(field, value);
    const step = (value.codePointAt(at) ?? 0) > 0xffff ? 2 : 1;
    range.setStart(words, at);
    range.setEnd(words, Math.min(value.length, at + step));
  } else if (prev !== undefined && prev !== '\n') {
    const words = twinOf(field, value);
    const step = at >= 2 && (value.codePointAt(at - 2) ?? 0) > 0xffff ? 2 : 1;
    range.setStart(words, Math.max(0, at - step));
    range.setEnd(words, at);
  } else {
    /** An empty line (start, end, or between line breaks): a zero-width space cannot alter any wrap. */
    const words = twinOf(field, value.slice(0, at) + '\u200b' + value.slice(at));
    range.setStart(words, at);
    range.setEnd(words, at + 1);
  }
  const rects = range.getClientRects();
  const { top, height } = rects.length ? rects[rects.length - 1] : range.getBoundingClientRect();
  const half = parseFloat(getComputedStyle(field).lineHeight) / 2;
  const middle = top + height / 2 - scrollTop;
  return { top: middle - half, bottom: middle + half };
}

/** Brings the line of the caret into what shows of its field, with the next one, as the browser does for a key. There already, it stays. */
export function showLine(field: HTMLTextAreaElement) {
  const { top, bottom } = lineOf(field);
  const [over, under] = ['paddingTop', 'paddingBottom'].map((edge) => parseFloat(getComputedStyle(field)[edge as 'paddingTop']));
  const { scrollTop: from, clientHeight: high } = field;
  /** Two lines leave no room for another one. */
  const near = Math.max(0, Math.min(bottom - top, high - over - under - 2 * (bottom - top)));
  field.scrollTop = Math.min(from + top - over - near, Math.max(from, from + bottom + under + near - high));
}

/** Past so much of it, what is too long is one block: a browser would draw thousands of lines each time. */
const most = { characters: 4000, lines: 60 };

/** What does not fit, from `data-past` to `data-until`, is tinted where it is: one layer for each line, behind the words. */
function tint(field: HTMLTextAreaElement) {
  const { value, dataset, style } = field;
  const start = Number(dataset.past);
  const end = dataset.until ? Math.min(value.length, Number(dataset.until)) : value.trimEnd().length;
  if (!dataset.past || start >= end) return void style.removeProperty('--excess');
  const words = twinOf(field, value.slice(0, start + most.characters));
  const range = document.createRange();
  range.setStart(words, start);
  range.setEnd(words, Math.min(end, start + most.characters));
  const parts = [...range.getClientRects()];
  const lines: DOMRect[] = [];
  /** The space where a line ends has a place of its own. */
  for (const part of parts) {
    const line = lines.at(-1);
    if (line?.y === part.y) line.width = part.right - line.x;
    else if (part.width) lines.push(part);
  }
  /** From its second line on: the first one can start under words that fit. */
  const rest = (lines.length > most.lines || end > start + most.characters) && (lines.splice(Math.max(1, Math.min(lines.length, most.lines) - 1))[0] ?? parts.at(-1));
  if (rest) {
    const { paddingRight, paddingBottom, width } = getComputedStyle(field);
    lines.push(new DOMRect(rest.x, rest.y, parseFloat(width) - parseFloat(paddingRight) - rest.x, field.scrollHeight - parseFloat(paddingBottom) - rest.y));
  }
  const layers = lines.map(({ x, y, width, height }) => `linear-gradient(var(--tint) 0 0) ${x}px ${y}px / ${width}px ${height}px no-repeat local`);
  style.setProperty('--excess', layers.join());
}

/**
 * A field is as high as its text, up to the limit of its style. Call it in a layout effect when the text
 * changes: its width is followed from there. Measured, the field is short for a moment: what holds it keeps
 * its height, or the page and the lists around it would lose their place. Each measure is one more layout of a page
 * that can hold a long talk: `added` says that the text was only added to at its end, so it needs no less than before.
 * What is `typed` shows first, and what of it is too long is tinted once the hand rests. What is taken away takes its
 * tint along, as a key can be held for long. Says whether the field got taller.
 */
export function grow(field: HTMLTextAreaElement, added = false, typed = false) {
  const taller = fit(field, added);
  edges(field);
  if (!field.dataset.past || (!typed && field.value.length <= most.characters)) tint(field);
  else if (added || !later.has(field)) {
    clearTimeout(later.get(field));
    const draws = () => {
      later.delete(field);
      tint(field);
    };
    later.set(field, setTimeout(draws, 100));
  }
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
