import { X } from 'lucide-react';
import { memo, useLayoutEffect, useRef } from 'react';
import { flushSync } from 'react-dom';
import { Button } from '#components/ui/button';
import { Field } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { mostCharacters, numberOf, type Correction } from './correction';
import type { Desk } from './corrections';
import { composing } from './dialogue';
import { clearing, lineOf, showRemark } from './inView';
import { after, takeAway } from './motion';
import { limited } from './writing';

/** Whether a finger or a button of the mouse is down. */
let down = false;
const how = { capture: true, passive: true };
for (const act of ['pointerdown', 'pointerup', 'pointercancel'] as const) addEventListener(act, ({ buttons }) => void (down = buttons > 0), how);

/** Once the press that is under way has done what it does: a page that moves before would take its line from under it. */
function afterPress(act: () => void) {
  if (!down) return void setTimeout(act);
  const over = new AbortController();
  const ends = () => {
    over.abort();
    setTimeout(act);
  };
  for (const end of ['pointerup', 'pointercancel']) addEventListener(end, ends, { ...how, signal: over.signal });
}

/** A box that leaves over what shows of the page does not move it. */
function taken(card: HTMLElement, act: () => void) {
  const page = card.closest<HTMLElement>('.scroller')!;
  const over = card.getBoundingClientRect().bottom <= page.getBoundingClientRect().top;
  const { scrollHeight } = page;
  flushSync(act);
  if (over) page.scrollTop -= scrollHeight - page.scrollHeight;
}

/**
 * A box that its owner withdraws fades where it stood, then what is around it closes the space: in the margin the others are
 * level with their lines again. Over the files it goes with the line that is told with it.
 */
function withdrawn(card: HTMLElement, act: () => void) {
  const page = card.closest<HTMLElement>('.scroller')!;
  const levels = card.closest<HTMLElement>('[data-part=levels]');
  const goes = () => taken(card, act);
  if (levels) return takeAway(card, levels.parentElement!, [...levels.querySelectorAll<HTMLElement>('[data-part=remark]')].filter((one) => one !== card), goes);
  const row = card.closest('li')!;
  const thing = row.dataset.row ? card : row.parentElement!.childElementCount > 1 ? row : row.closest('section')!;
  takeAway(thing, thing === card ? card.closest<HTMLElement>('.lines')! : thing.parentElement!, after(thing, page), goes, card.closest('pre')!);
}

/** Boxes change height over what one reads, once they have left: the first line that shows does not move for it. */
export function inPlace(act: () => void) {
  const held = [...document.querySelectorAll<HTMLElement>('[data-part=agent-pull]')].flatMap((section) => {
    if (!section.getClientRects().length) return [];
    const page = section.closest<HTMLElement>('.scroller')!;
    let first = document.elementFromPoint(section.getBoundingClientRect().left + 1, clearing(page).top + 1)?.closest('[data-line], [data-part=remark]');
    while (first?.matches('[data-part=remark]')) first = first.nextElementSibling;
    return first ? [{ page, first, top: first.getBoundingClientRect().top }] : [];
  });
  flushSync(act);
  for (const { page, first, top } of held) if (first.isConnected) page.scrollTop += first.getBoundingClientRect().top - top;
}

/** To write in a box: the caret is back where it was, and the box shows whole with its line. */
export function writeIn(card: HTMLElement) {
  card.querySelector('textarea')!.focus({ preventScroll: true });
  showRemark(card);
}

/** The number of a correction, on its line, on its box and where it is sent. */
export const Figure = ({ n }: { n: number }) => (
  <span aria-hidden data-part="figure">
    {n}
  </span>
);

/** Where a correction is, in words. */
export const placeOf = ({ file, line }: Correction) => `${file}, ligne ${numberOf(line)}${line.now === undefined ? ' retirée' : ''}`;

/**
 * A correction, under its line, or in the margin where it is level with it. It is a field at rest too: a press puts the
 * caret where it falls, and nothing changes height when one leaves. It has no act: this device keeps each letter, and what
 * sends them all is at the foot of the page. On its way it can only be read, and once it has left it is no field any more.
 */
export const Remark = memo(function Remark({ desk, one, level }: {
  desk: Desk;
  one: Correction;
  /** The `data-target` of its line, in a margin. */
  level?: string;
}) {
  const words = desk.useWords(one.id);
  const leaves = desk.useLeaves(one.id);
  const card = useRef<HTMLSpanElement>(null);
  const { id, n, sent } = one;
  const place = { 'data-remark': id, ...(level ? { 'data-level': level } : { 'data-target': 'remark:' + id }) };
  /** From under its line to the margin, or back, it keeps the caret and shows whole: the page has turned while one writes. */
  useLayoutEffect(() => {
    if (desk.open.get()?.id !== id || document.activeElement !== document.body) return;
    card.current!.querySelector('textarea')?.focus({ preventScroll: true });
    queueMicrotask(() => card.current && showRemark(card.current));
  }, []);
  /** Its field has left under the keyboard, which goes on from its line. */
  useLayoutEffect(() => {
    if (!sent || desk.open.get()?.id !== id) return;
    desk.open.set(undefined);
    if (document.activeElement === document.body) lineOf(card.current!)?.focus({ preventScroll: true });
  }, [sent]);
  if (sent)
    return (
      <span ref={card} data-part="remark" {...place} data-sent>
        <Figure n={n} />
        <span data-part="words">
          <span className="sr-only">
            Correction {n}, {placeOf(one)} :{' '}
          </span>
          <span className="whitespace-pre-wrap">{words.trim()}</span>
          <span data-part="told">Envoyée à l’agent</span>
        </span>
      </span>
    );
  const left = () => {
    const box = card.current;
    if (!box) desk.leave(one);
    else if (!box.contains(document.activeElement)) taken(box, () => desk.leave(one));
  };
  return (
    <span
      ref={card}
      data-part="remark"
      {...place}
      onMouseDown={(e) => {
        if ((e.target as Element).closest('textarea, button')) return;
        e.preventDefault();
        card.current!.querySelector('textarea')!.focus({ preventScroll: true });
      }}
      onFocus={() => desk.open.set(one)}
      /** Behind another window it keeps the focus. */
      onBlur={({ target }) => target !== document.activeElement && afterPress(left)}
    >
      <Figure n={n} />
      <Field
        rows={2}
        value={words}
        readOnly={leaves}
        onBlur={(e) => { e.currentTarget.scrollTop = 0; }}
        limit={limited(words, { characters: mostCharacters })}
        aria-label={`Correction ${n}, ${placeOf(one)}`}
        placeholder="Ce qu’il faut changer ici…"
        onChange={(e) => desk.write(one, e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== 'Escape' || composing(e.nativeEvent)) return;
          e.preventDefault();
          lineOf(card.current!)?.focus({ preventScroll: true });
        }}
      />
      <Button
        variant="ghost"
        size="icon"
        className={cn('mt-1.75 mr-1.5 size-6 pointer-coarse:-mt-px pointer-coarse:mr-0', leaves && 'invisible')}
        aria-label={`Retirer la correction ${n}`}
        onClick={() => {
          const over = lineOf(card.current!);
          withdrawn(card.current!, () => desk.withdraw(one));
          over?.focus({ preventScroll: true });
        }}
      >
        <X aria-hidden className="size-3.5" />
      </Button>
    </span>
  );
});
