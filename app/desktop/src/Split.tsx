import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import { saved } from './kept';
import { useMedia } from './media';

/** Where each column but the last one ends, as parts of the window. Nothing while the owner moved none. */
type Ends = readonly number[] | undefined;

/** Two and three columns are two layouts, and each one keeps its own widths. What cannot be read is as if nobody moved it. */
const widths = (name: string, usual: readonly number[]) => ({
  usual,
  ...saved<Ends>(
    name,
    (text) => {
      const ends = text?.split(' ').map(Number);
      return ends?.length === usual.length && ends.every((end) => end > 0 && end < 1) ? ends : undefined;
    },
    (ends) => ends?.map((end) => end.toFixed(4)).join(' ') ?? null,
  ),
});
/** The usual ones are the ones of `style.css`, which also keeps 24 rem for each column. */
const two = widths('fleet:columns-2', [5 / 11]);
const three = widths('fleet:columns-3', [5 / 15, 11 / 15]);

/** The columns of Fleet with the lines between them, that the owner drags. Another space has one column. */
export function Split({ columns, children }: { columns: boolean; children: ReactNode }) {
  const root = useRef<HTMLDivElement>(null);
  const wide = useMedia('(min-width: 75rem)') && columns;
  const following = useMedia('(min-width: 137.5rem)');
  const store = following ? three : two;
  const chosen = store.use();
  /** The line that the pointer holds: where the columns ended, how far from the line it was taken, and where it is now. */
  const held = useRef<{ from: readonly number[]; grip: number; ends: Ends }>(null);
  /** What shows meanwhile. It is kept once the line is let go. */
  const [live, setLive] = useState<Ends>();
  const ends = live ?? chosen;
  // A line that leaves under the pointer never hears that it was let go.
  useEffect(() => {
    held.current = null;
    setLive(undefined);
  }, [wide, following]);

  /** Where the columns end now, in pixels. A small window can hold them away from what is kept. */
  function measure() {
    let end = 0;
    return getComputedStyle(root.current!).gridTemplateColumns.split(' ').map((size) => (end += parseFloat(size)));
  }
  /** Says where the lines are, not what is kept. */
  function tell() {
    const at = measure();
    for (const line of root.current!.querySelectorAll<HTMLElement>(':scope > [data-line]'))
      line.ariaValueNow = String(Math.round((at[Number(line.dataset.line)] / at.at(-1)!) * 100));
  }
  useLayoutEffect(tell);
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
  function moved(from: readonly number[], line: number, to: number): Ends {
    const width = from.at(-1)!;
    const room = 24 * parseFloat(getComputedStyle(document.documentElement).fontSize);
    /** A hidden second column is not in the way. */
    const before = line && from[line - 1] < from[line] ? from[line - 1] : 0;
    const at = Math.max(before + room, Math.min(to, from[line + 1] - room));
    // Against a limit nothing moves, and the other line keeps the place it had: both wait for a larger window.
    if (Math.abs(at - from[line]) < 0.5) return chosen;
    return store.usual.map((usual, i) => (i === line ? at / width : (chosen?.[i] ?? usual)));
  }

  const edge = (line: number, label: string) => (
    <div
      key={line}
      data-part="edge"
      data-line={line}
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      onFocus={tell}
      title="Glisser pour régler, double-cliquer pour revenir à la largeur habituelle"
      tabIndex={0}
      style={{ gridArea: `1 / ${line + 2}` }}
      // On the right of the line: the scroll bar of the column before is on its left.
      className="z-20 w-2 cursor-col-resize touch-none justify-self-start select-none -outline-offset-2 hover:shadow-[inset_2px_0_var(--edge)] active:shadow-[inset_2px_0_var(--foreground)]"
      // The focus stays in the field where the owner writes.
      onMouseDown={(e) => e.preventDefault()}
      onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
        if (e.button) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        const from = measure();
        held.current = { from, grip: e.clientX - from[line], ends: chosen };
      }}
      onPointerMove={(e) => {
        if (!held.current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        held.current.ends = moved(held.current.from, line, e.clientX - held.current.grip);
        setLive(held.current.ends);
      }}
      onLostPointerCapture={() => {
        if (held.current && held.current.ends !== chosen) store.set(held.current.ends);
        held.current = null;
        setLive(undefined);
      }}
      onDoubleClick={() => store.set(undefined)}
      onKeyDown={(e: KeyboardEvent) => {
        if (e.ctrlKey || e.metaKey || e.altKey) return;
        const by = { ArrowLeft: -24, ArrowRight: 24 }[e.key];
        if (by) {
          const from = measure();
          store.set(moved(from, line, from[line] + by));
        } else if (e.key === 'Enter') store.set(undefined);
        else return;
        e.preventDefault();
        e.stopPropagation();
      }}
    />
  );

  return (
    <div
      ref={root}
      data-part="split"
      data-columns={columns ? '' : undefined}
      style={ends && wide ? ({ '--first': ends[0], '--second': ends[1] } as CSSProperties) : undefined}
      className="relative grid min-h-0 flex-1 grid-rows-[minmax(0,1fr)]"
    >
      {children}
      {wide && edge(0, 'Largeur de la première colonne')}
      <div id="side-pane" />
      {wide && following && edge(1, 'Largeur de la troisième colonne')}
      <div id="list-pane" />
      <div id="factory-pane" />
      <div id="day-pane" />
      <div id="back-shade" aria-hidden="true" />
    </div>
  );
}
