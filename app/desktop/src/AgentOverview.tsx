import { AgentRow } from '#components/agent-row';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import type { ReactNode } from 'react';
import type { ObservedAgent, ObservedRoster } from './agents';

/** The third column of Fleet. A narrower window has no room for it, the menu opens the list. */
export function AgentOverview({
  roster,
  onInspect,
  onOpenList,
  onCheckBlockages,
  children,
}: {
  roster: ObservedRoster;
  onInspect: (item: ObservedAgent) => void;
  onOpenList: () => void;
  onCheckBlockages?: () => void;
  /** What happened since the owner left, above the list. */
  children?: ReactNode;
}) {
  return (
    <aside
      data-part="agent-overview"
      aria-label="Agents"
      className="flex h-full min-w-0 flex-col wrap-anywhere"
    >
      <div data-part="head" className="gutter">
        <h2 className="min-w-0 truncate">
          {roster.stale ? 'Activités · dernier relevé' : 'Activités observées'}
        </h2>
        <span className="text-sm text-muted-foreground tabular-nums">{roster.items.length}</span>
        <Button variant="ghost" className="-mr-3 ml-auto shrink-0" onClick={onOpenList}>
          Toute la liste
        </Button>
      </div>
      <div className="scroller min-h-0 flex-1 overscroll-contain pt-3 pb-6 [overflow-anchor:none]">
        <div className="px-(--inset)">{children}</div>
        <div className="grid gap-1 px-(--inset) py-3">
          {roster.stale ? (
            <StatusLabel as="p" tone="warning" className="m-0">
              {`Dernier relevé · ${roster.timeLabel} (${roster.offline ? 'hors ligne' : 'en pause'})`}
            </StatusLabel>
          ) : (
            <p className="m-0 tabular-nums">Relevé de {roster.timeLabel}</p>
          )}
          {roster.partial && (
            <StatusLabel as="p" tone="warning" className="m-0">
              Relevé partiel
            </StatusLabel>
          )}
        </div>
        {roster.items.length > 0 ? (
          <ul className="m-0 list-none divide-y divide-border p-0 [&>li]:px-(--inset)">
            {roster.items.map((item) => (
              <AgentRow key={item.key} item={item} compact onInspect={onInspect} />
            ))}
          </ul>
        ) : (
          <div className="grid justify-items-start gap-2 px-(--inset)">
            <p className="m-0">{roster.emptyNotice}</p>
            {onCheckBlockages && (
              <Button variant="outline" onClick={onCheckBlockages}>
                Voir les agents bloqués
              </Button>
            )}
          </div>
        )}
      </div>
    </aside>
  );
}
