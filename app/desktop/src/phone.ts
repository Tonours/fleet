import { invoke } from '@tauri-apps/api/core';
import { reveal, showRemark } from './inView.ts';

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
 * The button that does what a field is written for: the first one after it that is filled, or that sends its form, in its
 * box, its card or its dialog, or the first one under a question, filled once it has its answer. One above it answers
 * something else, and a correction has none: one act sends them all.
 */
export const actOf = (field: Element) =>
  [
    ...(field
      .closest('.composer-box, [data-part=remark], [data-part=ask-decision], [role=dialog], [role=alertdialog], form, article')
      ?.querySelectorAll<HTMLElement>('[data-variant=default], [type=submit], [role=alertdialog] [data-variant=destructive], [data-part=ask-decision] .acts button') ?? []),
  ].find((act) => field.compareDocumentPosition(act) & Node.DOCUMENT_POSITION_FOLLOWING);

/**
 * The keyboard leaves half of the screen to the app. The field being written in stays in what is left, and so does
 * the button that sends it, when there is room for both: under an answer, over as many rows as its buttons take. An
 * answer ends with its row.
 */
export function showField() {
  const field = document.activeElement;
  if (!(field instanceof HTMLElement && field.matches('input, textarea'))) return;
  const card = field.closest<HTMLElement>('[data-part=remark]');
  if (card) return showRemark(card);
  const act = actOf(field);
  const acts = act?.closest<HTMLElement>('.acts');
  const end = (part: Element) => part.getBoundingClientRect().bottom;
  if (acts) field.style.scrollMarginBottom = `${acts.offsetHeight + 4 + end(field.closest('.choice-row') ?? field) - end(field)}px`;
  act?.scrollIntoView({ block: 'nearest' });
  reveal(field);
}

/** By the second frame the page has found its own place. */
export const keepFieldInView = () => void requestAnimationFrame(() => requestAnimationFrame(showField));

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

/** The two vibrations of the phone, and nowhere else: a long press that took, and an answer that Fleet received. */
export type Vibration = 'long_press' | 'confirm';

/**
 * Asks the Android shell for one of the two vibrations. On a computer, in a browser, or on an older app without the
 * command, nothing happens and nothing goes to the log.
 */
export function vibrate(kind: Vibration) {
  if (!host || typeof window === 'undefined') return;
  const internals = (window as { __TAURI_INTERNALS__?: { invoke?: unknown } }).__TAURI_INTERNALS__;
  if (typeof internals?.invoke !== 'function') return;
  try {
    void Promise.resolve(invoke('phone_vibrate', { kind })).catch(() => {});
  } catch {}
}
