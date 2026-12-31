import { along, clearing, leads } from './inView';

/** Where it stands on its page, however far that is scrolled, and while its dialog still opens. */
function place(el: Element | null) {
  let top = 0;
  for (; el instanceof HTMLElement; el = el.offsetParent) top += el.offsetTop;
  return top;
}

/** What can scroll around it. A field that is pinned there does not go with it. */
function around(field: Element) {
  const pages: HTMLElement[] = [];
  for (let el = field.parentElement; el; el = el.parentElement) {
    const { overflowY, position } = getComputedStyle(el);
    if (/auto|scroll/.test(overflowY)) pages.push(el);
    if (position === 'sticky') break;
  }
  return pages;
}

const scrolls = (page: HTMLElement) => page.scrollHeight > page.clientHeight;

/**
 * What comes over the field that the owner writes in, or leaves, does not move it: its page goes along, before it is
 * drawn. The conversation sees to its own fields (`place.ts`).
 */
export function holdField() {
  let field: HTMLElement | undefined;
  let pages: HTMLElement[] = [];
  /** Where it stood on its page, and how far that was scrolled. */
  let stands = 0;
  let scrolled = 0;
  /** How far its first line stood under what is pinned, and whether it held its page there. */
  let under = 0;
  let held = false;

  function note() {
    if (!field) return;
    pages = around(field);
    const page = pages.find(scrolls) ?? pages[0];
    if (!page) return;
    const view = clearing(page);
    stands = place(field);
    scrolled = page.scrollTop;
    under = field.getBoundingClientRect().top - view.top;
    held = leads(field, view.bottom);
    /** Chromium holds what shows in a dialog too, a moment later: the page would go twice as far. */
    for (const one of pages) one.style.overflowAnchor = held ? 'none' : '';
  }
  function take() {
    for (const one of pages) one.style.overflowAnchor = '';
    pages = [];
    const el = document.activeElement;
    const own = el instanceof HTMLElement && el.matches('textarea, input:not([type=checkbox], [type=radio])') && !el.closest('[data-part=transcript], [data-part=composer]');
    field = own ? el : undefined;
    note();
  }
  function hold() {
    if (!field?.offsetParent) return;
    const page = around(field).find(scrolls);
    const by = place(field) - stands;
    /** From where it was read last: since then the browser can have cut its scroll, and a list have held its rows. */
    if (page && by && held) page.scrollTop = scrolled + along(page, field, by, under, scrolled);
    note();
  }
  new MutationObserver(hold).observe(document.body, {
    childList: true,
    characterData: true,
    subtree: true,
    attributeFilter: ['class', 'style', 'hidden', 'open'],
  });
  for (const act of ['focusin', 'focusout']) window.addEventListener(act, take);
  window.addEventListener('resize', note);
  window.addEventListener('scroll', note, { capture: true, passive: true });
}
