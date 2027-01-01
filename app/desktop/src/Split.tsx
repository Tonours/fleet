import { useLayoutEffect, useRef, type ReactNode } from 'react';

/** The panes of the window: main conversation/PR sheets, full-window agent/list page, order sheet, and day/project/new-work/machine/chief pages. */
export function Split({ children }: { children: ReactNode }) {
  const root = useRef<HTMLDivElement>(null);
  /**
   * When the first column and its insets change together, WebKit keeps the old width of what stands in its pinned parts:
   * a question of 30 px in a column of 850. Insets that move alone are laid out well, so they move once more, unseen.
   */
  useLayoutEffect(() => {
    const first = root.current!.firstElementChild as HTMLElement;
    const page = first.querySelector('main');
    if (!page) return;
    const read = () => getComputedStyle(page).paddingLeft;
    let inset = read();
    const sizes = new ResizeObserver(() => {
      const now = read();
      if (now === inset) return;
      inset = now;
      first.style.setProperty('--inset', `calc(${now} + 1px)`);
      void first.offsetHeight;
      first.style.removeProperty('--inset');
    });
    sizes.observe(first);
    return () => sizes.disconnect();
  }, []);

  return (
    <div ref={root} data-part="split" className="relative grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)]">
      {children}
      <div id="side-pane" />
      <div id="order-pane" />
      <div id="day-pane" />
      <div id="back-shade" aria-hidden="true" />
    </div>
  );
}
