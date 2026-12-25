import { useLayoutEffect, useRef, useState } from 'react';
import { Tabs } from '@base-ui/react/tabs';
import { X } from 'lucide-react';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import {
  observedAgents,
  revalidateAgentRef,
  type AgentExactRef,
  type ObservedAgent,
  type ObservedRoster,
} from './agents';
import { dateLabel, type Target } from './board';
import type { Reading, Scope } from './desktop';
import { AgentDialogue, type AgentLatest } from './AgentDialogue';
import { holdFocus } from './modal';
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

/** The thread's terminal, its declaration, its verified result and its links. */
function Facts({ item, source, when, declared, states, labels, empty }: {
  item: ObservedAgent;
  /** Which activity this is, where it was read and when. */
  source: string;
  when: (ms: number | string) => string;
  declared: boolean;
  states: string;
  labels: string;
  empty: string;
}) {
  return (
    <div className="grid gap-2.5">
      <section className="grid gap-1 rounded-xl border px-3 py-2.5">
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
        <p className="m-0 text-xs/5 text-muted-foreground tabular-nums">{source}</p>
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
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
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
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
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
        <section className="grid gap-1 rounded-xl border px-3 py-2.5">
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
  );
}

/** One observed thread in the second column of Fleet. On one page it covers what the owner was reading. */
export function AgentPane({
  scope,
  connection,
  exactRef,
  initialName,
  invalid = false,
  shown,
  openList,
  close,
}: {
  scope: Scope;
  connection: string | null;
  exactRef: AgentExactRef;
  initialName: string;
  invalid?: boolean;
  /** Fleet shows. The other spaces hide it, with its place and its draft. */
  shown: boolean;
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
  const source = [
    item?.discriminator,
    item?.sourceLabel ?? 'Mission',
    roster.stale ? `Dernier relevé de ${roster.timeLabel}` : `Relevé de ${roster.timeLabel}`,
  ].filter(Boolean).join(' · ');

  const [settled, setSettled] = useState(false);
  const pane = useRef<HTMLElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  // A closing palette hands the focus back in a microtask: the opener is read after it.
  useLayoutEffect(() => {
    let restore: (() => void) | undefined;
    queueMicrotask(() => {
      restore = holdFocus();
      title.current?.focus({ preventScroll: true });
      setSettled(true);
    });
    return () => restore?.();
  }, []);
  // On one page it hides what had the focus: when the owner comes back to Fleet, or makes the window narrower.
  useLayoutEffect(() => {
    if (!shown) return;
    const beside = matchMedia('(min-width: 75rem)');
    const take = () => {
      if (!beside.matches && !pane.current?.contains(document.activeElement)) title.current?.focus({ preventScroll: true });
    };
    // The column shows once the bar knows the space.
    queueMicrotask(take);
    beside.addEventListener('change', take);
    return () => beside.removeEventListener('change', take);
  }, [shown]);

  return (
    <aside
      ref={pane}
      data-settled={settled || undefined}
      aria-label={`Discussion · ${heading}`}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || e.defaultPrevented || e.nativeEvent.isComposing) return;
        e.preventDefault();
        if (e.target instanceof HTMLTextAreaElement) title.current?.focus({ preventScroll: true });
        else close();
      }}
      className="absolute inset-0 z-30 flex min-w-0 flex-col bg-background wrap-anywhere text-foreground transition-opacity duration-160 starting:opacity-0 motion-reduce:transition-none min-[75rem]:static min-[75rem]:h-full"
    >
      <header data-part="head" className="gutter max-[75rem]:flex-wrap max-[75rem]:gap-y-1">
        <h2
          ref={title}
          tabIndex={-1}
          title={heading}
          className="flex min-w-0 outline-none max-[75rem]:block"
        >
          <span className="truncate max-[75rem]:whitespace-normal">{heading}</span>
          {item?.project && (
            <span className="shrink-[99999] overflow-hidden font-normal text-ellipsis whitespace-pre text-muted-foreground">
              {' · ' + item.project}
            </span>
          )}
        </h2>
        {item && (
          <p data-part="pane-status" className="m-0 shrink-0 max-[75rem]:order-last max-[75rem]:w-full">
            <StatusLabel tone={item.tone} className="font-medium">{item.statusLabel}</StatusLabel>
          </p>
        )}
        <div className="-mr-2 ml-auto flex shrink-0 items-center">
          <Button variant="ghost" className="phone:min-h-11" onClick={openList}>
            Activités observées
          </Button>
          <Button variant="ghost" size="icon" className="phone:size-11" aria-label="Fermer" onClick={close}>
            <X aria-hidden className="size-4" />
          </Button>
        </div>
      </header>
      {!item ? (
        <div className="scroller grid gap-3 px-(--inset) py-6">
          <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
            Cette activité a changé ou ne figure plus dans le dernier relevé. Aucune autre session n’a été substituée.
          </StatusLabel>
          <p className="m-0 text-sm/5 text-muted-foreground">
            Ouvre la liste datée des activités observées pour vérifier l’état courant.
          </p>
        </div>
      ) : (
        <Tabs.Root defaultValue="talk" className="flex min-h-0 flex-1 flex-col">
          <Tabs.List className="flex shrink-0 gap-1 border-b border-border px-(--inset)">
            {[['talk', 'Discussion'], ['facts', 'État et liens']].map(([value, label]) => (
              <Tabs.Tab
                key={value}
                value={value}
                className="-mb-px cursor-pointer border-b-2 border-transparent px-2 py-2 text-sm text-muted-foreground first:-ml-2 hover:text-foreground focus-visible:-outline-offset-2 data-[active]:border-foreground data-[active]:font-medium data-[active]:text-foreground"
              >
                {label}
              </Tabs.Tab>
            ))}
          </Tabs.List>
          <Tabs.Panel value="talk" keepMounted className="scroller min-h-0 flex-1 overscroll-contain px-(--inset) pt-3 pb-6 phone:pb-4">
            {exactRef.privateRoot && board.desktop.agentDialogue && !roster.stale ? (
              <AgentDialogue
                key={`${exactRef.memberId}:${exactRef.generation}:${exactRef.privateRoot}`}
                scope={scope}
                contact={{
                  target: { thread: exactRef.memberId, generation: exactRef.generation, root: exactRef.privateRoot },
                  name: heading, mission: item.missionTitle || heading,
                }}
                summary={latest => <Now item={item} roster={roster} when={when} latest={latest} />}
              />
            ) : (
              <div className="grid gap-2">
                <Now item={item} roster={roster} when={when} />
                <p className="m-0 rounded-xl border p-4 text-sm/5 text-muted-foreground">
                  {roster.stale ? 'Discussion suspendue jusqu’à la reprise de la connexion et du suivi.' : 'Discussion indisponible pour ce fil sur cet hôte.'}
                </p>
              </div>
            )}
          </Tabs.Panel>
          <Tabs.Panel value="facts" keepMounted className="scroller min-h-0 flex-1 overscroll-contain px-(--inset) pt-3 pb-6 phone:pb-4">
            <Facts item={item} source={source} when={when} declared={declared} states={states} labels={labels} empty={empty} />
          </Tabs.Panel>
        </Tabs.Root>
      )}
    </aside>
  );
}

export function AgentsDialog({
  initialFilter = '',
  only,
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
  /** The keys of the agents that a number stood for: this list holds no other. */
  only?: readonly string[];
  onCheckBlockages?: () => void;
  onInspect: (item: ObservedAgent) => void;
  close: () => void;
}) {
  const [query, setQuery] = useState(initialFilter);
  const input = useRef<HTMLInputElement>(null);
  const roster = observedAgents(board, { offline, target, connection });
  /** When one of two alike leaves, the other takes its key. */
  const alike = (key: string) => key.replace(/#\d+$/, '');
  const items = only ? roster.items.filter(({ key }) => only.some((one) => alike(one) === alike(key))) : roster.items;
  const words = plain(query).split(/\s+/).filter(Boolean);
  const filtered = words.length
    ? items.filter((item) => {
        const hay = plain(item.searchText);
        return words.every((w) => hay.includes(w));
      })
    : items;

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
            {plural(items.length, 'activité observée', 'activités observées')}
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
          onChange={(e) => setQuery(e.currentTarget.value)}
          className="text-sm"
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

        {items.length === 0 ? (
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
