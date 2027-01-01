/**
 * Keeps what scrolls in `box` as long as it was, while it changes. What leaves goes before what comes is there, and
 * Safari can lay the page out in between: it ends higher for a moment, and the browser takes the view up to that end.
 * Nothing would tell that from an owner who goes up.
 */
export function strut(box: HTMLElement, content: Element, length = () => box.scrollHeight) {
  const el = document.createElement('div');
  const room = el.appendChild(document.createElement('div'));
  el.dataset.part = 'strut';
  content.before(el);
  return {
    /** The page ends where its content does: the view is about to be placed in it. */
    yields() {
      room.style.height = '0';
    },
    /** From now on it is at least as long as it is. */
    holds() {
      const above = el.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
      room.style.height = `${length() - above}px`;
    },
    remove: () => el.remove(),
  };
}
