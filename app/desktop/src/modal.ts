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
 * Open a native dialog. The returned function closes it and hands focus back to
 * its opener, else to the row that held the opener, else to the title of the space.
 */
export function openModal(node: HTMLDialogElement) {
  const opener = document.activeElement;
  const row = opener?.closest('details')?.querySelector('summary');
  node.showModal();
  return () => {
    node.close();
    // The opener can leave the page in the same update as the dialog.
    queueMicrotask(() => {
      const lost = !document.activeElement || document.activeElement === document.body;
      if (!lost || !opener || opener === document.body) return;
      if (row?.isConnected && row.getClientRects().length) return row.focus();
      focusTitle();
    });
  };
}
