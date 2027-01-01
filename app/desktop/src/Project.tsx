import { ChevronLeft } from 'lucide-react';
import { useRef, useState, type ReactNode, type Ref } from 'react';
import { Button, useFalls } from '#components/ui/button';
import { useHand, useMoves, useRows, useStill } from './Day';
import { composing } from './dialogue';
import type { Member } from './desktop';
import type { OrderRow } from './factory';
import { flowOf, stateOf } from './flow';
import { ProjectLearnt, type StudyProps } from './ProjectLearnt';
import { ProjectSteps } from './ProjectSteps';
import { Ring } from './Ring';

interface Props extends Omit<StudyProps, 'study'> {
  study?: StudyProps['study'];
  open: OrderRow[];
  closed: OrderRow[];
  heading?: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  back: () => void;
  backLabel?: string;
  more?: () => void;
  by: (row: OrderRow) => string;
  member: (row: OrderRow) => Member | undefined;
  children: ReactNode;
}

function Works({ rows, by, member, offline, opens }: Pick<Props, 'by' | 'member' | 'offline' | 'opens'> & { rows: OrderRow[] }) {
  const falls = useFalls(rows.map(({ id }) => id).join());
  return (
    <ul className="project-works" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
      {rows.map((row) => {
        const { word, mark } = stateOf(row, by(row), member(row));
        return (
          <li key={row.id} data-work={row.id}>
            <Button data-item variant="ghost" size="row" className="items-start" onClick={opens(row.id)}>
              <Ring at={flowOf(row).at} tone={offline && mark === 'running' ? 'resting' : mark} className="h-lh" />
              <span className="min-w-0">
                <span className="block truncate font-medium" title={row.title ?? undefined}>
                  {row.title || row.slug}
                </span>
                <span className="fact block">{word}</span>
              </span>
            </Button>
          </li>
        );
      })}
    </ul>
  );
}

export function Project({ open, closed, heading, strip, back, backLabel = 'Aujourd’hui', more, by, member, children, study, ...props }: Props) {
  const { project, scope, offline, opens } = props;
  const page = useRef<HTMLElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLElement>(null);
  const ghosts = useRef<HTMLDivElement>(null);
  const under = useRef<HTMLDivElement>(null);
  const walk = useRows(page);
  const hand = useHand(project);
  const writing = useHand(project);
  const [waiting, hold] = useState(false);
  const ids = open.map(({ id }) => id);
  const [last, keep] = useState(ids);
  if (!hand.on && last.join() !== ids.join()) keep(ids);
  const rows = hand.on ? [...last.flatMap((id) => open.find((row) => row.id === id) ?? []), ...open.filter(({ id }) => !last.includes(id))] : open;
  useStill(hand.on, page, over, list);
  useStill(writing.on || waiting, page, list, under);
  useMoves(list, ghosts, new Set(ids));
  const setHeading = (el: HTMLHeadingElement | null) => {
    title.current = el;
    if (typeof heading === 'function') heading(el);
    else if (heading) heading.current = el;
  };
  const studyOnly = !project;
  return (
    <article
      data-part="project"
      data-sheet-page=""
      aria-label={studyOnly ? 'Analyse des traces' : `Projet ${project}`}
      ref={page}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      onFocus={walk.onFocus}
      onKeyDown={(e) => {
        walk.onKeyDown(e);
        if (e.key === 'Escape' && !e.defaultPrevented && !composing(e.nativeEvent) && e.currentTarget.contains(e.target as Node)) {
          e.preventDefault();
          back();
        }
      }}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over}>
        <header className="flex items-start justify-between gap-4 pb-4">
          <div>
            <p className="fact">{studyOnly ? 'Amélioration continue' : 'Projet'}</p>
            <h1 ref={setHeading} tabIndex={-1} className="mt-1 mb-0 text-2xl font-semibold tracking-tight outline-none phone:text-[1.375rem]">
              {studyOnly ? 'Analyse des traces' : project}
            </h1>
          </div>
          <Button variant="ghost" onClick={back}>
            <ChevronLeft className="size-4" />
            {backLabel}
          </Button>
        </header>
        {children}
      </div>
      {studyOnly ? (
        study && <div className="pt-2">{<ProjectLearnt {...props} project="" study={study} hold={hold} />}</div>
      ) : (
        <>
          <section ref={list} className="project-section relative" {...hand.list}>
            <h2>En cours</h2>
            {rows.length ? <Works {...{ rows, by, member, offline, opens }} /> : <p className="m-0 text-muted-foreground">Aucun travail en cours</p>}
            <div inert ref={ghosts} className="pointer-events-none absolute inset-0" />
          </section>
          <div ref={under} {...writing.list}>
            <ProjectSteps {...{ project, scope, offline }}>{study && <ProjectLearnt {...props} study={study} hold={hold} />}</ProjectSteps>
            <section className="project-section">
              <h2>Finis</h2>
              <div>
                {closed.length ? (
                  <Works rows={closed} {...{ by, member, offline, opens }} />
                ) : (
                  <p className="m-0 text-muted-foreground">Aucun travail fini dans cette liste</p>
                )}
                {more && (
                  <Button variant="ghost" onClick={more}>
                    Tous les travaux finis
                  </Button>
                )}
              </div>
            </section>
          </div>
        </>
      )}
    </article>
  );
}
