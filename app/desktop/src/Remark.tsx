import { X } from 'lucide-react';
import { memo, useRef } from 'react';
import { flushSync } from 'react-dom';
import { Button } from '#components/ui/button';
import { Field } from '#components/ui/textarea';
import { mostCharacters, numberOf, type Correction } from './correction';
import type { Desk } from './corrections';
import { composing } from './dialogue';
import { lineOf, showRemark } from './inView';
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

/**
 * A correction, under its line. It is a field at rest too: a press puts the caret where it falls, and nothing changes
 * height when one leaves. It has no act: this device keeps each letter, and what sends them all is at the foot of the page.
 */
export const Remark = memo(function Remark({ desk, one }: { desk: Desk; one: Correction }) {
  const words = desk.useWords(one.id);
  const card = useRef<HTMLSpanElement>(null);
  const { n, file, line } = one;
  const left = () => {
    const box = card.current;
    if (!box) desk.leave(one);
    else if (!box.contains(document.activeElement)) taken(box, () => desk.leave(one));
  };
  return (
    <span
      ref={card}
      data-part="remark"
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
        limit={limited(words, { characters: mostCharacters })}
        aria-label={`Correction ${n}, ${file}, ligne ${numberOf(line)}${line.now === undefined ? ' retirée' : ''}`}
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
        className="mt-1.75 mr-1.5 size-6 pointer-coarse:-mt-px pointer-coarse:mr-0"
        aria-label={`Retirer la correction ${n}`}
        onClick={() => {
          const over = lineOf(card.current!);
          taken(card.current!, () => desk.withdraw(one));
          over?.focus({ preventScroll: true });
        }}
      >
        <X aria-hidden className="size-3.5" />
      </Button>
    </span>
  );
});
