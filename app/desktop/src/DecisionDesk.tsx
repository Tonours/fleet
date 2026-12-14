import { missionTitle, questionLabel, statusText, watchdog } from './Titles';
import { ChevronDown, ChevronLeft, ChevronRight, Clock3, PanelLeft, PanelRight } from 'lucide-react';
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { Button } from '#components/ui/button';
import { dateLabel, type Question } from './board';
import type { Mission } from './desktop';

const project = (q: Question) => q.project || q.asker;
const reason = {
  deadline: 'La réponse est liée à une échéance.',
  blocked: 'Un agent attend ta réponse pour continuer.',
  escalated: 'Un agent demande ton avis.',
};

function Projects({
  items,
  more,
  selected,
  select,
  hide,
  hidden,
  at,
  toggle,
}: {
  items: Question[];
  more: number;
  selected: Question;
  select: (item: Question) => void;
  hide: () => void;
  toggle: React.RefObject<HTMLButtonElement | null>;
  hidden: boolean;
  at: string;
}) {
  const [closed, fold] = useState(new Set<string>());
  const groups = new Map<string, Question[]>();
  for (const q of items) {
    const name = project(q);
    if (!groups.has(name)) groups.set(name, []);
    groups.get(name)!.push(q);
  }
  const list = useRef<HTMLDivElement>(null);
  const position = useRef(0);
  useLayoutEffect(() => {
    if (!hidden && list.current) list.current.scrollTop = position.current;
  }, [hidden]);
  return (
    <section
      aria-label="Décisions par projet"
      hidden={hidden}
      data-part="projects"
      className="shrink-0 border-border bg-surface-subtle min-[64rem]:w-[clamp(290px,22vw,380px)] min-[64rem]:border-r"
    >
      <div className="flex min-h-14 items-center justify-between gap-2 px-5">
        <strong className="text-base tracking-tight">
          À décider{' '}
          <span className="ml-1 font-normal text-muted-foreground tabular-nums">
            {items.length}{more > 0 && ` sur ${items.length + more}`}
          </span>
        </strong>
        <Button
          ref={hidden ? undefined : toggle}
          variant="ghost"
          size="icon"
          aria-label="Masquer la liste"
          onClick={hide}
        >
          <PanelLeft className="size-4" />
        </Button>
      </div>
      <div
        ref={list}
        onScroll={(e) => {
          position.current = e.currentTarget.scrollTop;
        }}
        className="max-h-[40dvh] overflow-y-auto px-3 pb-5 min-[64rem]:max-h-[calc(100dvh-11rem)]"
      >
        {[...groups].map(([name, rows]) => {
          const open = !closed.has(name);
          return (
            <div key={name} className="mb-4">
              <Button
                variant="ghost"
                aria-expanded={open}
                className="min-h-9 w-full justify-start gap-2 text-left text-sm font-semibold text-foreground"
                onClick={() => {
                  const next = new Set(closed);
                  if (open) next.add(name);
                  else next.delete(name);
                  fold(next);
                }}
              >
                <ChevronDown
                  className={'size-3.5 shrink-0 text-muted-foreground' + (open ? '' : ' -rotate-90')}
                />
                <span className="min-w-0 wrap-anywhere">{missionTitle(name)}</span>
                <span className="ml-auto text-xs font-normal text-muted-foreground tabular-nums">
                  {rows.length}
                </span>
              </Button>
              {open &&
                rows.map((q) => (
                  <Button
                    key={q.id ?? q.text}
                    variant="ghost"
                    data-item
                    aria-current={q === selected ? 'true' : undefined}
                    className="min-h-10 w-full justify-start py-2 pl-8 text-left text-sm/5 font-normal text-foreground aria-[current=true]:bg-surface-strong aria-[current=true]:font-semibold"
                    onClick={() => select(q)}
                    title={q.text}
                  >
                    <span className="line-clamp-2 min-w-0 flex-1 text-wrap wrap-anywhere">{questionLabel(q.text)}</span>
                    {q.deadline != null && (
                      <time className="flex items-center gap-1">
                        <Clock3 className="size-3.5" />
                        {dateLabel(q.deadline, at)}
                      </time>
                    )}
                  </Button>
                ))}
            </div>
          );
        })}
      </div>
    </section>
  );
}

export function DecisionDesk({
  items,
  more,
  selected,
  select,
  mission,
  at,
  children,
  summary,
  interactive,
  editing,
}: {
  items: Question[];
  more: number;
  selected: Question;
  select: (q: Question) => void;
  mission?: Mission;
  at: string;
  children: ReactNode;
  summary?: ReactNode;
  interactive: boolean;
  editing: boolean;
}) {
  const [hidden, hide] = useState(() => !matchMedia('(min-width: 64rem)').matches);
  const toggle = useRef<HTMLButtonElement>(null);
  const previousHidden = useRef(hidden);
  useLayoutEffect(() => {
    if (previousHidden.current !== hidden) toggle.current?.focus({ preventScroll: true });
    previousHidden.current = hidden;
  }, [hidden]);
  const index = items.indexOf(selected);
  const label = project(selected);
  const name = mission?.name === label ? mission.members[0]?.slug : mission?.name;
  return (
    <section
      data-anchor
      data-part="priority"
      data-interactive={interactive}
      className="decision-desk border-b border-border min-[64rem]:flex"
    >
      <Projects
        items={items}
        more={more}
        selected={selected}
        select={select}
        at={at}
        hidden={hidden}
        toggle={toggle}
        hide={() => hide(true)}
      />
      <div
        data-part="decision-detail"
        data-target={'question:' + selected.id}
        className="flex min-w-0 flex-1 flex-col min-[64rem]:px-[clamp(1rem,3.1vw,4rem)] pb-5"
      >
        <div className="flex min-h-14 [@media(min-height:821px)]:min-h-[4.25rem] flex-wrap items-center gap-2 py-2 text-[0.8125rem] text-muted-foreground">
          {hidden && (
            <Button
              ref={toggle}
              variant="ghost"
              size="icon"
              aria-label="Afficher la liste"
              onClick={() => hide(false)}
            >
              <PanelLeft className="size-4" />
            </Button>
          )}
          <span>{label}</span>
          {name && (
            <>
              <ChevronRight className="size-3" />
              <span className="text-foreground">{missionTitle(name)}</span>
            </>
          )}
          <div className="ml-auto flex items-center gap-1 tabular-nums">
            <Button
              variant="ghost"
              size="icon"
              aria-label="Décision précédente"
              disabled={!index}
              onClick={() => select(items[index - 1])}
            >
              <ChevronLeft className="size-4" />
            </Button>
            {index + 1} / {items.length}
            {more > 0 && ` affichées sur ${items.length + more}`}
            <Button
              variant="ghost"
              size="icon"
              aria-label="Décision suivante"
              disabled={index === items.length - 1}
              onClick={() => select(items[index + 1])}
            >
              <ChevronRight className="size-4" />
            </Button>
          </div>
        </div>
        <div className="mx-auto w-full max-w-[calc(65rem-6.2vw)] flex-1 pt-[3.8dvh] pb-10 min-[109.375rem]:pt-[5dvh] [@media(max-height:820px)]:pt-2">
          {!editing && selected.priorityReason && !(selected.priorityReason === 'escalated' && watchdog(selected.text)) && (
            <p className="mb-3 text-[0.9375rem]/6">
              {reason[selected.priorityReason]}{' '}
              {selected.deadline != null && <>Échéance · {dateLabel(selected.deadline, at)}</>}
            </p>
          )}
          {children}
        </div>
        {selected.createdAt && (
          <div className="flex items-center gap-2 border-t border-border pt-3 text-muted-foreground">
            <Clock3 className="size-3.5" />
            <time dateTime={selected.createdAt}>Demandé le {dateLabel(selected.createdAt)}</time>
          </div>
        )}
      </div>
      {(mission || summary) && (
        <aside
          aria-label={mission ? "Mission" : "Depuis ta dernière lecture"}
          className="shrink-0 border-border min-[64rem]:px-[clamp(1rem,2vw,2.5rem)] pb-6 max-[64rem]:border-t min-[64rem]:w-[clamp(260px,21vw,370px)] min-[64rem]:border-l"
        >
          <div className="flex min-h-14 items-center gap-2 text-[0.8125rem] text-muted-foreground">
            <PanelRight className="size-4" />
            {mission ? 'Mission' : 'Depuis ta dernière lecture'}
          </div>
          {mission && (
            <>
              <h2 className="mt-3 mb-1 text-[1.1875rem]/6 font-semibold tracking-tight text-foreground">
                {missionTitle(name || label)}
              </h2>
              {mission.members.every((m) => (m.note || m.fact) !== mission.fact) && (
                <p className="text-sm">{statusText(mission.fact)}</p>
              )}
              {mission.members.map((member) => (
                <div key={member.id} className="mt-5 border-t border-border pt-4">
                  <strong>{member.pane?.agent || missionTitle(member.slug)}</strong>
                  <p className="text-sm">{member.note || statusText(member.fact)}</p>
                </div>
              ))}
            </>
          )}
          {summary && <div className="mt-6 border-t border-border pt-3">{summary}</div>}
        </aside>
      )}
    </section>
  );
}
