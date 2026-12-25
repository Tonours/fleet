import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { Tabs } from '@base-ui/react/tabs';
import { Dot } from '#components/dot';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { Input } from '#components/ui/input';
import {
  observedAgents,
  type AgentExactRef,
  type ObservedAgent,
  type ObservedRoster,
} from './agents';
import { movement, type Asking, type Words } from './beside';
import { dated, dateLabel, type Target } from './board';
import type { AnswerKeys } from './Decision';
import type { Reading, Scope } from './desktop';
import { AgentDialogue, agentDraft, agentUnsure, targetOf } from './AgentDialogue';
import { columns, useMedia } from './media';
import { behindModal, focusTitle, holdFocus } from './modal';
import { shortName, wholeName } from './names';
import { PullSection, seenPull } from './PullSection';
import { useSingleKeys } from './singleKeys';
import { Subject } from './Subject';
import { AgentRow } from '#components/agent-row';
import { cn } from '#lib/utils';
import { References, WebLink } from './WebLink';

const plain = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

const excerpt = (text: string) => text.replace(/[*_`#>]+/g, '').replace(/\s+/g, ' ').trim();

type When = (ms: number | string, word?: Parameters<typeof dated>[0]) => string;

/** What the thread is doing right now, from the observed reading and the stream only. */
function Now({ item, roster, when, latest }: {
  item: ObservedAgent;
  roster: ObservedRoster;
  when: When;
  latest?: Words | null;
}) {
  const said = latest && excerpt(latest.text);
  // On a date that does not hold, what the agent announced is no present: « Détails » tells it, with a warning.
  const announces = !item.workObservedInvalid;
  const facts = [
    item.tool && <span key="tool">Dernier outil · {item.tool}{item.toolAt != null && <span className="text-muted-foreground tabular-nums"> · {when(item.toolAt)}</span>}</span>,
    announces && item.waitingSummary && <span key="wait">Attente · <References text={item.waitingSummary} repo={item.pull?.repo} /></span>,
    announces && item.nextStep && item.nextStep !== item.waitingSummary &&
      <span key="next">Prochaine étape · <References text={item.nextStep} repo={item.pull?.repo} /></span>,
  ].filter(Boolean);
  return (
    <section aria-label="Maintenant" className="grid gap-1 rounded-xl border px-3 py-2">
      <div className="flex flex-wrap items-baseline gap-x-2 text-sm/5">
        <h3 className="m-0 text-xs/5 font-semibold text-muted-foreground">
          {roster.stale ? `Au dernier relevé · ${roster.timeLabel}` : 'Maintenant'}
        </h3>
        <StatusLabel tone={item.presentTone} className="font-medium">{item.present}</StatusLabel>
        {item.beside.map((label) => <span key={label} className="text-foreground">· {label}</span>)}
      </div>
      {roster.staleNotice && (
        <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
          {roster.staleNotice}
        </StatusLabel>
      )}
      {roster.partialNotice && <p className="m-0 text-sm/5 text-muted-foreground">{roster.partialNotice}</p>}
      {facts.length > 0 && <p className="m-0 flex flex-wrap gap-x-4 text-sm/5 text-foreground">{facts}</p>}
      {latest && said && (
        <p className="m-0 truncate text-sm/5 text-muted-foreground" title={said}>
          Dernier message · <span className="tabular-nums">{when(latest.at)}</span> ·{' '}
          <span className="text-foreground">{said}</span>
        </p>
      )}
    </section>
  );
}

/** The thread's terminal, its declaration, its verified result and its links. */
function Facts({ item, roster, when }: {
  item: ObservedAgent;
  roster: ObservedRoster;
  when: When;
}) {
  const declared = !!item.phaseLabel || !!item.nextStep || !!item.correction || item.dependencies.length > 0;
  const labels = [item.missionTitle, item.slugTitle !== item.missionTitle && item.slugTitle].filter(Boolean).join(' · ');
  const empty = [
    !declared && 'Aucune phase déclarée dans ce relevé',
    !item.verifiedResult && 'Aucune réussite vérifiée pour ce fil dans ce relevé',
  ].filter(Boolean).join(' · ');
  const states = [...new Set([item.silence, item.terminalStateLabel, item.threadStateLabel])]
    .filter((label) => label && label !== item.statusLabel)
    .join(' · ');
  const source = [
    item.discriminator,
    item.sourceLabel,
    `${roster.stale ? 'Dernier relevé' : 'Relevé'} ${roster.ofTime}`,
  ].filter(Boolean).join(' · ');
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
              {item.phaseLabel ?? 'Annonce de l’agent'}
            </span>
            {item.workObservedAt != null && (
              <span className="text-xs/5 text-muted-foreground tabular-nums">
                Annoncé {when(item.workObservedAt, 'à')}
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
                        {when(dep.since, 'Depuis')}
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
              ? `Réussi ${when(item.verifiedResult.completedAt, 'à')}`
              : `Succès observé ${when(item.verifiedResult.observedAt, 'à')} · heure de fin inconnue`}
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

const gone = 'Cette activité a changé ou ne figure plus dans le dernier relevé. Aucune autre session n’a été substituée.';

const panel = 'scroller min-h-0 flex-1 overscroll-contain px-(--inset) pt-3 pb-6 min-[75rem]:pt-6 phone:pb-4';

/**
 * Its discussion. On one page its facts are behind a tab, with its pull request under them. Beside the
 * conversation they are in « Détails », and its pull request is under its words.
 */
function Talk({ one, facts, pull, children }: {
  one: boolean;
  facts: ReactNode;
  pull: (active: boolean) => ReactNode;
  children: ReactNode;
}) {
  const [tab, choose] = useState('talk');
  return (
    <Tabs.Root value={one ? tab : 'talk'} onValueChange={choose} className="flex min-h-0 flex-1 flex-col">
      <Tabs.List hidden={!one} className="flex shrink-0 gap-1 border-b border-border px-(--inset)">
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
      <Tabs.Panel value="talk" keepMounted className={panel}>{children}</Tabs.Panel>
      {one && (
        <Tabs.Panel value="facts" keepMounted className={cn(panel, 'space-y-6')}>
          {facts}
          {pull(tab === 'facts')}
        </Tabs.Panel>
      )}
    </Tabs.Root>
  );
}

function Details({ about, children }: { about: string; children: ReactNode }) {
  const [open, show] = useState(false);
  return (
    <>
      <Button variant="ghost" aria-haspopup="dialog" onClick={() => show(true)}>
        Détails
      </Button>
      {open && (
        <Dialog
          label="État et liens"
          header={
            <>
              <h2 className="m-0 text-sm/5 font-semibold text-foreground">État et liens</h2>
              <p className="m-0">{about}</p>
            </>
          }
          close={() => show(false)}
          dismissible
        >
          {children}
        </Dialog>
      )}
    </>
  );
}

/**
 * One agent beside the conversation: the subject at rest, or the one the owner opened. On one page it covers
 * what the owner was reading, with its discussion.
 */
export function AgentPane({
  scope,
  roster,
  exactRef,
  item,
  request,
  asks,
  keys,
  one,
  shown,
  hidden,
  alive,
  arrival,
  write,
  onSent,
  close,
  leave,
  openList,
}: {
  scope: Scope;
  roster: ObservedRoster;
  /** None while the decision that names it is being read, or when this reading has no such thread. */
  exactRef?: AgentExactRef;
  /** Null once this exact agent is no longer in the reading. */
  item: ObservedAgent | null;
  /** The first column asks for it. */
  asks: boolean;
  /** What it asks. Null for a report about it, which the first column tells whole. */
  request: Asking | null;
  keys: AnswerKeys;
  /** The window has one page. */
  one: boolean;
  /** Fleet shows. The other spaces hide it, with its place and its draft. */
  shown: boolean;
  /** Another agent is open in its place. */
  hidden: boolean;
  /** Its field is the live one. */
  alive: boolean;
  /** Changes each time that the owner opens it by its name. */
  arrival?: object;
  write: () => void;
  /** Fleet has a message of the owner for it. */
  onSent: () => void;
  /** Only for an agent that the owner opened. */
  close?: () => void;
  /** What Escape does once it has left the field. */
  leave: () => void;
  openList: () => void;
}) {
  const { board } = scope;
  const when: When = (ms, word) => (word ? dated(word, ms, board.at) : dateLabel(ms, board.at));
  const digits = useSingleKeys();
  /** The answers show beside it: their digits act from here as from the headline. */
  const answers = useMedia(columns) && digits && asks;
  /** The name that the first column gives it stays for as long as this page. */
  const [asker, keep] = useState(request);
  if (request?.name && (request.name !== asker?.name || request.whole !== asker.whole)) keep(request);
  const whole = item ? (item.fullName ?? item.name) : exactRef && wholeName(exactRef.agentName, board);
  /** Its whole name and its project, in its head too when another agent has the same name. */
  const about = whole ? [whole, item?.project].filter(Boolean).join(' · ') : (asker?.whole ?? asker?.name ?? 'Un agent');
  const twin = item && roster.items.some(({ key, name }) => key !== item.key && name === item.name);
  const short = item?.name ?? (exactRef && shortName(exactRef.agentName, board));
  const name = asker?.name ?? (twin ? about : short) ?? about;
  const member = board.desktop.missions
    .find(({ id }) => id === exactRef?.missionId)
    ?.members.find(({ id, generation }) => id === exactRef?.memberId && generation === exactRef.generation);
  const target = targetOf(scope, exactRef);
  const stopped =
    exactRef && !item
      ? gone
      : roster.stale
        ? 'Discussion suspendue jusqu’à la reprise de la connexion et du suivi.'
        : target
          ? undefined
          : 'Discussion indisponible pour ce fil sur cet hôte.';
  /** Its discussion shows: on one page, or when its field is the live one. */
  const talks = alive || (one && !hidden);

  const pane = useRef<HTMLElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const [settled, settle] = useState(!arrival);
  const [calling, call] = useState(false);
  // A closing palette hands the focus back in a microtask: the opener is read after it.
  useLayoutEffect(() => {
    if (!arrival) return;
    let restore: (() => void) | undefined;
    queueMicrotask(() => {
      restore = holdFocus();
      title.current?.focus({ preventScroll: true });
      settle(true);
    });
    return () => restore?.();
  }, [arrival]);
  /** One that leaves with the focus, and nothing to give it back to, leaves it to the page that takes its place. */
  useLayoutEffect(
    () => () => {
      if (!pane.current?.contains(document.activeElement)) return;
      queueMicrotask(() => {
        if (document.activeElement !== document.body) return;
        const next = document.querySelector<HTMLElement>('#side-pane > aside:not([hidden]) h2[tabindex]');
        if (next) next.focus({ preventScroll: true });
        else focusTitle();
      });
    },
    [],
  );
  // On one page it hides what had the focus: when the owner comes back to Fleet, or makes the window narrower.
  const covers = one && shown && !hidden;
  useLayoutEffect(() => {
    if (!covers) return;
    let left: Element | null = null;
    // The column shows once the bar knows the space.
    queueMicrotask(() => {
      if (pane.current?.contains(document.activeElement)) return;
      left = document.activeElement;
      title.current?.focus({ preventScroll: true });
    });
    /** After the commit, during which React keeps the focus where it was. */
    return () =>
      queueMicrotask(() => {
        if (left instanceof HTMLElement && document.activeElement === title.current) left.focus({ preventScroll: true });
      });
  }, [covers]);
  const writes = talks && !stopped;
  const lost = useRef(false);
  const enter = () => {
    const field = pane.current?.querySelector('textarea');
    field?.focus({ preventScroll: true });
    field?.setSelectionRange(field.value.length, field.value.length);
  };
  // What stops its field takes the focus away with it: its title holds it until the field is back.
  useLayoutEffect(() => {
    if (!writes) return;
    if (lost.current && document.activeElement === title.current) enter();
    lost.current = false;
    return () =>
      queueMicrotask(() => {
        if (document.activeElement !== document.body) return;
        title.current?.focus({ preventScroll: true });
        lost.current = true;
      });
  }, [writes]);

  const facts = item && <Facts item={item} roster={roster} when={when} />;
  const three = useMedia('(min-width: 137.5rem)');
  const seen = member && seenPull(member, board);
  const pull = (active: boolean) =>
    seen && (
      <PullSection
        scope={scope}
        pull={seen}
        opens={one ? 0 : three ? Infinity : 1}
        active={shown && !hidden && active}
        title={title}
      />
    );
  const discussion = !item ? null : target && !stopped ? (
    <AgentDialogue
      key={JSON.stringify(target)}
      scope={scope}
      shown={shown}
      contact={{ target, name: twin ? about : item.name, mission: item.missionTitle || item.name }}
      summary={(latest) => <Now item={item} roster={roster} when={when} latest={latest} />}
      calling={call}
      onSent={onSent}
    />
  ) : (
    <div className="grid gap-2">
      <Now item={item} roster={roster} when={when} />
      <p className="m-0 rounded-xl border p-4 text-sm/5 text-muted-foreground">{stopped}</p>
    </div>
  );

  return (
    <aside
      ref={pane}
      hidden={hidden}
      data-settled={(covers && settled) || undefined}
      data-asks={answers || undefined}
      aria-label={`Discussion · ${name}`}
      onKeyDown={(e) => {
        if (behindModal(e.nativeEvent)) return;
        if (answers && /^[1-9]$/.test(e.key) && !(e.target instanceof HTMLTextAreaElement)) keys.current?.(e);
        if (e.key !== 'Escape' || e.defaultPrevented || e.nativeEvent.isComposing) return;
        e.preventDefault();
        if (e.target instanceof HTMLTextAreaElement) title.current?.focus({ preventScroll: true });
        else leave();
      }}
      className="absolute inset-0 z-30 bg-background wrap-anywhere text-foreground transition-opacity duration-160 starting:opacity-0 motion-reduce:transition-none min-[75rem]:static min-[75rem]:h-full"
    >
      <Subject
        scope={scope}
        target={target}
        moved={member ? movement(member) : ''}
        shown={shown && !hidden && !one}
        name={name}
        about={about}
        dot={<Dot tone={request ? 'attention' : item?.presentTone} />}
        state={[...new Set([item?.present, item?.silence])].filter(Boolean).join(' · ')}
        asks={asks}
        request={request}
        details={
          one ? (
            <Button variant="ghost" className="phone:min-h-11" onClick={openList}>
              Activités observées
            </Button>
          ) : (
            facts && <Details about={about}>{facts}</Details>
          )
        }
        close={close}
        stopped={stopped}
        draft={target ? agentDraft(scope, target) : ''}
        unsure={!!target && !calling && agentUnsure(scope, target)}
        write={() => {
          flushSync(write);
          enter();
        }}
        live={
          one && !item ? (
            <div className="scroller grid content-start gap-3 px-(--inset) py-6">
              <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                {gone}
              </StatusLabel>
              <p className="m-0 text-sm/5 text-muted-foreground">
                Ouvre la liste datée des activités observées pour vérifier l’état courant.
              </p>
            </div>
          ) : (
            talks && <Talk one={one} facts={facts} pull={pull}>{discussion}</Talk>
          )
        }
        headingRef={title}
      >
        {!one && pull(!alive)}
      </Subject>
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
  const items = only ? roster.items.filter(({ key }) => only.includes(key)) : roster.items;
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
            {roster.stale ? 'Dernier relevé' : 'Relevé'} {roster.ofTime} ·{' '}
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
