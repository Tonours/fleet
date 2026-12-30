/** What Fleet runs on: null on a computer. A phone reads Fleet through the computer that it is paired with. */
export type Status = { paired: false } | { paired: true; name: string } | null;

/** The computer that this phone is paired with, known before the app is drawn. Undefined on a computer. */
export let host: string | undefined;

export function pairWith(name?: string) {
  host = name;
}

/** Anything else is a failure. A phone is never taken for a computer. */
export function statusOf(reply: unknown): Status {
  if (reply === null) return null;
  const { paired, name } = Object(reply) as { paired?: unknown; name?: unknown };
  if (paired === false) return { paired };
  if (paired === true && typeof name === 'string' && name) return { paired, name };
  throw 'invalid';
}

/** A phone that is put away reads nothing: `onReturn` starts again. */
export const away = () => !!host && document.hidden;

/**
 * The keyboard leaves half of the screen to the app. The field being written in stays in what is left, and so does
 * the button that sends it, when there is room for both. By the second frame the page has found its own place.
 */
export function keepFieldInView() {
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      const field = document.activeElement;
      if (!field?.matches('input, textarea')) return;
      const around = field.closest('.composer-box, [data-part=ask-decision], [role=dialog], [role=alertdialog], form');
      for (const part of [around?.querySelector('[data-variant=default]'), field]) part?.scrollIntoView({ block: 'nearest' });
    }),
  );
}

/**
 * The focus goes on from a button that leaves to the field beside it. On a phone that would open the keyboard over
 * what the owner reads: they touch the field when they want to write.
 */
export function onToField(field: HTMLElement | null) {
  if (!host) field?.focus({ preventScroll: true });
}

/**
 * Calls when the owner comes back to Fleet on their phone, or the phone to its network. What was being read by then
 * can wait for its deadline on a link that is gone. On a computer nothing calls.
 */
export function onReturn(back: () => void) {
  if (!host) return;
  const returned = () => {
    if (!document.hidden) back();
  };
  document.addEventListener('visibilitychange', returned);
  window.addEventListener('online', returned);
  return () => {
    document.removeEventListener('visibilitychange', returned);
    window.removeEventListener('online', returned);
  };
}
