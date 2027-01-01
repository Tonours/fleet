import { ChevronLeft } from 'lucide-react';
import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from 'react';
import { Button } from '#components/ui/button';
import { behindModal, holdFocus } from '../modal';

/** The owner has just opened a page. */
export interface Arrival {
  /** Gives the focus back to what opened it. Without it, the page reads what had the focus. */
  back?: () => void;
  /** What had the focus there when the owner left. It takes it again, if it still shows. */
  to?: HTMLElement;
  /** To write there: its field takes the focus when it is alive. */
  writes?: boolean;
  /** Its title or its field has had the focus. */
  met?: boolean;
}

/** What a page gets from its place in the window. */
export interface Place {
  /** The agent/list space shows. Other spaces hide the page, keeping its place and draft. */
  shown: boolean;
  /** Another page is over it. */
  hidden: boolean;
  /** Changes each time that the owner opens it. */
  arrival?: Arrival;
  /** Closes this page and returns to where it was opened from. */
  close?: () => void;
  /** Peeks passively behind a back gesture. */
  peek?: boolean;
  /** Identifies this page element for back-gesture layering. */
  pageKey?: string;
}

/** From a title, the keys that read on move the page under it. */
function scrolls({ key, shiftKey, currentTarget }: KeyboardEvent<HTMLElement>) {
  const box = currentTarget.closest('aside')!.querySelector<HTMLElement>('.scroller');
  if (!box) return false;
  const view = box.clientHeight - 40;
  const steps: Record<string, number> = {
    PageUp: -view,
    PageDown: view,
    ' ': shiftKey ? -view : view,
    Home: -box.scrollHeight,
    End: box.scrollHeight,
  };
  if (!steps[key]) return false;
  box.scrollTop += steps[key];
  return true;
}

/**
 * A page beside the conversation: its head, then what it holds. In a window of one page it covers the conversation, not
 * the bar.
 */
export function Page({
  shown,
  hidden,
  arrival,
  close,
  peek,
  pageKey,
  label,
  title,
  whole,
  dot,
  state,
  tools,
  list,
  heading,
  enter,
  onEnter,
  onKeyDown,
  children,
}: Place & {
  /** What a screen reader calls it. */
  label: string;
  title: string;
  /** The whole name, for the tooltip. */
  whole?: string;
  dot?: ReactNode;
  state?: string;
  tools?: ReactNode;
  list?: boolean;
  heading: RefObject<HTMLHeadingElement | null>;
  /** Puts the focus in its field. False when it has none that is alive. */
  enter?: () => boolean;
  /** What Enter does on its title. */
  onEnter?: () => void;
  onKeyDown?: (e: KeyboardEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  const pane = useRef<HTMLElement>(null);
  const [met, meet] = useState<Arrival>();
  /** A closing search hands the focus back in a microtask: the opener is read after it. */
  useLayoutEffect(() => {
    if (!arrival || arrival.met) return;
    let current = true;
    queueMicrotask(() => {
      if (!current) return;
      arrival.met = true;
      arrival.back ??= holdFocus();
      arrival.to?.focus({ preventScroll: true });
      /** One that is hidden or off by now does not take it. */
      const took = !!arrival.to && document.activeElement === arrival.to;
      if (!took && !(arrival.writes && enter?.())) heading.current?.focus({ preventScroll: true });
      meet(arrival);
    });
    return () => {
      current = false;
    };
  }, [arrival, heading]);
  const covers = shown && !hidden;
  useLayoutEffect(() => {
    if (!covers) return;
    let left: Element | null = null;
    queueMicrotask(() => {
      if (pane.current?.contains(document.activeElement)) return;
      left = document.activeElement;
      heading.current?.focus({ preventScroll: true });
    });
    return () =>
      queueMicrotask(() => {
        if (left instanceof HTMLElement && document.activeElement === heading.current) left.focus({ preventScroll: true });
      });
  }, [covers, heading]);

  return (
    <aside
      ref={pane}
      hidden={hidden}
      inert={peek || undefined}
      data-page-key={pageKey}
      data-list={list || undefined}
      data-settled={(covers && (!arrival || arrival.met || met === arrival)) || undefined}
      aria-label={label}
      onKeyDown={(e) => !behindModal(e.nativeEvent) && onKeyDown?.(e)}
      className="appear group/page flex min-h-0 min-w-0 flex-col bg-background wrap-anywhere text-foreground [container-type:size]"
    >
      <div data-part="head" className="gutter">
        {close && (
          <Button
            variant="ghost"
            size="icon"
            className="-ml-2.5 phone:size-11 min-[45rem]:-ml-10"
            aria-label="Retour"
            title="Retour (Échap)"
            onClick={close}
          >
            <ChevronLeft aria-hidden className="size-4" />
          </Button>
        )}
        {dot}
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 phone:flex-col phone:items-start">
          <h2
            ref={heading}
            tabIndex={-1}
            title={whole}
            onKeyDown={(e) => {
              if (e.key === 'Enter' && onEnter) onEnter();
              else if (!scrolls(e)) return;
              e.preventDefault();
            }}
            className="max-w-full truncate font-semibold outline-none"
          >
            {title}
          </h2>
          {state && (
            <p title={state} className="m-0 max-w-full truncate">
              {state}
            </p>
          )}
        </div>
        {tools && <div className="-mr-3 flex shrink-0 items-center">{tools}</div>}
      </div>
      {children}
    </aside>
  );
}
