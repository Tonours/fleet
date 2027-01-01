import { Maximize2, Minimize2 } from 'lucide-react';
import { useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject, type TouchEvent } from 'react';
import { flushSync } from 'react-dom';
import { Button } from '#components/ui/button';
import { useBack } from './back';
import { composing } from './dialogue';
import { heed } from './drag';
import { showLine } from './growth';
import { inView, isPinned } from './inView';
import { moving } from './motion';
import { host } from './phone';
import { endOf } from './writing';

/** A shorter message shows whole in its small box. */
const long = /^[^]{151}|\n[^]*\n/u;
/** A finger that goes less far has not chosen, in pixels. */
const chosen = 24;

/** A phone held sideways has too few lines to give: the talk keeps its room there. */
const sideways = '(width >= 40rem) and (height < 25rem)';

/** What the owner answers: the last words of the other one. */
interface Answered {
  who: string;
  when: string;
  body: string;
}

/**
 * A long message takes all the room of its column, up to what stays at its top, and gives it back. The foot that holds
 * it keeps its height on the page, so nothing moves behind it: what is in it goes over its top edge (`style.css`). The
 * words stay where they are, and so does the line that one writes. `answers` is read once it is large.
 */
export function useLarger(field: RefObject<HTMLTextAreaElement | null>, text: string, answers: () => Answered | undefined, reset: boolean) {
  /** How high its foot was, once it is large. */
  const [low, set] = useState(0);
  const large = low > 0;
  /** Near the start, expanding can bring the first line into view and lose the original offset. */
  const place = useRef<{ top: number; at: number; width: number; value: string }>(undefined);
  /** Whether the hidden scroller was at its end when expanding, so closing returns to its new end. */
  const pageAtEnd = useRef(false);
  /** What has left leaves a small box. Who deletes all of it goes on in the large one. */
  useLayoutEffect(() => {
    if (reset) set(0);
  }, [reset]);

  function turn(on: boolean) {
    if (on === large) return;
    const el = field.current!;
    const foot = el.closest<HTMLElement>('.foot')!;
    const page = foot.closest<HTMLElement>('.scroller')!;
    const box = el.closest<HTMLElement>('.composer-box')!;
    const top = box.getBoundingClientRect().top;
    const { scrollTop, selectionStart, selectionEnd, selectionDirection, clientWidth, value } = el;
    const caret = selectionDirection === 'backward' ? selectionStart : selectionEnd;
    const end = scrollTop + el.clientHeight;
    if (on) {
      place.current = { top: scrollTop, at: caret, width: clientWidth, value };
      pageAtEnd.current = page.scrollHeight - page.clientHeight - page.scrollTop <= 2;
    }
    const before = place.current;
    flushSync(() => set(on ? foot.offsetHeight : 0));
    if (!on && before && before.value === value && before.at === caret && before.width === el.clientWidth) {
      el.scrollTop = before.top;
      return;
    }
    el.scrollTop = end - el.clientHeight;
    if (!on) return showLine(el);
    const timed = moving();
    if (!timed || !box.hasAttribute('data-larger')) return;
    const time = timed('settle', 'out');
    const up = top - box.getBoundingClientRect().top;
    foot.animate([{ clipPath: 'inset(0)' }, { clipPath: `inset(calc(-1 * ${foot.style.getPropertyValue('--climb')}) 0 0)` }], time);
    /** The border travels with the cut. What it covers stays in sight until the edge reaches it. */
    const edge = (at: number) => ({ clipPath: `inset(${at - 1}px -1px -1px round var(--radius-card))` });
    box.animate([edge(up), edge(0)], time);
    box.querySelector('[data-part=rising-edge]')?.animate([
      { translate: `0 ${up}px`, visibility: 'visible' },
      { translate: '0 0', visibility: 'visible' },
    ], time);
    const opening = foot.closest('.scroller')?.querySelector('[data-part=opening]');
    if (opening && isPinned(opening))
      for (const part of opening.querySelectorAll(':scope > :not([data-part=head])'))
        part.animate([{ visibility: 'visible' }, { visibility: 'visible' }], time);
  }
  useBack(large, () => turn(false));

  useLayoutEffect(() => {
    if (!low) return;
    const el = field.current!;
    const foot = el.closest<HTMLElement>('.foot')!;
    const page = foot.closest<HTMLElement>('.scroller')!;
    /** Under the day the transcript is hidden, so it cannot tell the grid the height of the foot. */
    const split = foot.matches('[data-part=composer]') ? foot.closest<HTMLElement>('[data-part=split]') : null;
    split?.style.setProperty('--large-foot', `${low}px`);
    /** Told by them, not looked for by the style of the page: each new page of the window would then restyle all of it. */
    foot.toggleAttribute('data-raised', true);
    page.toggleAttribute('data-covered', true);
    const head = [...page.querySelectorAll('[data-part=head], .order-who')].find((one) => one.getClientRects().length);
    let [high, tall] = [0, 0];
    const measure = () => {
      if (!foot.offsetHeight || matchMedia(sideways).matches) return set(0);
      const stays = head && getComputedStyle(head).position !== 'static' ? head.getBoundingClientRect().bottom : 0;
      const view = page.getBoundingClientRect();
      const top = Math.max(stays, view.top);
      foot.style.height = `${Math.min(low, Math.max(0, view.bottom - top))}px`;
      foot.style.setProperty('--climb', `${foot.getBoundingClientRect().top - top}px`);
      /** What takes room takes it from the first lines that show. In another window the one that is written shows too. */
      if (el.clientHeight < high) el.scrollTop += high - el.clientHeight;
      if (tall && innerHeight !== tall) showLine(el);
      [high, tall] = [el.clientHeight, innerHeight];
    };
    const isSheetBeside = () =>
      page.matches('[data-part=sheet]') && matchMedia('(min-width: 56.25rem), (min-width: 40rem) and (max-height: 35rem)').matches;
    let lockedTop = page.scrollTop;
    let atEnd = pageAtEnd.current;
    /** Keeps the hidden page still even on engines without `scrollbar-gutter` or programmatic focus scroll. */
    const holdScroll = () => {
      if (isSheetBeside()) {
        lockedTop = page.scrollTop;
        atEnd = page.scrollHeight - page.clientHeight - page.scrollTop <= 2;
        return;
      }
      if (page.scrollTop !== lockedTop) page.scrollTop = lockedTop;
    };
    /** What it covers cannot have the focus unseen. */
    const leaves = ({ target }: FocusEvent) => {
      if (!(target instanceof HTMLElement) || foot.contains(target)) return;
      if (!page.contains(target) && !(split && target.closest('#day-pane'))) return;
      const covered = !isSheetBeside();
      const jumped = covered && page.scrollTop !== lockedTop;
      if (jumped) page.scrollTop = lockedTop;
      const [part, own] = [target, foot].map((one) => one.getBoundingClientRect());
      if (jumped || (part.left < own.right && part.right > own.left && !inView(target))) {
        flushSync(() => set(0));
        target.scrollIntoView({ block: 'nearest' });
      }
    };
    measure();
    const sizes = new ResizeObserver(measure);
    for (const one of [el, foot, page, head]) if (one) sizes.observe(one);
    page.addEventListener('scroll', holdScroll, { passive: true });
    document.addEventListener('focusin', leaves);
    return () => {
      split?.style.removeProperty('--large-foot');
      place.current = undefined;
      pageAtEnd.current = false;
      sizes.disconnect();
      page.removeEventListener('scroll', holdScroll);
      document.removeEventListener('focusin', leaves);
      foot.removeAttribute('data-raised');
      page.removeAttribute('data-covered');
      foot.style.height = '';
      foot.style.removeProperty('--climb');
      if (atEnd && !isSheetBeside()) page.scrollTop = page.scrollHeight - page.clientHeight;
    };
  }, [low]);

  const said = large ? answers() : undefined;
  const body = said?.body;
  const excerpt = useMemo(() => body && endOf(body), [body]);
  const offered = long.test(text);
  const grip = useRef<HTMLSpanElement>(null);
  return {
    sent: () => set(0),
    /** For the box. */
    box: {
      'data-larger': large || undefined,
      /** A tap on the first line still reaches its letter. Only a drag that starts on the grip takes the finger. */
      onTouchStart({ touches }: TouchEvent) {
        if (touches.length !== 1 || !grip.current) return;
        const { clientX: x, clientY: y } = touches[0];
        const { left, top, right, bottom } = grip.current.getBoundingClientRect();
        if (x < left || x >= right || y < top || y >= bottom) return;
        let way = 0;
        heed(touches[0], (e) => {
          if (e.type === 'touchcancel' || !field.current) return;
          if (way < -chosen) turn(true);
          else if (way > chosen && large) turn(false);
          else if (way > chosen) field.current.blur();
        }, ({ clientX, clientY }, e) => {
          if (e.cancelable) e.preventDefault();
          way = Math.abs(clientY - y) > Math.abs(clientX - x) ? clientY - y : 0;
        }, false);
      },
      onKeyDown(e: KeyboardEvent) {
        if (!large || e.key !== 'Escape' || composing(e.nativeEvent) || !e.currentTarget.contains(e.target as Node)) return;
        e.preventDefault();
        e.stopPropagation();
        turn(false);
        if (document.activeElement === document.body) field.current?.focus({ preventScroll: true });
      },
    },
    /** Over the words: the grip of a phone, and the end of what one answers. */
    top: (
      <>
        {large && <span aria-hidden data-part="rising-edge" />}
        {(large || offered) && (
          <span
            aria-hidden
            data-part="grip"
            className="absolute inset-x-0 top-0 z-1 mx-auto hidden h-5 w-18 pointer-events-none after:absolute after:inset-x-4.5 after:top-1 after:h-1 after:rounded-full after:bg-rest upright:block"
            ref={grip}
          />
        )}
        {said && excerpt && (
          <div aria-hidden data-part="answers" className="border-b border-border px-2.75 pt-2.5 pb-2 text-xs/4.5 phone:px-3.5 [@media(height<25rem)]:hidden">
            <b className="mr-2 font-medium">{said.who}</b>
            <time className="text-xs">{said.when}</time>
            <div className="flex max-h-[2lh] flex-col justify-end overflow-hidden">
              <span>{excerpt}</span>
            </div>
          </div>
        )}
      </>
    ),
    /** Among the acts under the words. */
    act: (large || offered) && (
      <Button
        variant="ghost"
        size="icon"
        className="phone:size-11 [@media(height<25rem)]:hidden"
        aria-label={large ? 'Réduire le champ' : 'Agrandir le champ'}
        title={large ? 'Réduire (Échap)' : 'Agrandir'}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => {
          turn(!large);
          /** A phone keeps its keyboard as it was: it would take the room that one asks for. */
          if (!host) field.current?.focus({ preventScroll: true });
        }}
      >
        {large ? <Minimize2 aria-hidden className="size-4" /> : <Maximize2 aria-hidden className="size-4" />}
      </Button>
    ),
  };
}
