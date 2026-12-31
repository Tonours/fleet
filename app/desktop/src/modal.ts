import { useLayoutEffect, useState, type ReactNode, type RefObject } from 'react';

const layers = '[role=dialog][data-open], [role=alertdialog][data-open]';
const shielded = new WeakSet<Event>();
let clicked: Element | null = null;
let clearClick = 0;

// Base UI closes its layer before an event bubbles up to the page, so each event
// records at the very first step whether a modal was open when it happened.
for (const type of ['keydown', 'click', 'wheel', 'touchmove'])
  window.addEventListener(
    type,
    (e) => {
      if (modalOpen()) shielded.add(e);
      if (type === 'click') {
        clicked = e.target instanceof Element ? e.target : null;
        window.clearTimeout(clearClick);
        clearClick = window.setTimeout(() => {
          clicked = null;
        }, 0);
      }
    },
    { capture: true, passive: true },
  );

/** A modal is open right now. */
export const modalOpen = () => !!document.querySelector(layers);

/** The event belongs to an open modal: the page behind it must not react. */
export const behindModal = (e: Event) => shielded.has(e);

const highest = () => [...document.querySelectorAll<HTMLElement>(layers)].at(-1);

/**
 * What ends by itself asks for the keyboard: a reply that stops, a file that was read. An open modal keeps it, until
 * the owner's answer in it leads back to what they write.
 */
window.addEventListener('focusin', ({ target, relatedTarget: had }) => {
  const modal = highest();
  if (!modal || modal.contains(clicked) || !(target instanceof HTMLElement)) return;
  /** A list that the modal opened is in neither. */
  const behind = target.closest(layers) ?? target.closest('#app');
  if (!behind || behind === modal) return;
  if (had instanceof HTMLElement && modal.contains(had)) had.focus({ preventScroll: true });
  else target.blur();
});

/**
 * Goes in a modal: as it opens, the keyboard leaves what is behind, for `first` if there is one. The library gives it
 * a frame later. In a busy window, what was written until then went to the message behind, and Enter sent it.
 */
export function Keyboard({ first }: { first?: RefObject<HTMLElement | null> }) {
  useLayoutEffect(() => {
    /** The library notes in this same update what had it, to give it back. */
    queueMicrotask(() => {
      const had = document.activeElement;
      if (first?.current) first.current.focus();
      else if (had instanceof HTMLElement && highest()?.contains(had) === false) had.blur();
    });
  }, []);
  return null;
}

const visible = '[data-part=workspace] > section:not([hidden]) ';

/** Last resort for focus: the title of the visible space. */
export function focusTitle() {
  const title = ['[data-part=day] h1', visible + 'h1']
    .flatMap((titles) => [...document.querySelectorAll<HTMLElement>(titles)])
    .find((title) => title.getClientRects().length);
  if (title) title.tabIndex = -1;
  title?.focus();
}

/**
 * Remember what had the focus. The returned function hands it back once the
 * dialog is gone: to the opener, else to the one with its id, else to its row, else to
 * wherever the same pull request (`data-pull`) is listed by now, else to the title of the space.
 * Another dialog can open in the same update. Nothing behind it takes the focus:
 * it would keep it if that dialog closed before its own first focus, a frame later.
 */
export function holdFocus() {
  const active = document.activeElement;
  /** On macOS, WebKit gives the focus of a click on a button to what is around it. */
  const raw = active && active !== document.body && !active.contains(clicked) ? active : clicked;
  const opener = raw?.closest('button, summary, a, input, textarea, select, [tabindex]') ?? raw;
  const selection =
    opener instanceof HTMLTextAreaElement ||
    (opener instanceof HTMLInputElement && opener.selectionStart !== null)
      ? {
          value: opener.value,
          start: opener.selectionStart,
          end: opener.selectionEnd,
          direction: opener.selectionDirection ?? undefined,
        }
      : null;
  const desk = opener?.closest('[data-part=inline-decision], [data-action=decide]')?.closest('main');
  const top = desk && opener?.getBoundingClientRect().top;
  const row = opener?.closest('details')?.querySelector('summary');
  const pull = opener?.closest('[data-pull]')?.getAttribute('data-pull');
  // The opener can leave the page in the same update as the dialog.
  return () =>
    queueMicrotask(() => {
      const lost = !document.activeElement || document.activeElement === document.body;
      if (!lost || (!opener && !pull)) return;
      const moved = pull
        ? document.querySelectorAll(
            `${visible}:is(button[data-pull="${CSS.escape(pull)}"], [data-pull="${CSS.escape(pull)}"] :is(summary, button))`,
          )
        : [];
      /** Drawn again in another column, when the window changed size under the dialog. */
      const again = opener?.id ? document.getElementById(opener.id) : null;
      for (const el of [opener, again, row, ...moved])
        if (
          el instanceof HTMLElement &&
          el.isConnected &&
          el.getClientRects().length &&
          (!modalOpen() || el.closest(layers))
        ) {
          // A deferred answer can change the height above its opener. Restore once.
          if (el === opener && desk && top != null)
            desk.scrollTop += el.getBoundingClientRect().top - top;
          el.focus({ preventScroll: true });
          if (document.activeElement === el) {
            if (
              el === opener &&
              selection &&
              (el instanceof HTMLTextAreaElement || el instanceof HTMLInputElement) &&
              el.value === selection.value &&
              selection.start !== null &&
              selection.end !== null
            ) {
              try {
                el.setSelectionRange(selection.start, selection.end, selection.direction);
              } catch {
                // Input types without text selection ignore range restoration.
              }
            }
            return;
          }
        }
      if (!modalOpen()) focusTitle();
    });
}

/** Give the focus back when the calling dialog unmounts. The opener is read before anything moves. */
export function useReturnFocus() {
  const [restore] = useState(holdFocus);
  useLayoutEffect(() => restore, []);
}

/**
 * One way in for dialogs that replace each other: the focus goes back to what opened the
 * first one. The opener each of them saw can be gone with the previous one.
 */
export function ReturnFocus({ children }: { children: ReactNode }) {
  useReturnFocus();
  return children;
}
