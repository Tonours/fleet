import { useEffectEvent, useId, useLayoutEffect, useRef, type ComponentProps, type FocusEvent, type ReactNode, type RefObject } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button, type Wait } from '#components/ui/button';
import { covered } from './back';
import { behindModal } from './modal';
import type { useTraversal } from './traversal';
import { Leaving, WaitingLine } from './waiting-line';

/** An act on a line of facts: the line stays as high, a finger has its room around it, and its ring stands by its words. */
export const LineAct = (props: Omit<ComponentProps<typeof Button>, 'variant' | 'className'>) => (
  <Button
    variant="link"
    className="-my-0.75 min-h-6 border-0 p-0 text-[length:inherit] leading-[inherit] font-normal phone:-m-3.25 phone:min-h-11 phone:px-3.25 phone:-outline-offset-11"
    {...props}
  />
);

/** Why the last gesture changed nothing, beside what was pressed. */
export const Unchanged = ({ note }: { note: string | false | undefined }) => (
  <div role="status">
    {note && (
      <StatusLabel as="p" tone="warning" className="m-0">
        {note}
      </StatusLabel>
    )}
  </div>
);

/** For how long the last gesture has been read, on the line of what was pressed: nothing under it moves. */
export const Reads = ({ wait }: { wait: Wait | false | undefined }) => (
  <WaitingLine wait={wait || undefined} className="my-0 phone:order-none phone:basis-60" />
);

/** How much of a list shows, and the act that reads its next page. */
export const Rest = ({ shown, busy, wait, next }: { shown: string; busy: boolean; wait: Wait | false | undefined; next: () => unknown }) => (
  <div className="flex flex-wrap items-center gap-x-4 gap-y-2 py-2">
    <span className="fact">{shown}</span>
    <Button variant="outline" aria-disabled={busy} during="Lecture…" onClick={next}>
      Afficher la suite
    </Button>
    <Reads wait={wait} />
  </div>
);

/** What both lists of the page of a machine are given. */
export interface ListProps {
  /** The daemon run and the link it is read through, or null while the link is down or without the capability. */
  connection: string | null;
  /** This Fleet can read it. */
  offered: boolean;
  /** A gesture of the owner led to the page. */
  asks: boolean;
  /** It led to this very list. */
  led: boolean;
  /** The first reading of the list over it, for the one under it: that one shows after, so that nothing pushes it. */
  turn: RefObject<Promise<void> | undefined>;
  /** Back to the owner's queue, when it led here. It reads a new first page. */
  openQueue?: () => void;
}

/**
 * A private list on the page of a machine: what its last reading says, how old it is, then its rows. Who is led to it
 * finds its name as close to the top as the page allows, even as the list above grows, until they move. When a list
 * ends and the focused row leaves, the act that reads it again takes focus.
 */
export function ListSection({ title, part, words, reading, wait, can, first, unchanged, led, says, facts, openQueue, detail, children }: {
  title: string;
  part: string;
  words: Record<'reads' | 'none' | 'again' | 'during', string>;
  reading: Pick<ReturnType<typeof useTraversal>, 'list' | 'end' | 'lost' | 'busy' | 'body' | 'back'>;
  /** It is read, for the first time or again. */
  wait: Wait | false | undefined;
  /** It can be read again. */
  can: boolean;
  first: () => unknown;
  /** Why reading it again changed nothing. */
  unchanged: string | false | undefined;
  led: boolean;
  /** What the reading says, as sentences. */
  says: ReactNode;
  /** How much was read, and when. */
  facts?: string;
  openQueue?: () => void;
  /** The detail of a row, which takes the place of the list. */
  detail?: ReactNode;
  children: ReactNode;
}) {
  const { list, end, lost, busy, body, back } = reading;
  const names = useId();
  const name = useRef<HTMLHeadingElement>(null);
  const focused = useRef<Element>(null);
  useLayoutEffect(() => {
    if (!focused.current || focused.current.isConnected) return;
    focused.current = null;
    if (document.activeElement === document.body) name.current?.parentElement?.querySelector<HTMLElement>('[data-part=reload]')?.focus({ preventScroll: true });
  });
  useLayoutEffect(() => {
    const [title, page, lists] = [name.current, name.current?.closest('.scroller'), name.current?.closest('[data-part=works]')];
    if (!led || !title || !page || !lists) return;
    const under = () => title.parentElement!.getBoundingClientRect().top - page.getBoundingClientRect().top;
    let was: { read: number; place: number } | undefined;
    const grows = new ResizeObserver(() => {
      const moved = was && was.read !== page.scrollTop && was.place !== under();
      if (moved || document.activeElement !== title) return grows.disconnect();
      page.scrollTop += under();
      was = { read: page.scrollTop, place: under() };
    });
    grows.observe(lists);
    return () => grows.disconnect();
  }, []);
  /** The detail stands in the place of the list: Escape gives it back first, wherever the keyboard is on the page. */
  const leave = useEffectEvent((e: KeyboardEvent) => {
    if (e.key !== 'Escape' || behindModal(e) || covered() || !(e.target instanceof Element) || name.current?.closest('[inert]')) return;
    if (e.target.closest('input, textarea, select, details[open], [data-part=priority]')) return;
    e.preventDefault();
    back();
  });
  useLayoutEffect(() => {
    if (!detail) return;
    document.addEventListener('keydown', leave, true);
    return () => document.removeEventListener('keydown', leave, true);
  }, [!detail]);
  return (
    <section aria-labelledby={names} data-part={part} onFocus={({ target }: FocusEvent) => void (focused.current = target)}>
      <h2 ref={name} id={names} tabIndex={-1} className="self-start">
        {title}
      </h2>
      <div ref={body} className="min-w-0">
        {detail}
        <div hidden={!!detail}>
          <div className="grid gap-1.5 py-2">
            <div role="status" className="grid gap-1 text-muted-foreground *:m-0">
              {list ? (
                says
              ) : busy ? (
                <p>
                  <Leaving wait={wait || undefined}>{words.reads}</Leaving>
                </p>
              ) : end && !lost ? (
                <StatusLabel as="p" tone="warning">
                  {end}
                </StatusLabel>
              ) : (
                <p>{end ?? (!can && words.none)}</p>
              )}
            </div>
            <div className="fact flex min-h-4.5 flex-wrap gap-x-4">
              {facts && <span>{facts}</span>}
              {can && (list || end) && (
                <LineAct data-part="reload" aria-disabled={busy} during={words.during} onClick={first}>
                  {words.again}
                </LineAct>
              )}
              {openQueue && <LineAct onClick={openQueue}>Retour aux demandes</LineAct>}
              <Reads wait={list && wait} />
            </div>
          </div>
          <Unchanged note={unchanged} />
          {children}
        </div>
      </div>
    </section>
  );
}
