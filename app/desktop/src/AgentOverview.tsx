import { ChevronDown, Users } from 'lucide-react';
import { useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { observedAgents, type ObservedAgent } from './agents';
import type { Target } from './board';
import type { Reading } from './desktop';
import { AgentRow } from '#components/agent-row';

export function AgentOverview({
  board,
  offline,
  target,
  connection,
  onInspect,
  onOpenList,
  onCheckBlockages,
}: {
  board: Reading;
  offline: boolean;
  target: Target;
  connection: string | null;
  onInspect: (item: ObservedAgent) => void;
  onOpenList: () => void;
  onCheckBlockages?: () => void;
}) {
  const [expanded, setExpanded] = useState(true);
  const [all, setAll] = useState(false);
  const roster = observedAgents(board, { offline, target, connection });
  const rows = all ? roster.items : roster.items.slice(0, 5);

  return (
    <div className="sticky top-5 z-10 hidden h-0 min-[94rem]:block">
      <aside
        data-part="agent-overview"
        aria-label="Agents"
        className="absolute right-[calc(50%-50vw+1.5rem)] w-[min(19rem,calc(50vw-29rem))] overflow-hidden rounded-2xl bg-surface-subtle text-sm shadow-(--lift)"
      >
        <button
          type="button"
          className="flex w-full cursor-pointer items-center gap-2 px-4 py-3 hover:bg-secondary focus-visible:-outline-offset-2"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          <Users aria-hidden className="size-4 text-muted-foreground" />
          <span className="font-semibold">
            {roster.stale ? 'Activités · dernier relevé' : 'Activités observées'}
          </span>
          <span
            className="text-xs text-muted-foreground tabular-nums"
            title={`${roster.items.length} activité${roster.items.length > 1 ? 's' : ''} observée${roster.items.length > 1 ? 's' : ''}`}
          >
            {roster.items.length}
          </span>
          <ChevronDown
            aria-hidden
            className={
              'ml-auto size-4 text-muted-foreground motion-safe:transition-transform motion-safe:duration-150' +
              (expanded ? '' : ' -rotate-90')
            }
          />
        </button>
        {expanded && (
          <div className="max-h-[min(64dvh,38rem,calc(100dvh-12rem))] overflow-y-auto overscroll-contain border-t px-4">
            <div className="grid gap-1 pt-2.5 pb-1">
              {roster.stale ? (
                <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                  {roster.offline
                    ? `Dernier relevé · ${roster.timeLabel} (hors ligne)`
                    : `Dernier relevé · ${roster.timeLabel} (en pause)`}
                </StatusLabel>
              ) : (
                <p className="m-0 text-xs/5 text-muted-foreground tabular-nums">
                  Relevé de {roster.timeLabel}
                </p>
              )}
              {roster.partial && (
                <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                  Relevé partiel
                </StatusLabel>
              )}
            </div>

            {!rows.length && (
              <p className="my-3 text-sm/5 text-muted-foreground">{roster.emptyNotice}</p>
            )}

            <ul className="m-0 list-none divide-y divide-border p-0">
              {rows.map((item) => (
                <AgentRow key={item.key} item={item} compact onInspect={onInspect} />
              ))}
            </ul>

            {rows.length === 0 && onCheckBlockages ? (
              <button type="button" className="mb-3 cursor-pointer text-sm underline underline-offset-4" onClick={onCheckBlockages}>
                Voir les agents bloqués
              </button>
            ) : (
              <div className="flex flex-wrap items-center justify-between gap-2 border-t py-2.5">
                {roster.items.length > 5 && (
                  <button
                    type="button"
                    aria-expanded={all}
                    onClick={() => setAll(!all)}
                    className="cursor-pointer rounded-sm text-left text-xs font-medium text-muted-foreground hover:text-foreground focus-visible:-outline-offset-2"
                  >
                    {all
                      ? 'Réduire la liste'
                      : roster.items.length - 5 === 1
                        ? 'Voir 1 autre'
                        : `Voir les ${roster.items.length - 5} autres`}
                  </button>
                )}
                <button
                  type="button"
                  onClick={onOpenList}
                  className="ml-auto cursor-pointer rounded-sm text-right text-xs font-medium text-muted-foreground hover:text-foreground focus-visible:-outline-offset-2"
                >
                  Toute la liste
                </button>
              </div>
            )}
          </div>
        )}
      </aside>
    </div>
  );
}
