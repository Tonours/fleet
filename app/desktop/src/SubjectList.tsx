import { Fragment, useId, useLayoutEffect, useRef, type FocusEvent, type ReactNode } from 'react';
import { Dot } from '#components/dot';
import { cn } from '#lib/utils';
import { useStill } from './still';
import { exactSubjectKey } from './agents';
import { beside, titles, type Group, type Kind, type Row } from './subjects';

export const tones = { wait: 'attention', fail: 'destructive', quiet: 'warning', work: 'muted', done: 'success', rest: 'muted', other: 'muted' } as const;

function Line({ row, kind, current, open }: { row: Row; kind?: Kind; current: boolean; open: (row: Row) => void }) {
  const { id, name, whole, does, agent, request } = row;
  const line = 'block w-full px-(--inset) py-2 text-left text-base phone:py-2.5';
  /** Under the words of the title, after its dot. The bar of a window of one page has none. */
  const text = (
    <span className={cn('line-clamp-2 text-pretty text-muted-foreground', kind ? 'pl-5' : 'min-[75rem]:pl-5')}>
      <span className={cn('mr-1 text-foreground', (agent || request) && 'font-medium')}>{name}</span>{' '}
      <span className="text-sm">{beside(does, kind)}</span>
    </span>
  );
  if (!agent && !request) return <div title={whole} className={line}>{text}</div>;
  return (
    <button
      type="button"
      data-item
      data-subject={agent ? exactSubjectKey(agent) : request?.thread}
      title={whole}
      aria-current={current || undefined}
      onClick={(e) => {
        e.currentTarget.focus({ preventScroll: true });
        open(row);
      }}
      className={cn(line, 'cursor-pointer -outline-offset-2 hover:bg-accent aria-[current=true]:bg-accent')}
    >
      {text}
    </button>
  );
}

/** « Tous les sujets », or what a number counts. */
export function SubjectList({
  groups,
  beside: current,
  hidden,
  notice,
  open,
  more,
  children,
}: {
  groups: readonly Group[];
  /** The subject that shows beside the list. */
  beside?: string;
  hidden: boolean;
  /** What makes it late or partial. */
  notice?: ReactNode;
  open: (row: Row) => void;
  /** The way to a longer list. */
  more?: ReactNode;
  /** What an empty list says. */
  children: ReactNode;
}) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  useStill(box, true);
  /** The row that has the focus. It can move to another group, or behind the page that it opened. */
  const held = useRef<string>(undefined);
  useLayoutEffect(() => {
    const { activeElement: active } = document;
    if (hidden || !held.current || (active !== document.body && active?.getClientRects().length)) return;
    const row = box.current!.querySelector<HTMLElement>(`[data-target="${CSS.escape(held.current)}"] button`);
    row?.focus({ preventScroll: true });
    row?.scrollIntoView({ block: 'nearest' });
  });
  /** The page over it closes, and gives the focus back to a row. In a lower window this one can be out of view. */
  useLayoutEffect(() => {
    if (!hidden) queueMicrotask(() => box.current?.querySelector('button:focus')?.scrollIntoView({ block: 'nearest' }));
  }, [hidden]);
  return (
    <div
      ref={box}
      data-part="subjects"
      onFocus={(e: FocusEvent) => {
        held.current = e.target.closest<HTMLElement>('[data-target]')?.dataset.target;
      }}
      onBlur={(e: FocusEvent) => {
        if (e.target.getClientRects().length) held.current = undefined;
      }}
      className="scroller min-h-0 flex-1 overscroll-contain [overflow-anchor:none]"
    >
      <div className="py-3">
        {notice}
        {groups.map(({ kind, rows }, at) => (
          <Fragment key={kind ?? 'counted'}>
            {kind && (
              <h3
                id={id + kind}
                className={cn('m-0 flex items-center gap-3 px-(--inset) pb-1 text-sm/6 font-medium text-muted-foreground', at > 0 ? 'mt-3 border-t pt-4' : 'pt-3')}
              >
                <Dot tone={tones[kind]} />
                {titles[kind]}
              </h3>
            )}
            <ul aria-labelledby={kind && id + kind} className={cn('m-0 list-none p-0', !kind && 'pt-1 phone:pt-0.5')}>
              {rows.map((row) => {
                const key = row.agent ? exactSubjectKey(row.agent) : row.id;
                return (
                  <li key={key} data-target={key}>
                    <Line row={row} kind={kind} current={!!row.agent && key === current} open={open} />
                  </li>
                );
              })}
            </ul>
          </Fragment>
        ))}
        {!groups.length && <div className="grid justify-items-start gap-2 px-(--inset) py-3">{children}</div>}
        {more && <div className="px-(--inset) pt-1 *:-ml-3">{more}</div>}
      </div>
    </div>
  );
}
