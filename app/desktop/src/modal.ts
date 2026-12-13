import { useLayoutEffect, useState } from 'react';

const layers = 'dialog[open], [role=dialog][data-open], [role=alertdialog][data-open]';
const shielded = new WeakSet<Event>();

// Base UI closes its layer before an event bubbles up to the page, so each event
// records at the very first step whether a modal was open when it happened.
for (const type of ['keydown', 'click', 'wheel', 'touchmove'])
  window.addEventListener(
    type,
    (e) => {
      if (document.querySelector(layers)) shielded.add(e);
    },
    { capture: true, passive: true },
  );

/** The event belongs to an open modal: the page behind it must not react. */
export const behindModal = (e: Event) => shielded.has(e);

/** Last resort for focus: the title of the visible space. */
export function focusTitle() {
  const title = document.querySelector<HTMLElement>('.workspace > section:not([hidden]) h1');
  if (title) title.tabIndex = -1;
  title?.focus();
}

/**
 * Remember what had the focus. The returned function hands it back once the
 * dialog is gone: to the opener, else to its row, else to the title of the space.
 */
function holdFocus() {
  const opener = document.activeElement;
  const row = opener?.closest('details')?.querySelector('summary');
  // The opener can leave the page in the same update as the dialog.
  return () =>
    queueMicrotask(() => {
      const lost = !document.activeElement || document.activeElement === document.body;
      if (!lost || !opener || opener === document.body) return;
      for (const el of [opener, row])
        if (el instanceof HTMLElement && el.isConnected && el.getClientRects().length) {
          el.focus({ preventScroll: true });
          if (document.activeElement === el) return;
        }
      focusTitle();
    });
}

/** Give the focus back when the calling dialog unmounts. The opener is read before anything moves. */
export function useReturnFocus() {
  const [restore] = useState(holdFocus);
  useLayoutEffect(() => restore, []);
}

/** Open a native dialog. The returned function closes it and gives the focus back. */
export function openModal(node: HTMLDialogElement) {
  const restore = holdFocus();
  node.showModal();
  return () => {
    node.close();
    restore();
  };
}
