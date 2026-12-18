import { useRef, useState } from 'react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import {
  blockedThreadLabel,
  needsActivityCheck,
  observedAgents,
  revalidateAgentRef,
  type AgentExactRef,
  type ObservedAgent,
  type ObservedRoster,
} from './agents';
import { dateLabel, type Target } from './board';
import type { Reading, Scope } from './desktop';
import { AgentDialogue, type AgentLatest } from './AgentDialogue';
import { AgentRow } from '#components/agent-row';
import { References, WebLink } from './WebLink';

const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

const excerpt = (text: string) => text.replace(/[*_`#>]+/g, '').replace(/\s+/g, ' ').trim();

/** What the thread is doing right now, from the observed reading and the stream only. */
function Now({ item, roster, when, latest }: {
  item: ObservedAgent;
  roster: ObservedRoster;
  when: (ms: number) => string;
  latest?: AgentLatest;
}) {
  const said = latest && excerpt(latest.body);
  const phase = item.phaseLabel && `Phase annoncée · ${item.phaseLabel}`;
  const facts = [
    item.tool && <span key="tool">Dernier outil · {item.tool}{item.toolAt != null && <span className="text-muted-foreground tabular-nums"> · {when(item.toolAt)}</span>}</span>,
    item.waitingSummary && <span key="wait">Attente · <References text={item.waitingSummary} repo={item.pull?.repo} /></span>,
    item.nextStep && item.nextStep !== item.waitingSummary &&
      <span key="next">Prochaine étape · <References text={item.nextStep} repo={item.pull?.repo} /></span>,
  ].filter(Boolean);
  return (
    <section aria-label="Maintenant" className="grid gap-1 rounded-xl border px-3 py-2">
      <div className="flex flex-wrap items-baseline gap-x-2 text-sm/5">
        <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
          {roster.stale ? `Au dernier relevé · ${roster.timeLabel}` : 'Maintenant'}
        </h3>
        <StatusLabel tone={item.tone} className="font-medium">
          {phase && item.phaseLabel === item.statusLabel ? phase : item.statusLabel}
        </StatusLabel>
        {phase && item.phaseLabel !== item.statusLabel && <span className="text-foreground">· {phase}</span>}
      </div>
      {roster.staleNotice && (
        <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
          {roster.staleNotice}
        </StatusLabel>
      )}
      {roster.partialNotice && <p className="m-0 text-sm/5 text-muted-foreground">{roster.partialNotice}</p>}
      {item.stalled && (
        <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
          Sans activité récente observée dans le terminal.
        </StatusLabel>
      )}
      {facts.length > 0 && <p className="m-0 flex flex-wrap gap-x-4 text-sm/5 text-foreground">{facts}</p>}
      {latest && said && (
        <p className="m-0 truncate text-sm/5 text-muted-foreground" title={said}>
          Dernier message · <span className="tabular-nums">{when(latest.time)}</span> ·{' '}
          <span className="text-foreground">{said}</span>
        </p>
      )}
    </section>
  );
}

export function AgentDetailDialog({
  scope,
  connection,
  exactRef,
  initialName,
  invalid = false,
  openList,
  close,
}: {
  scope: Scope;
  connection: string | null;
  exactRef: AgentExactRef;
  initialName: string;
  invalid?: boolean;
  openList: () => void;
  close: () => void;
}) {
  const { board, target, disabled: offline } = scope;
  const ctx = { offline, target, connection };
  const item = invalid ? null : revalidateAgentRef(board, exactRef, ctx);
  const roster = observedAgents(board, ctx);
  const when = (ms: number | string) => dateLabel(ms, board.at);
  const heading = item?.name ?? initialName;
  const declared = !!item && (!!item.phaseLabel || !!item.nextStep || !!item.correction || item.dependencies.length > 0);
  const labels = item ? [item.missionTitle, item.slugTitle && item.slugTitle !== item.missionTitle ? item.slugTitle : null]
    .filter(Boolean).join(' · ') : '';
  const empty = item ? [
    !declared && 'Aucune phase déclarée dans ce relevé',
    !item.verifiedResult && 'Aucune réussite vérifiée pour ce fil dans ce relevé',
  ].filter(Boolean).join(' · ') : '';
  const states = item ? [
    item.terminalStateLabel !== item.statusLabel && item.terminalStateLabel,
    item.threadStateLabel !== item.statusLabel && item.threadStateLabel,
  ].filter(Boolean).join(' · ') : '';

  return (
    <Dialog
      label={`Discussion · ${heading}`}
      close={close}
      className={item ? "w-[min(94vw,74rem)]" : "w-[min(94vw,42rem)]"}
      header={
        <>
          <h2 className="m-0 text-base/6 font-semibold text-foreground">
            {heading}
            {item?.project && <span className="font-normal text-muted-foreground"> · {item.project}</span>}
          </h2>
          <p className="m-0 text-xs/5 text-muted-foreground tabular-nums">
            {[
              item?.discriminator,
              item?.sourceLabel ?? 'Mission',
              roster.stale ? `Dernier relevé de ${roster.timeLabel}` : `Relevé de ${roster.timeLabel}`,
            ]
              .filter(Boolean)
              .join(' · ')}
          </p>
        </>
      }
      footer={
        <Button variant="outline" onClick={openList}>
          Activités observées
        </Button>
      }
    >
      {!item ? (
        <div className="grid gap-3">
          <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
            Cette activité a changé ou ne figure plus dans le dernier relevé. Aucune autre session n’a été substituée.
          </StatusLabel>
          <p className="m-0 text-sm/5 text-muted-foreground">
            Ouvre la liste datée des activités observées pour vérifier l’état courant.
          </p>
        </div>
      ) : (
        <div className="-mt-3 grid items-start gap-4 @min-[49rem]:grid-cols-[minmax(0,5fr)_minmax(0,3fr)]">
          {exactRef.privateRoot && board.desktop.agentDialogue && !roster.stale ? (
            <AgentDialogue scope={scope} contact={{
              target: { thread: exactRef.memberId, generation: exactRef.generation, root: exactRef.privateRoot },
              name: heading, mission: item.missionTitle || heading,
            }} summary={latest => <Now item={item} roster={roster} when={when} latest={latest} />} />
          ) : (
            <div className="grid gap-2">
              <Now item={item} roster={roster} when={when} />
              <p className="m-0 rounded-xl border p-4 text-sm/5 text-muted-foreground">
                {roster.stale ? 'Discussion suspendue jusqu’à la reprise de la connexion et du suivi.' : 'Discussion indisponible pour ce fil sur cet hôte.'}
              </p>
            </div>
          )}
          <div className="grid gap-2.5">
            <section className="grid gap-1 rounded-xl bg-surface-subtle px-3 py-2.5">
              <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">État du terminal</h3>
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <StatusLabel
                  tone={item.tone}
                  className="text-sm/5 font-medium"
                >
                  {item.statusLabel}
                </StatusLabel>
                {item.harness && <span className="text-xs/5 text-muted-foreground">{item.harness}</span>}
              </div>
              {states && <p className="m-0 text-sm/5 text-foreground">{states}</p>}
              {item.stalled && (
                <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                  Sans activité récente observée dans le terminal.
                </StatusLabel>
              )}
              {item.tool && (
                <p className="m-0 text-xs/5 text-muted-foreground">
                  Dernier outil observé · {item.tool}
                  {item.toolAt != null ? ` (${when(item.toolAt)})` : ''}
                </p>
              )}
            </section>

            {declared && (
              <section className="grid gap-1 rounded-xl bg-surface-subtle px-3 py-2.5">
                <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
                  Déclaration de l’agent
                </h3>
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <span className="text-sm/5 font-medium text-foreground">
                    {item.phaseLabel ? `Phase annoncée · ${item.phaseLabel}` : 'Annonce de l’agent'}
                  </span>
                  {item.workObservedAt != null && (
                    <span className="text-xs/5 text-muted-foreground tabular-nums">
                      Annoncé à {when(item.workObservedAt)}
                    </span>
                  )}
                </div>
                {item.workObservedInvalid && (
                  <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                    Horodatage de l’annonce non vérifié.
                  </StatusLabel>
                )}
                {item.nextStep && (
                  <p className="m-0 text-sm/5 text-foreground">
                    Prochaine étape · <References text={item.nextStep} repo={item.pull?.repo} />
                  </p>
                )}
                {item.correction && (
                  <p className="m-0 text-sm/5 text-foreground">
                    Correction déclarée · <References text={item.correction} repo={item.pull?.repo} />
                  </p>
                )}
                {item.dependencies.length > 0 && (
                  <ul className="m-0 list-none space-y-1.5 border-t border-border pt-2 p-0">
                    {item.dependencies.map((dep, i) => (
                      <li key={`${dep.kind}:${dep.label}:${i}`} className="grid gap-0.5 text-sm/5">
                        <div className="flex flex-wrap items-baseline justify-between gap-2">
                          <StatusLabel
                            tone={dep.failed ? 'destructive' : 'warning'}
                            className="text-sm/5 font-medium"
                          >
                            {dep.label}
                          </StatusLabel>
                          {dep.since != null ? (
                            <span className="text-xs/5 text-muted-foreground tabular-nums">
                              Depuis {when(dep.since)}
                            </span>
                          ) : dep.sinceInvalid ? (
                            <span className="text-xs/5 text-warning">Date non vérifiée</span>
                          ) : null}
                        </div>
                        {dep.reason && <p className="m-0 text-sm/5 text-muted-foreground">{dep.reason}</p>}
                      </li>
                    ))}
                  </ul>
                )}
              </section>
            )}

            {item.verifiedResult && (
              <section className="grid gap-1 rounded-xl bg-surface-subtle px-3 py-2.5">
                <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
                  Dernière réussite vérifiée (ce fil)
                </h3>
                <div className="flex flex-wrap items-baseline justify-between gap-2">
                  <StatusLabel tone="success" className="text-sm/5 font-medium">
                    {item.verifiedResult.label}
                  </StatusLabel>
                  <span className="text-xs/5 text-muted-foreground">
                    Source · {item.verifiedResult.sourceLabel}
                  </span>
                </div>
                <p className="m-0 text-sm/5 text-foreground tabular-nums">
                  {item.verifiedResult.completedAt != null
                    ? `Réussi à ${when(item.verifiedResult.completedAt)}`
                    : `Succès observé à ${when(item.verifiedResult.observedAt)} · heure de fin inconnue`}
                </p>
                {item.verifiedResult.revision && (
                  <p className="m-0 text-xs/5 text-muted-foreground">
                    Révision ·{' '}
                    <code className="rounded bg-secondary px-1 py-0.5 text-foreground">
                      {item.verifiedResult.shortRevision}
                    </code>
                    {item.verifiedResult.revision.length > 7 && (
                      <span className="ml-1.5 break-all">{item.verifiedResult.revision}</span>
                    )}
                  </p>
                )}
                {item.verifiedResult.reference && (
                  <p className="m-0 text-xs/5 text-muted-foreground">
                    Référence · {item.verifiedResult.reference}
                  </p>
                )}
              </section>
            )}

            {(labels || item.pull || item.ticket) && (
              <section className="grid gap-1 rounded-xl bg-surface-subtle px-3 py-2.5">
                <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">Mission et liens</h3>
                {labels && <p className="m-0 text-sm/5 text-foreground">{labels}</p>}
                {(item.pull || item.ticket) && (
                  <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-sm/5">
                    {item.pull && (
                      <span>
                        PR · <WebLink href={item.pull.url} text={'#' + item.pull.number} />{' '}
                        <span className="text-xs/5 text-muted-foreground">({item.pull.repo})</span>
                      </span>
                    )}
                    {item.ticket && (
                      <span>
                        Ticket · <WebLink href={item.ticket.url} text={item.ticket.identifier} />
                        {item.ticket.title && (
                          <span className="text-xs/5 text-muted-foreground"> · {item.ticket.title}</span>
                        )}
                      </span>
                    )}
                  </div>
                )}
              </section>
            )}
            {empty && <p className="m-0 px-3 text-xs/5 text-muted-foreground">{empty}.</p>}
          </div>
        </div>
      )}
    </Dialog>
  );
}

export function AgentsDialog({
  initialFilter = '',
  activityFilter,
  onCheckBlockages,
  board,
  offline,
  target,
  connection,
  onInspect,
  close,
}: {
  board: Reading;
  offline: boolean;
  target: Target;
  connection: string | null;
  initialFilter?: string;
  activityFilter?: 'blocked' | 'check';
  onCheckBlockages?: () => void;
  onInspect: (item: ObservedAgent) => void;
  close: () => void;
}) {
  const [query, setQuery] = useState(
    activityFilter === 'blocked' ? blockedThreadLabel : activityFilter === 'check' ? 'À vérifier' : initialFilter,
  );
  const [preset, setPreset] = useState(activityFilter);
  const input = useRef<HTMLInputElement>(null);
  const roster = observedAgents(board, { offline, target, connection });
  const words = plain(query).split(/\s+/).filter(Boolean);
  const filtered = words.length
    ? roster.items.filter((item) => {
        if (preset === 'check') return needsActivityCheck(item);
        if (preset === 'blocked') return item.statusLabel === blockedThreadLabel;
        const hay = plain(item.searchText);
        return words.every((w) => hay.includes(w));
      })
    : roster.items;

  return (
    <Dialog
      label="Activités observées"
      close={close}
      focus={input}
      className="h-[min(84vh,40rem)] max-h-none w-[min(94vw,44rem)]"
      header={
        <>
          <h2 className="m-0 text-sm/5 font-semibold text-foreground">Activités observées</h2>
          <p className="m-0 text-xs/5 text-muted-foreground tabular-nums">
            {roster.stale ? 'Dernier relevé' : 'Relevé'} de {roster.timeLabel} ·{' '}
            {plural(roster.items.length, 'activité observée', 'activités observées')}
          </p>
        </>
      }
    >
      <div className="grid gap-3">
        <Input
          ref={input}
          type="search"
          role="searchbox"
          aria-label="Filtrer les activités observées"
          placeholder="Filtrer par nom, projet, statut, attente, PR ou source"
          value={query}
          onChange={(e) => {
            setPreset(undefined);
            setQuery(e.currentTarget.value);
          }}
          className="rounded-xl bg-surface-subtle text-sm"
        />

        {roster.staleNotice && (
          <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
            {roster.staleNotice}
          </StatusLabel>
        )}
        {roster.partialNotice && (
          <p className="m-0 text-sm/5 text-muted-foreground">{roster.partialNotice}</p>
        )}

        <p className="m-0 text-sm/5 text-muted-foreground">
          Un même agent peut avoir plusieurs activités. Seuls les fils de mission identifiés donnent accès à la discussion.
        </p>

        {roster.items.length === 0 ? (
          <div className="grid justify-items-start gap-2">
            <p className="m-0 text-sm/5 text-muted-foreground">{roster.emptyNotice}</p>
            {onCheckBlockages && (
              <Button variant="outline" onClick={onCheckBlockages}>Voir les agents bloqués</Button>
            )}
          </div>
        ) : filtered.length === 0 ? (
          <p role="status" className="m-0 text-sm/5 text-muted-foreground">
            Aucune activité ne correspond à « {query.trim()} ».
          </p>
        ) : (
          <ul aria-label="Liste des activités observées" className="m-0 list-none divide-y divide-border p-0">
            {filtered.map((item) => (
              <AgentRow key={item.key} item={item} onInspect={onInspect} />
            ))}
          </ul>
        )}
      </div>
    </Dialog>
  );
}
