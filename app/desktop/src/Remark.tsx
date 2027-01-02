import { X } from 'lucide-react';
import { memo, useLayoutEffect, useRef } from 'react';
import { flushSync } from 'react-dom';
import { Button } from '#components/ui/button';
import { Field } from '#components/ui/textarea';
import { cn } from '#lib/utils';
import { isPoint, mostCharacters, numberOf, pointLabel, type Correction } from './correction';
import type { Desk } from './corrections';
import { composing } from './dialogue';
import { clearing, lineOf, showRemark } from './inView';
import { levels } from './level';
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
  const row = card.closest('li');
  if (!row) return takeAway(card, card.parentElement!, after(card, page), goes);
  const thing = row.dataset.row ? card : row.parentElement!.childElementCount > 1 ? row : row.closest('section')!;
  takeAway(thing, thing === card ? card.closest<HTMLElement>('.lines')! : thing.parentElement!, after(thing, page), goes, card.closest('pre')!);
}

/** What stands in a margin over the boxes, the words of the agent, and under them, the foot of the page. */
const around = (margin: HTMLElement) =>
  ['.order-notes > div:not([data-part=strut])', '.foot'].map((part) => margin.parentElement!.querySelector<HTMLElement>(part)).filter((el): el is HTMLElement => !!el);

/** Puts each box of a margin level with its line or pin, over the foot of the page and under the words at its top. */
export function setLevels(margin: HTMLElement) {
  if (!margin.getClientRects().length) return;
  const { top, height } = margin.getBoundingClientRect();
  const [words, foot] = around(margin);
  if (!words || !foot) return;
  const entries = [...margin.children]
    .flatMap((room) => {
      if (!(room instanceof HTMLElement)) return [];
      const card = room.firstElementChild as HTMLElement | null;
      const target = card && lineOf(card);
      if (!card || !target?.getClientRects().length) {
        room.style.display = 'none';
        return [];
      }
      room.style.display = '';
      const figure = card.firstElementChild as HTMLElement;
      const box = target.getBoundingClientRect();
      return [{ room, at: box.top + (box.height - figure.offsetHeight) / 2 - figure.offsetTop - top, end: box.bottom - top, height: card.offsetHeight }];
    })
    .sort((a, b) => a.at - b.at);
  const gap = 12;
  const covered = foot.offsetHeight + gap;
  levels(entries, words.getBoundingClientRect().bottom - top + gap, covered, gap, height - covered).forEach(({ from, room, raise }, i) => {
    const { style } = entries[i].room;
    style.top = `${from}px`;
    style.height = `${room}px`;
    style.setProperty('--over', `${covered + raise}px`);
  });
}

/** Keeps every remark portaled into `margin` (from lines or from result pictures) level with its target. */
export function watchLevels(margin: HTMLElement) {
  const place = () => setLevels(margin);
  const sizes = new ResizeObserver(place);
  const observeAll = () => {
    sizes.disconnect();
    for (const part of [margin, ...around(margin), ...margin.querySelectorAll('[data-part=remark]')]) sizes.observe(part);
    const sheet = margin.closest('.order-one')?.querySelector<HTMLElement>('.order-sheet');
    if (sheet) sizes.observe(sheet);
    place();
  };
  const changes = new MutationObserver(observeAll);
  changes.observe(margin, { childList: true });
  observeAll();
  return () => {
    sizes.disconnect();
    changes.disconnect();
  };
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
export const placeOf = (one: Correction) =>
  isPoint(one) ? pointLabel(one.point) : `${one.file}, ligne ${numberOf(one.line)}${one.line.now === undefined ? ' retirée' : ''}`;

/** Where the keyboard goes after Escape or withdrawal of a point correction: neighbor pin, picture, or section heading. */
function pointReturnTarget(card: HTMLElement, ownId: string, keepOwnPin: boolean): HTMLElement | undefined {
  const scroller = card.closest('.scroller');
  const result = scroller?.querySelector<HTMLElement>('[data-step=result]');
  const pins = result ? [...result.querySelectorAll<HTMLElement>('[data-part=pin]')] : [];
  const index = pins.findIndex((pin) => pin.dataset.pin === ownId);
  if (keepOwnPin && index >= 0) return pins[index];
  if (index >= 0) {
    const neighbor = pins[index + 1] ?? pins[index - 1];
    if (neighbor) return neighbor;
  } else if (pins.length > 0) {
    return pins[0];
  }
  const shot = result?.querySelector<HTMLElement>('.result-shot[tabindex]');
  if (shot) return shot;
  return (
    result?.querySelector<HTMLElement>('h2') ??
    card.closest<HTMLElement>('[data-part=agent-pull]')?.querySelector<HTMLElement>('h3') ??
    card.closest<HTMLElement>('article')?.querySelector<HTMLElement>('h1') ??
    undefined
  );
}

/**
 * A correction, under its line or picture, or in the margin where it is level with it. It is a field at rest too: a press puts the
 * caret where it falls, and nothing changes height when one leaves. It has no act: this device keeps each letter, and what
 * sends them all is at the foot of the page. On its way it can only be read, and once it has left it is no field any more.
 */
export const Remark = memo(function Remark({ desk, one, level, moved, onConfirm, action }: {
  desk: Desk;
  one: Correction;
  /** The `data-target` of its line or pin, in a margin. */
  level?: string;
  /** Shown when a later version moved a point correction from the commit or picture it was made on. */
  moved?: string;
  /** Confirms a moved point correction on the picture currently seen. */
  onConfirm?: () => void;
  /** Secondary note and action, e.g. to unframe an out-of-band point correction. */
  action?: { note: string; label: string; onClick: () => void };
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
      /** Behind another window it keeps the focus. Hidden as it goes from the margin to its line, it is not left: it takes the caret back there. */
      onBlur={({ target, relatedTarget }) => {
        if (target === document.activeElement || (!relatedTarget && !target.getClientRects().length)) return;
        afterPress(left);
      }}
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
          const target = isPoint(one)
            ? pointReturnTarget(card.current!, one.id, !!words.trim())
            : lineOf(card.current!);
          target?.focus({ preventScroll: true });
        }}
      />
      <Button
        variant="ghost"
        size="icon"
        className={cn('mt-1.75 mr-1.5 size-6 pointer-coarse:-mt-px pointer-coarse:mr-0', leaves && 'invisible')}
        aria-label={`Retirer la correction ${n}`}
        onClick={() => {
          const over = isPoint(one)
            ? pointReturnTarget(card.current!, one.id, false)
            : lineOf(card.current!);
          withdrawn(card.current!, () => desk.withdraw(one));
          over?.focus({ preventScroll: true });
        }}
      >
        <X aria-hidden className="size-3.5" />
      </Button>
      {moved && (
        <span data-part="moved">
          <span>{moved}</span>
          {onConfirm && !leaves && (
            <Button variant="link" className="border-0 p-0 text-[0.78125rem]/4.5 text-foreground" onClick={onConfirm}>
              Garder ici
            </Button>
          )}
        </span>
      )}
      {action && (
        <span data-part="moved" data-tone="muted">
          <span>{action.note}</span>
          <Button variant="link" className="border-0 p-0 text-[0.78125rem]/4.5 text-foreground" onClick={action.onClick}>
            {action.label}
          </Button>
        </span>
      )}
    </span>
  );
});
