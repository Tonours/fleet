import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { NativeSelect } from '#components/ui/native-select';
import { cn } from '#lib/utils';
import { useBack } from './back';
import { dateLabel, dated } from './board';
import type { Member, Scope } from './desktop';
import { providerLabel, type DiscussionAction } from './Conversation';
import { dueReviews, improvementsOf, improvingOf, isHalted, isMine, ordersOf, outageOf, ranked, sinceOf, waitingIn, type OrderRow } from './factory';
import { Improvements } from './FactoryImproving';
import { Acts, LineEditor } from './FactoryLine';
import { OutagePage, OutageRow } from './FactoryOutage';
import { Studied } from './FactoryStudy';
import { asks, detailed, flowOf, markSays, optionalOf, remarksLeft, stateOf, type Step, type StepPhase } from './flow';
import { rise } from './motion';
import { NewWork, useLaunch } from './NewWork';
import { Marks, OrderFlow, PullButton, Since } from './OrderFlow';
import { OrderOutcome } from './OrderOutcome';
import { useOrder, type Orders } from './useOrders';

type View = 'open' | 'closed' | 'study' | 'lines' | 'new';

function badge(proposals: number, decisions = 0) {
  const count = proposals + decisions;
  const label = [
    proposals && `${proposals} proposition${proposals > 1 ? 's' : ''}`,
    decisions && `${decisions} décision${decisions > 1 ? 's' : ''}`,
  ].filter(Boolean).join(' et ');
  return { count, label };
}

/** An order that a link leads to, on one of its steps when it names one, else what comes first. Each use of the link is another one. */
export interface Aim {
  id?: string;
  step?: StepPhase;
  /** To the page that writes a new one. */
  create?: boolean;
}

interface Props {
  scope: Scope;
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null;
  orders: Orders;
  /** The space is on screen. */
  shown: boolean;
  /** Leads to the question that the agent of an order asks, when it waits for an answer. */
  answer: (thread?: string) => (() => void) | undefined;
  /** Opens the terminal of the agent of an order. */
  work: (thread?: string) => (() => void) | undefined;
  aim?: Aim;
  /** Opens an order from what tells of it. */
  open: (id: string) => void;
  /** The owner launched this one, under this name. They can have left the page that asked for it. */
  started: (id: string, name: string, left: boolean) => void;
  /** The owner chooses another order, or another view. */
  chose: () => void;
  /** The step that the owner reads. None when they follow the order. */
  looked: (step?: StepPhase) => void;
  /** What a link led to shows. */
  arrived: (page: HTMLElement) => void;
  /** Whether the page of a new order shows. */
  creates: (shows: boolean) => void;
  /** The order that was asked for and could not be read, or none. */
  loses: (id?: string) => void;
  /** What stands in the place of its page. */
  missing: ReactNode;
  /** Speaks of an order to the Chief. */
  talk?: DiscussionAction;
}

/** The lines slide to their new place when their order changes. Nothing moves at the first drawing. */
function useSlide(ids: string) {
  const list = useRef<HTMLUListElement>(null);
  const places = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const before = places.current;
    const rows = [...(list.current?.querySelectorAll<HTMLElement>('[data-order]') ?? [])];
    places.current = new Map(rows.map((row) => [row.dataset.order!, row.offsetTop]));
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    for (const row of rows) {
      const from = before.get(row.dataset.order!);
      if (from !== undefined && from !== row.offsetTop)
        row.animate([{ translate: `0 ${from - row.offsetTop}px` }, { translate: 'none' }], { duration: 200, easing: 'cubic-bezier(0.2, 0, 0, 1)' });
    }
  }, [ids]);
  return list;
}

/**
 * The factory: every order on one line, then the chosen one with its way in five steps. The daemon alone moves an
 * order, and this space follows it.
 */
export function Factory({ scope, connection, orders, shown, answer, work, aim, open: opens, started, chose, looked, arrived, creates, loses, missing, talk }: Props) {
  const { page, past, skew } = orders;
  const [chosen, setView] = useState<View>('open');
  const [picked, pick] = useState<string>();
  const [line, setLine] = useState<string>();
  /** The link that led here, until the owner chooses an order. */
  const [came, setCame] = useState<Aim>();
  const [followed, setFollowed] = useState<Aim>();
  if (aim !== followed) {
    setFollowed(aim);
    setCame(aim);
    if (aim) {
      setView(aim.create ? 'new' : past.rows.some(({ id }) => id === aim.id) ? 'closed' : 'open');
      pick(aim.id);
    }
  }
  const now = scope.board.at;
  const offline = !connection;
  /** What the owner may do here, and not only see. */
  const acts = !!scope.board.desktop.lines;
  /** A project can stop taking orders while one of its own goes on. */
  const own = acts && !!page?.projects.length;
  const study = acts ? page?.study : undefined;
  const studied = study && (own || study.last || study.unread > 0) ? study : undefined;
  const reviews = dueReviews(page?.study, now);
  const due = reviews.length;
  const proposed = study?.improvements.filter(({ state }) => state === 'open').length ?? 0;
  const lineProposals = (name: string) => (page?.lessons?.[name] ?? 0) + (page?.blockedLessons?.[name] ?? 0);
  const lessons = (page?.projects ?? []).reduce((all, name) => all + lineProposals(name), 0);
  /** What a view shows can leave while it is open. */
  const there = { open: true, closed: past.rows.length > 0, study: !!studied, lines: own, new: own };
  const view = !page || there[chosen] ? chosen : 'open';
  const open = ranked(page?.open ?? []);
  const failure = outageOf(open);
  const [oldest] = [...(failure ? [failure.since] : []), ...open.filter(isMine).map(sinceOf)].sort((a, b) => a - b);
  const members = scope.board.desktop.missions.flatMap((mission) => mission.members);
  const improving = improvingOf(page, scope.board);
  const waiting = waitingIn(page, scope.board);
  const activity = [open.length && ordersOf(open.length), improving.length && improvementsOf(improving.length)].filter(Boolean).join(' et ');
  const followUp = due ? `${due} décision${due > 1 ? 's' : ''} pour toi` : 'Rien en cours';
  /** The one being read stays when it closes, until the owner goes elsewhere. */
  const had = view === 'closed' ? past.rows : [...open, ...past.rows.filter(({ id }) => id === picked)];
  const listed = view === 'open' || view === 'closed';
  /** The outage comes before every order. It is told of the list alone: an order read on its own leaves with its line. */
  const outage = view === 'open' ? failure : undefined;
  const down = picked ? undefined : outage;
  const first = down ? undefined : (had.find(({ id }) => id === picked) ?? had[0]);
  /** An older one, that a link leads to: its own reading gives its line. */
  const older = page && listed && picked && first?.id !== picked ? picked : undefined;
  const { read, lost } = useOrder(scope, shown ? connection : null, older ?? (listed ? first?.id : undefined), `${page?.mark ?? first?.movedAt}|${orders.acted}`);
  const rows = older && read ? [...had, read.order] : had;
  /** One that is open and that the list does not have: the list is late. */
  const missed = older && read?.order.closedAt === null;
  useEffect(() => {
    if (missed) orders.act();
  }, [missed]);
  const closed = older && !missed ? read?.order : undefined;
  useEffect(() => {
    if (closed) orders.meet(closed);
  }, [closed]);
  const awaited = older && !read && !lost;
  /** No other one takes the place of the one that cannot be read. */
  const gone = older && !read && lost ? older : undefined;
  const lacks = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    loses(gone);
    if (gone && lacks.current) arrived(lacks.current);
  }, [gone]);
  const listing = listed && !awaited && !gone ? (rows.find(({ id }) => id === picked) ?? first) : undefined;
  const row = listing && detailed(listing, read?.order);
  const lines = rows.filter((one) => !outage?.held.includes(one));
  const list = useSlide([view, ...lines.map(({ id }) => id), 'outage', ...(outage?.held ?? []).map(({ id }) => id)].join());
  const memberOf = ({ threadId }: OrderRow): Member | undefined => (threadId ? members.find(({ id }) => id === threadId) : undefined);
  const byOf = (order: OrderRow) => {
    const harness = memberOf(order)?.pane?.harness;
    return harness ? providerLabel(harness) : 'Son agent';
  };
  const show = (next: View) => {
    setView(next);
    pick(undefined);
    setCame(undefined);
    chose();
  };
  const choose = (id?: string) => {
    if (id === picked) return;
    pick(id);
    setCame(undefined);
    chose();
  };
  const writes = view === 'new';
  useLayoutEffect(() => creates(writes), [writes]);
  useBack(shown && view === 'new', () => show('open'));
  const root = useRef<HTMLElement>(null);
  const launch = useLaunch(scope, (id, name) => {
    orders.act();
    /** The page that asked for it, unless its owner left it. */
    const asker = root.current?.querySelector('[data-part=begin]') && root.current;
    asker?.scrollTo(0, 0);
    flushSync(() => started(id, name, !asker));
    rise(asker?.lastElementChild);
  });
  const toRow = () => list.current?.querySelector<HTMLElement>('[aria-current=true]')?.focus();
  /** The outage can end with the focus on what tells it: the line that is then chosen takes it. */
  const leaves = useCallback((el: HTMLElement | null) => () => {
    if (el?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && toRow());
  }, []);

  function key(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !(e.target instanceof HTMLElement) || !e.target.matches('[data-item]')) return;
    const names = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-item]')];
    const at = names.indexOf(e.target);
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: names.length - 1 }[e.key];
    if (to !== undefined) names[Math.max(0, Math.min(names.length - 1, to))].focus();
    else if (e.key === 'ArrowRight') document.querySelector<HTMLElement>('#factory-pane :is([role=tab][aria-selected=true], [data-part=outage] h2)')?.focus();
    else return;
    e.preventDefault();
  }

  const views: { id: View; name: string; count?: number; label?: string }[] = [
    { id: 'open', name: 'En cours' },
    ...(there.closed ? [{ id: 'closed' as const, name: 'Terminés' }] : []),
    ...(studied ? [{ id: 'study' as const, name: 'Améliorer', ...badge(proposed, due) }] : []),
    ...(own ? [{ id: 'lines' as const, name: 'Lignes', ...badge(lessons) }] : []),
  ];
  const project = line && page?.projects.includes(line) ? line : page?.projects[0];

  const unread = (
    <div role="status" className="empty:hidden">
      {lost && !offline && (
        <StatusLabel as="p" tone="warning" className="mt-3 mb-0">
          {older ? `L’ordre ${older} n’a pas pu être lu` : lost}
          {read && `. Le journal et les remarques datent ${dated('de', read.at, now)}.`}
        </StatusLabel>
      )}
    </div>
  );
  const improvements = view === 'open' && improving.length > 0 && (
    <Improvements all={improving} board={scope.board} skew={skew} offline={offline} answer={answer} work={work} />
  );

  /** No line is chosen: there is none, or the one that was asked for is missing. */
  const none = page && listed && !row && !down;
  const lacking = gone && missing && (
    <article ref={lacks} tabIndex={-1} aria-label="Ordre introuvable" className="order-one pt-0">
      {missing}
    </article>
  );
  let body: ReactNode = null;
  if (awaited) body = <p className="my-6 text-muted-foreground">{offline ? `L’ordre ${older} sera lu au prochain relevé.` : 'Lecture de l’ordre…'}</p>;
  else if (none && !rows.length && improvements)
    body = (
      <>
        {unread}
        {lacking}
        {improvements}
      </>
    );
  else if (none && !rows.length)
    body = (
      <>
        {unread}
        {lacking}
        <div className="grid max-w-[34rem] justify-items-start gap-3 py-16">
          <h2 className="m-0 text-2xl font-semibold tracking-tight text-foreground">{page.projects.length ? 'Aucun ordre en cours' : 'Aucun projet ne prend d’ordre'}</h2>
          <p className="m-0 text-base text-muted-foreground">
            {page.projects.length ? (
              <>
                Un ordre porte une demande jusqu’à une PR prête à fusionner : plan, code, contrôles, relecture. La fusion reste à toi.
                {!own && (
                  <>
                    {' '}
                    Lance le premier avec <code>{`fleet order start ${page.projects[0]} --slug <nom> --task "<demande>"`}</code>.
                  </>
                )}
              </>
            ) : (
              <>
                Pour ouvrir l’usine à un projet, ajoute dans son fichier de configuration la ligne <code>orders: true</code>.
              </>
            )}
          </p>
          {own && (
            <Button variant="outline" onClick={() => show('new')}>
              Écrire le premier ordre
            </Button>
          )}
        </div>
      </>
    );
  else if (page && (row || down || none)) {
    const state = row && stateOf(row, byOf(row));
    const again = answer(row?.threadId);
    const merge = row?.who === 'owner' && row.phase === 'ready';
    const pull = row?.pr && <PullButton pr={row.pr} merge={merge} variant={merge ? 'default' : 'outline'} />;
    const reply = row && asks(row) && again && (
      <Button variant="default" onClick={again}>
        Répondre
      </Button>
    );
    const halted = outage && row && isHalted(row) && (
      <Button ref={leaves} variant="default" onClick={() => list.current?.querySelector<HTMLElement>('[data-outage] [data-item]')?.focus()}>
        Voir ce qui bloque
      </Button>
    );
    /** The name of an order, which chooses it. Its step is said where its marks are drawn. */
    const named = (one: OrderRow, on: boolean, step: Step) => (
      <button type="button" data-item aria-current={on || undefined} className="order-pick" onFocus={() => choose(one.id)} onClick={() => choose(one.id)}>
        <span className="truncate text-base">{one.title || one.slug}</span>
        <span className="shrink-0 text-muted-foreground">
          {one.project}
          {one.pr && ` #${one.pr.number}`}
        </span>
        <span className="sr-only">
          , {step.name} {markSays[step.mark]}
        </span>
      </button>
    );
    body = (
      <>
        <ul ref={list} aria-label="Ordres" className="order-rows" onKeyDown={key}>
          {lines.length > 0 && (
            <li aria-hidden className="order-row order-heads">
              <span>Ordre</span>
              <span className="order-marks">{['Plan', 'Code', 'Contrôles', 'Relecture', 'Fusion'].map((name) => <span key={name}>{name}</span>)}</span>
              <span>{view === 'open' ? 'Maintenant' : 'Issue'}</span>
            </li>
          )}
          {outage && <OutageRow ref={leaves} outage={outage} on={!!down} choose={() => choose()} skew={skew} offline={offline} />}
          {/* One array for both: an order that goes from one part to the other keeps the focus on its name. */}
          {[...lines.map((one) => {
            const on = one === listing;
            const flow = flowOf(on && row ? row : one);
            const { word, mark } = on && state ? state : stateOf(one, byOf(one));
            const mine = one.who === 'owner';
            const reach = mine && asks(one) ? answer(one.threadId) : undefined;
            const optional = optionalOf(one);
            const left = remarksLeft(one);
            return (
              <li key={one.id} data-order={one.id} data-chosen={on || undefined} className="order-row">
                {named(one, on, flow.steps[Math.min(flow.at, 4)])}
                {optional && (
                  <StatusLabel tone={optional.tone} className={cn('order-optional', !optional.tone && 'text-muted-foreground')}>
                    {optional.words}
                  </StatusLabel>
                )}
                {left && <span className="order-optional text-muted-foreground">{left}</span>}
                <Marks flow={flow} ask={asks(one)} />
                <span className="order-doing">
                  {/* What the owner can do at once says more than the state. */}
                  {mine && one.phase === 'ready' && one.pr ? (
                    <PullButton pr={one.pr} merge short />
                  ) : reach ? (
                    <Button variant="outline" className="py-0.25" onClick={reach}>
                      Répondre
                    </Button>
                  ) : (
                    <StatusLabel tone={mark} className={mine ? 'font-medium' : undefined}>
                      {word}
                    </StatusLabel>
                  )}
                  {one.closedAt !== null ? (
                    <span className="shrink-0 text-muted-foreground tabular-nums">{dateLabel(one.closedAt, now)}</span>
                  ) : (
                    !offline && (
                      <span className="shrink-0 text-muted-foreground">
                        {mine && <span className="phone:sr-only">depuis </span>}
                        <Since at={sinceOf(one)} skew={skew} />
                      </span>
                    )
                  )}
                </span>
              </li>
            );
          }), outage && (
            <li key="halted" className="order-halted">
              <span className="font-medium text-foreground">À l’arrêt.</span> {ordersOf(outage.held.length)}{' '}
              {outage.held.length > 1 ? 'attendent la commande de Fleet et repartiront seuls avec elle' : 'attend la commande de Fleet et repartira seul avec elle'}.
            </li>
          ), ...(outage?.held ?? []).map((one) => {
            const on = one === listing;
            const { steps, at } = flowOf(one);
            return (
              <li key={one.id} data-order={one.id} data-halted data-chosen={on || undefined} className="order-row">
                {named(one, on, steps[at])}
              </li>
            );
          })]}
        </ul>
        {view === 'closed' && past.next && (
          <Button variant="ghost" className="mt-1 -ml-3" aria-disabled={orders.busy || offline} during="Lecture…" onClick={orders.more}>
            Plus anciens
          </Button>
        )}
        {improvements}
        {unread}
        <p role="status" className="sr-only">
          {row && state ? `${row.title || row.slug} : ${state.now}` : down && 'La commande de Fleet ne se lance plus.'}
        </p>
        {down && <OutagePage ref={leaves} outage={down} target={scope.target} now={now} up={toRow} />}
        {lacking}
        {row && state && (
          <OrderFlow
            key={row.id}
            order={row}
            full={read?.order}
            state={state}
            outcome={acts && page.learning && row.closedAt !== null && read?.order.learning && (
              <OrderOutcome scope={scope} order={row} record={read.order.learning} offline={offline || !!lost} acted={orders.act} />
            )}
            member={memberOf(row)}
            by={byOf(row)}
            now={now}
            skew={skew}
            offline={offline}
            work={work(row.threadId)}
            up={toRow}
            aim={came?.id === row.id ? came : undefined}
            looked={looked}
            arrived={arrived}
            talk={talk}
            acts={
              acts && row.closedAt === null && !(older && lost) ? (
                <Acts scope={scope} order={row} listed={listing ?? row} offline={offline} acted={orders.act} chosen={() => choose(row.id)}>
                  {reply}
                  {halted}
                  {pull}
                </Acts>
              ) : (
                <div className="flex flex-wrap gap-2">
                  {reply}
                  {halted}
                  {pull}
                </div>
              )
            }
          />
        )}
      </>
    );
  } else if (page && view === 'study' && studied)
    body = (
      <Studied
        scope={scope}
        study={studied}
        learning={page.learning === true}
        now={now}
        offline={offline}
        acted={orders.act}
        going={improving.map(({ one }) => one.id)}
        agent={work}
        opens={(id, knownOrder) => (knownOrder || [...open, ...past.rows].some((one) => one.id === id) ? () => opens(id) : undefined)}
      />
    );
  else if (page && view === 'lines' && project)
    body = (
      <>
        {page.projects.length > 1 && (
          <label className="mb-6 grid w-fit gap-1">
            Projet
            <NativeSelect value={project} onChange={(e) => setLine(e.currentTarget.value)}>
              {page.projects.map((name) => (
                <option key={name} value={name}>
                  {name}
                  {lineProposals(name) ? ` · ${lineProposals(name)} ${lineProposals(name) > 1 ? 'propositions' : 'proposition'}` : ''}
                </option>
              ))}
            </NativeSelect>
          </label>
        )}
        <LineEditor key={project} scope={scope} project={project} offline={offline} />
      </>
    );
  else if (page && view === 'new')
    body = (
      <NewWork
        scope={scope}
        projects={page.projects}
        expects={!!page.expectations}
        orders={[...page.open, ...past.rows]}
        offline={offline}
        aim={aim}
        launch={launch}
        show={opens}
      />
    );

  return (
    <section
      ref={root}
      aria-label="Usine"
      data-part="factory"
      // Without a connection, nothing says that it still goes on.
      data-offline={offline || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none] data-offline:**:data-[part=turning]:animate-none"
    >
      <header data-part="factory-head">
        <h1
          tabIndex={-1}
          className="m-0 text-base font-semibold outline-none"
          onKeyDown={(e) => {
            if (e.key !== 'ArrowDown' || !(row || down)) return;
            e.preventDefault();
            toRow();
          }}
        >
          {page ? activity || followUp : 'Usine'}
          {activity && waiting > 0 && `, ${waiting} pour toi`}
          {oldest && !offline && (
            <span className="font-normal text-muted-foreground">
              {waiting > 1 && ', le premier'} depuis <Since at={oldest} skew={skew} />
            </span>
          )}
        </h1>
        {views.length > 1 && (
          <nav aria-label="Vues de l’usine" className="flex flex-wrap gap-1">
            {views.map(({ id, name, count, label }) => (
              <Button
                key={id}
                variant="ghost"
                aria-current={view === id || undefined}
                className="rounded-none -outline-offset-2 aria-[current]:text-foreground aria-[current]:shadow-[inset_0_-2px_var(--foreground)]"
                onClick={() => show(id)}
              >
                {name}
                {!!count && (
                  <>
                    <span aria-hidden="true" className="tabular-nums">{count}</span>
                    <span className="sr-only"> {label}</span>
                  </>
                )}
              </Button>
            ))}
          </nav>
        )}
        {own && (
          <Button variant="outline" className="ml-auto" aria-pressed={view === 'new'} onClick={() => show('new')}>
            Nouveau travail
          </Button>
        )}
      </header>
      {!studied && due > 0 && (
        <section aria-label="Améliorations à suivre" className="my-3 text-sm">
          <p>Pour suivre ces décisions, lance <code>fleet order study</code> dans le terminal du propriétaire.</p>
          <ul className="mt-2 list-disc pl-5">
            {reviews.map(({ title, id }) => <li key={id}>{title} ({id})</li>)}
          </ul>
        </section>
      )}
      <div role="status" className="empty:hidden">
        {!page && !orders.failure && <p className="my-6 text-muted-foreground">Lecture des ordres…</p>}
        {orders.failure && (
          <StatusLabel as="p" tone="warning" className="my-3">
            {orders.failure}.{page && ` Les ordres continuent, cette page date ${dated('de', page.at, now)}.`}
          </StatusLabel>
        )}
      </div>
      <div className={cn('pb-10', !listed && 'max-w-[44rem] pt-6')}>{body}</div>
    </section>
  );
}
