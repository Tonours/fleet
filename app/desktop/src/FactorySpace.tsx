import { Activity, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { ToolLine, ToolMenu } from '#components/tool-menu';
import { cn } from '#lib/utils';
import { useBack, type BackGesture } from './back';
import { threadOf } from './beside';
import { dateLabel, dated } from './board';
import { CallRow, Hearing } from './Call';
import { useLeftToSend } from './corrections';
import type { Member, Scope } from './desktop';
import { providerLabel, type DiscussionAction } from './Conversation';
import { dueReviews, improvementsOf, improvingOf, isHalted, isMine, ordersOf, outageOf, ranked, sinceOf, waitingIn, type OrderRow } from './factory';
import { Improvements } from './FactoryImproving';
import { OutagePage, OutageRow } from './FactoryOutage';
import { Project } from './Project';
import { ProjectLearnt } from './ProjectLearnt';
import { asks, briefly, detailed, flowOf, leftOf, markSays, optionalOf, stateOf, type Step, type StepPhase } from './flow';
import type { Onward } from './Margin';
import { NewWork, useLaunch } from './NewWork';
import { asideOf } from './Objection';
import { withAside } from './settle';
import { githubStaleAt } from './lonePull';
import { Marks, PullButton, Since } from './OrderFlow';
import { OrderOutcome } from './OrderOutcome';
import { Sheet, type SheetQuestion } from './Sheet';
import { SheetMount } from './sheetMount';
import { useOrder, type Orders } from './useOrders';
import type { Waiting } from './waiting';

function Merge({ scope, pr }: { scope: Scope; pr: NonNullable<OrderRow['pr']> }) {
  return useLeftToSend(scope, pr.url) ? <span>À renvoyer</span> : <PullButton pr={pr} merge short />;
}

type View = 'open' | 'closed' | 'new';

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
  /** From a page of this space, where closing it leads back. */
  here?: boolean;
  /** It has just started: its sheet comes from under its sentence. */
  starts?: boolean;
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
  /** Resolves actionable questions belonging to an order, to answer directly inside its sheet. */
  question?: Omit<SheetQuestion, 'items'> & { of: (order: OrderRow) => readonly Waiting[] };
  /** Opens the terminal of the agent of an order. */
  work: (thread?: string) => (() => void) | undefined;
  /** The order in hand that shows. None when its owner is there for all of them. */
  order?: string;
  /** Every one that they have in hand. */
  held: readonly string[];
  /** The link that led here last. */
  aim?: Aim;
  /** Opens an order from what tells of it. */
  open: (id: string) => void;
  /** The owner launched this one, under this name. They can have left the page that asked for it. */
  started: (id: string, name: string, left: boolean) => void;
  /** The owner leaves the order that shows for the others. */
  chose: () => void;
  /** Where they go from the one that shows, once it is merged. */
  onward: Onward;
  /** The page of an order shows. */
  arrived: (page: HTMLElement) => void;
  /** Whether the page of a new order shows. */
  creates: (shows: boolean) => void;
  names: (project?: string) => void;
  /** The order that was asked for and could not be read, or none. */
  loses: (id?: string) => void;
  /** What stands in the place of its sheet, under its name. */
  missing?: { name: string; page: ReactNode };
  /** Speaks of an order to the Chief. */
  talk?: DiscussionAction;
  /** The one that has just started is read: its sheet takes the whole window. */
  begins: (aim: Aim) => void;
  /** Fleet has what the owner wrote to an agent. */
  onSent: () => void;
}

/** The lines slide to their new place when their order changes. Nothing moves at the first drawing, nor behind a sheet. */
function useSlide(ids: string, shown: boolean) {
  const list = useRef<HTMLUListElement>(null);
  const places = useRef(new Map<string, number>());
  useLayoutEffect(() => {
    const before = places.current;
    places.current = new Map();
    if (!shown) return;
    const base = list.current?.offsetTop ?? 0;
    const rows = [...(list.current?.querySelectorAll<HTMLElement>('[data-order]') ?? [])];
    places.current = new Map(rows.map((row) => [row.dataset.order!, row.offsetTop - base]));
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    for (const row of rows) {
      const top = row.offsetTop - base;
      const from = before.get(row.dataset.order!);
      if (from !== undefined && from !== top)
        row.animate([{ translate: `0 ${from - top}px` }, { translate: 'none' }], { duration: 200, easing: 'cubic-bezier(0.2, 0, 0, 1)' });
    }
  }, [ids, shown]);
  return list;
}

/** The sheet of a work in hand stays as its owner left it while they read another one. */
function Kept({ shows, children }: { shows: boolean; children: ReactNode }) {
  const [last, keep] = useState(children);
  const [visit, bump] = useState(0);
  const [was, setWas] = useState(shows);
  if (shows !== was) {
    setWas(shows);
    if (shows) bump((n) => n + 1);
  }
  if (shows && children !== last) keep(children);
  return (
    <SheetMount value={shows ? visit : -1}>
      <Activity mode={shows ? 'visible' : 'hidden'}>
        <Hearing hears={shows}>{shows ? children : last}</Hearing>
      </Activity>
    </SheetMount>
  );
}

/** The factory: every order on one line, and each one on its sheet. The daemon alone moves an order, and this space follows it. */
export function Factory({ scope, connection, orders, shown, answer, question, work, order, held, aim, open: opens, started, chose, onward, arrived, creates, names, loses, missing, talk, begins, onSent }: Props) {
  const { page, past, skew } = orders;
  const [chosen, setView] = useState<View>('open');
  const [line, setLine] = useState<string>();
  /** The one that shows. It stays while another space does, as long as its owner has it in hand. */
  const [on, follow] = useState(order);
  const next = shown ? order : held.find((id) => id === on);
  if (next !== on) follow(next);
  const [followed, setFollowed] = useState<Aim>();
  if (aim !== followed) {
    setFollowed(aim);
    if (aim && !aim.here) setLine(undefined);
    if (aim?.create) setView('new');
    else if (aim && (aim.starts || !aim.id)) setView('open');
  }
  /** The link that led to it. */
  const came = aim?.id === on ? aim : undefined;
  const now = scope.board.at;
  const offline = !connection;
  /** What the owner may do here, and not only see. */
  const acts = !!scope.board.desktop.lines;
  /** A project can stop taking orders while one of its own goes on. */
  const own = acts && !!page?.projects.length;
  const study = acts ? page?.study : undefined;
  const studied = study && (own || study.last || study.unread > 0 || study.improvements.length || study.diagnostics) ? study : undefined;
  const reviews = dueReviews(page?.study, now);
  const due = reviews.length;
  const projects = acts && page ? [...new Set([
    ...page.projects,
    ...page.open.map((one) => one.project),
    ...past.rows.map((one) => one.project),
    ...(study?.improvements.map((one) => one.target) ?? []),
    ...Object.keys(study?.last?.projects ?? {}),
  ])] : [];
  const proposed = study?.improvements.filter(({ state }) => state === 'open').length ?? 0;
  const lineProposals = (name: string) => (page?.lessons?.[name] ?? 0) + (page?.blockedLessons?.[name] ?? 0);
  const lessons = (page?.projects ?? []).reduce((all, name) => all + lineProposals(name), 0);
  /** What a view shows can leave while it is open. */
  const there = { open: true, closed: past.rows.length > 0, new: own };
  const view = !page || there[chosen] ? chosen : 'open';
  const open = ranked(page?.open ?? []);
  const failure = outageOf(open);
  const [oldest] = [...(failure ? [failure.since] : []), ...open.filter(isMine).map(sinceOf)].sort((a, b) => a - b);
  const members = scope.board.desktop.missions.flatMap((mission) => mission.members);
  const improving = improvingOf(page, scope.board);
  const waiting = waitingIn(page, scope.board);
  const activity = [open.length && ordersOf(open.length), improving.length && improvementsOf(improving.length)].filter(Boolean).join(' et ');
  const followUp = due ? `${due} décision${due > 1 ? 's' : ''} pour toi` : 'Rien en cours';
  const had = view === 'closed' ? past.rows : open;
  const listed = view === 'open' || view === 'closed';
  /** The outage comes before every order of the list. */
  const outage = view === 'open' ? failure : undefined;
  const its = page && on ? [...open, ...past.rows].find(({ id }) => id === on) : undefined;
  /** An older one, that a link leads to: its own reading gives its line. */
  const older = page && !its ? on : undefined;
  const { read, lost, sure } = useOrder(scope, shown ? connection : null, page && on, !older, `${page?.mark ?? its?.movedAt}|${orders.acted}`, held);
  /** It shows as it was read last, and can be over: what its owner could do of it waits until it is read again. */
  const recalled = !!older && !sure;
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
  const asideMap = asideOf(scope).use();
  const listing = its ?? (older && read ? withAside(read.order, asideMap) : undefined);
  const row = listing && detailed(listing, read?.order);
  /** The other work is read again without a move of the order: the later of the two readings tells it. */
  const crossed = read && page && Date.parse(read.at) > Date.parse(page.at) ? read.order : row;
  /** The hour of its line, once the reading that gives it is not the last one or GitHub is silent on its PR. */
  const late = older
    ? recalled
      ? read?.at
      : undefined
    : offline || orders.failure
      ? page?.at
      : row?.pr
        ? githubStaleAt(scope.board)
        : undefined;
  /** Until the one that has just started is read, the page around its sentence stays. */
  const whole = !!(row || gone || (awaited && !came?.starts));
  /** Only a visit to the Chief while a started order is still being read keeps that page; a focus left by Back does not. */
  const turned = useRef(false);
  const begun = useRef<Aim>(undefined);
  useEffect(() => {
    turned.current = false;
    if (!shown || whole || !came?.starts) return;
    const visit = ({ target }: Event) => {
      if (target instanceof Element && target.closest('#main-pane')) turned.current = true;
    };
    addEventListener('focusin', visit, { capture: true, passive: true });
    addEventListener('pointerdown', visit, { capture: true, passive: true });
    return () => {
      removeEventListener('focusin', visit, { capture: true });
      removeEventListener('pointerdown', visit, { capture: true });
    };
  }, [shown, whole, came]);
  useLayoutEffect(() => {
    if (!shown || !whole || !came?.starts || begun.current === came) return;
    begun.current = came;
    /** Who turned to the Chief while it was read keeps their page. */
    if (turned.current) chose();
    else begins(came);
  }, [shown, whole, came, begins]);
  /** The sheets that are drawn: the one that shows and those of the works in hand that their owner opened. */
  const [drawn, draw] = useState<readonly string[]>([]);
  const sheets = drawn.filter((id) => held.includes(id));
  if (row && !sheets.includes(row.id)) sheets.push(row.id);
  if (sheets.length !== drawn.length || sheets.some((id, i) => id !== drawn[i])) draw(sheets);
  const lines = had.filter((one) => !outage?.held.includes(one));
  const list = useSlide([view, ...lines.map(({ id }) => id), 'outage', ...(outage?.held ?? []).map(({ id }) => id)].join(), shown && !whole);
  const threadOfOrder = ({ threadId, project, slug }: OrderRow) =>
    threadId ?? threadOf(`${project}/${slug}`, scope.board.desktop.missions) ?? undefined;
  const memberOf = (order: OrderRow): Member | undefined => {
    const id = threadOfOrder(order);
    return id ? members.find((member) => member.id === id) : undefined;
  };
  const byOf = (order: OrderRow) => {
    const harness = memberOf(order)?.pane?.harness;
    return harness ? providerLabel(harness) : 'Son agent';
  };
  const show = (next: View) => {
    setView(next);
    chose();
  };
  const project = acts && line && !on ? line : undefined;
  const writes = view === 'new' && !on && !project;
  useLayoutEffect(() => names(project), [project]);
  const fromProject = () => {
    flushSync(() => setLine(undefined));
    (root.current?.querySelector<HTMLButtonElement>('[data-projects]') ?? heading.current)?.focus();
  };
  /** Leaves over the plain ground of `#factory-pane` without building a hidden list or project at gesture start (M4). */
  const innerPeek = (frontSelector: string): BackGesture => ({
    kind: 'page',
    peek: () => ({
      open() {
        if (matchMedia('(min-width: 75rem)').matches) return null;
        const container = root.current?.parentElement;
        if (!container) return null;
        const front = container.querySelector<HTMLElement>(frontSelector);
        if (!front) return null;
        return { container, front, under: null };
      },
      close() {},
    }),
  });
  useBack(shown && !!project, fromProject, false, innerPeek('[data-part=project]'));
  useLayoutEffect(() => creates(writes), [writes]);
  useBack(shown && writes, () => show('open'));
  const heading = useRef<HTMLHeadingElement>(null);
  /** The keys go on from the first line when the one that had the focus is gone. */
  const toFirst = () => (list.current?.querySelector<HTMLElement>('[data-item]') ?? heading.current)?.focus();
  /** From a sheet back to the page of this space that led to it, on its line when it still has one. */
  const up = () => {
    const selector = `[data-order="${CSS.escape(on!)}"] [data-item]`;
    flushSync(chose);
    const page = root.current?.parentElement?.querySelector<HTMLElement>('[data-part=project]');
    const own = page
      ? page.querySelector<HTMLElement>(`[data-work="${CSS.escape(on!)}"] [data-item]`) ?? page.querySelector('h1')
      : list.current?.querySelector<HTMLElement>(selector);
    if (own) own.focus();
    else toFirst();
  };
  /** Who comes from elsewhere goes back there. */
  const back = came?.here ? up : undefined;
  const root = useRef<HTMLElement>(null);
  const launch = useLaunch(scope, (id, name) => {
    orders.act();
    const form = root.current?.querySelector('[data-part=begin]');
    /** Who reads something else by then, or turned to the Chief, keeps their page. */
    const left = !form?.getClientRects().length || !!document.activeElement?.closest('#main-pane');
    if (form) root.current!.scrollTo(0, 0);
    flushSync(() => {
      if (form) setView('open');
      started(id, name, left);
    });
    if (document.activeElement === document.body) heading.current!.focus();
  });
  const outages = useRef<HTMLElement>(null);
  /** To what holds the orders, whole when the page has room for it. */
  const toCause = () => {
    outages.current?.scrollIntoView({ block: 'nearest' });
    outages.current?.querySelector('h2')?.focus({ preventScroll: true });
  };
  const toOutage = () => {
    flushSync(() => show('open'));
    toCause();
  };
  /** A link that names no order leads there. */
  useLayoutEffect(() => {
    if (aim && !aim.id && !aim.create) toCause();
  }, [aim]);
  /** The outage can end with the focus on what tells it. */
  const leaves = useCallback((el: HTMLElement | null) => () => {
    if (el?.contains(document.activeElement)) queueMicrotask(() => document.activeElement === document.body && toFirst());
  }, []);

  function key(e: KeyboardEvent) {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !(e.target instanceof HTMLElement) || !e.target.matches('[data-item]')) return;
    const names = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-item]')];
    const at = names.indexOf(e.target);
    const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: names.length - 1 }[e.key];
    if (to !== undefined) names[Math.max(0, Math.min(names.length - 1, to))].focus();
    else if (e.key === 'ArrowRight') e.target.click();
    else return;
    e.preventDefault();
  }

  const views: { id: View; name: string }[] = [
    { id: 'open', name: 'En cours' },
    ...(there.closed ? [{ id: 'closed' as const, name: 'Terminés' }] : []),
  ];
  const notice = badge(lessons + proposed, due);

  const failed = orders.failure && (
    <StatusLabel as="p" tone="warning" className="my-3">
      {orders.failure}.{page && ` Les ordres continuent, cette page date ${dated('de', page.at, now)}.`}
    </StatusLabel>
  );
  const unread = (
    <div role="status" className="empty:hidden">
      {row && !offline && failed}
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

  const inProject = {
    scope, offline, now, acted: orders.act, agent: work, learning: page?.learning === true,
    started: (id: string, name: string) => started(id, name, true),
    going: improving.map(({ one }) => one.id),
    opens: (id: string, knownOrder?: boolean) => knownOrder || [...open, ...past.rows].some((one) => one.id === id) ? () => opens(id) : undefined,
  };
  let body: ReactNode = null;
  if (awaited) body = <p className="appear my-6 text-muted-foreground [animation-delay:300ms] [animation-fill-mode:backwards]">{offline ? `L’ordre ${older} sera lu au prochain relevé.` : 'Lecture de l’ordre…'}</p>;
  else if (page && listed && !had.length && improvements)
    body = (
      <>
        {unread}
        {improvements}
      </>
    );
  else if (page && listed && !had.length)
    body = (
      <>
        {unread}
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
  else if (page && listed) {
    /** The name of an order, which opens it. Its step is said where its marks are drawn. */
    const named = (one: OrderRow, step: Step) => (
      <button type="button" data-item className="order-pick" onClick={() => opens(one.id)}>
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
        {!row && unread}
        <ul ref={list} aria-label="Ordres" className="order-rows" onKeyDown={key}>
          {lines.length > 0 && (
            <li aria-hidden className="order-row order-heads">
              <span>Ordre</span>
              <span className="order-marks">{['Plan', 'Code', 'Contrôles', 'Relecture', 'Fusion'].map((name) => <span key={name}>{name}</span>)}</span>
              <span>{view === 'open' ? 'Maintenant' : 'Issue'}</span>
            </li>
          )}
          {outage && <OutageRow ref={leaves} outage={outage} open={toOutage} skew={skew} offline={offline} />}
          {/* One array for both: an order that goes from one part to the other keeps the focus on its name. */}
          {[...lines.map((one) => {
            const flow = flowOf(one);
            const { word, mark, act } = stateOf(one, byOf(one), memberOf(one));
            const mine = one.who === 'owner';
            const asked = mine && asks(one) ? answer(threadOfOrder(one)) : undefined;
            const reach = asked && (question?.of(one).length ? () => opens(one.id) : asked);
            const left = leftOf(one);
            const note = one.closedAt === null ? left.length > 0 && { tone: left[0].tone, words: briefly(left) } : optionalOf(one);
            return (
              <li key={one.id} data-order={one.id} className="order-row">
                {named(one, flow.steps[Math.min(flow.at, 4)])}
                {note && (
                  <StatusLabel tone={note.tone} className={cn('order-optional', !note.tone && 'text-muted-foreground')}>
                    {note.words}
                  </StatusLabel>
                )}
                <Marks flow={flow} ask={asks(one)} />
                <span className="order-doing">
                  {/* What the owner can do at once says more than the state. */}
                  {act === 'Fusionner' && one.pr ? (
                    <Merge scope={scope} pr={one.pr} />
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
            const { steps, at } = flowOf(one);
            return (
              <li key={one.id} data-order={one.id} data-halted className="order-row">
                {named(one, steps[at])}
              </li>
            );
          })]}
        </ul>
        {view === 'closed' && past.next && (
          <div className="mt-1 flex flex-wrap items-center gap-3">
            <Button variant="ghost" className="-ml-3" aria-disabled={orders.busy || offline} during="Lecture…" onClick={orders.more}>
              Plus anciens
            </Button>
            {orders.moreFailure && (
              <StatusLabel as="p" tone="warning" role="alert" data-part="more-error" className="m-0 text-sm/5">
                Impossible de charger les ordres plus anciens ({orders.moreFailure.toLowerCase()}).
              </StatusLabel>
            )}
          </div>
        )}
        {improvements}
        {outage && (
          <>
            <p role="status" className="sr-only">
              La commande de Fleet ne se lance plus.
            </p>
            <OutagePage
              ref={(page) => {
                outages.current = page;
                return leaves(page);
              }}
              outage={outage}
              target={scope.target}
              now={now}
              up={() => list.current?.querySelector<HTMLElement>('[data-outage] [data-item]')?.focus()}
            />
          </>
        )}
      </>
    );
  } else if (page && view === 'new')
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
    <>
      <section
        ref={root}
        aria-label="Usine"
        data-part="factory"
        hidden={!!(row || gone || project)}
        // Without a connection, nothing says that it still goes on.
        data-offline={offline || undefined}
        className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none] data-offline:**:data-[part=turning]:animate-none"
      >
        <header data-part="factory-head">
          <h1
            ref={heading}
            tabIndex={-1}
            className="m-0 text-base font-semibold outline-none"
            onKeyDown={(e) => {
              const first = list.current?.querySelector<HTMLElement>('[data-item]');
              if (e.key !== 'ArrowDown' || !first) return;
              e.preventDefault();
              first.focus();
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
          {(views.length > 1 || projects.length > 0) && (
            <nav aria-label="Vues de l’usine" className="flex flex-wrap gap-1">
              {views.map(({ id, name }) => (
                <Button
                  key={id}
                  variant="ghost"
                  aria-current={view === id || undefined}
                  className="rounded-none -outline-offset-2 aria-[current]:text-foreground aria-[current]:shadow-[inset_0_-2px_var(--foreground)]"
                  onClick={() => show(id)}
                >
                  {name}
                </Button>
              ))}
              {projects.length > 0 && (
                <ToolMenu side="bottom" align="start" trigger={
                  <Button data-projects variant="ghost" className="-outline-offset-2">
                    Projets{notice.count > 0 && <><span aria-hidden="true">{notice.count}</span><span className="sr-only"> {notice.label}</span></>}
                  </Button>
                }>
                  {projects.map((name) => {
                    const proposals = lineProposals(name) + (study?.improvements.filter((one) => one.state === 'open' && one.target === name).length ?? 0);
                    const decisions = reviews.filter((one) => one.target === name).length;
                    const { label } = badge(proposals, decisions);
                    return <ToolLine key={name} tool={{ label: name, detail: label || undefined, open: () => (chose(), setLine(name)) }} />;
                  })}
                </ToolMenu>
              )}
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
          {failed}
        </div>
        <div className={cn('pb-10', !listed && 'max-w-[44rem] pt-6')}>
          {body}
          {!projects.length && studied && view === 'open' && <ProjectLearnt {...inProject} project="" study={studied} />}
        </div>
      </section>
      {line && acts && (
        <Activity mode={project ? 'visible' : 'hidden'}>
          <Project key={line} {...inProject} project={line} back={fromProject} study={studied}
            open={open.filter((one) => one.project === line)} closed={past.rows.filter((one) => one.project === line)}
            more={past.next ? () => { flushSync(() => { setLine(undefined); show('closed'); }); toFirst(); } : undefined}
            by={byOf} member={memberOf}>
            {failed}
          </Project>
        </Activity>
      )}
      {whole && !row && <CallRow here="sheet" />}
      {sheets.map((id) => {
        const active = id === row?.id;
        const carried = active && row && question ? question.of(row) : [];
        return (
        <Kept key={id} shows={active}>
          {active && row && listing && (
            <Sheet
              scope={scope}
              order={row}
              full={read?.order}
              crossed={crossed ?? row}
              outcome={acts && page?.learning && row.closedAt !== null && read?.order.learning && (
                <OrderOutcome scope={scope} order={row} record={read.order.learning} offline={offline || recalled || !!lost} acted={orders.act} />
              )}
              listing={listing}
              state={stateOf(row, byOf(row), memberOf(row))}
              member={memberOf(row)}
              by={byOf(row)}
              now={now}
              skew={skew}
              offline={offline}
              late={late}
              lost={!!lost}
              shown={shown}
              recalled={recalled}
              answer={answer(threadOfOrder(row))}
              question={question ? { ...question, items: carried } : undefined}
              blocked={failure && isHalted(row) ? toOutage : undefined}
              work={work(threadOfOrder(row))}
              start={own ? () => (setLine(undefined), show('new')) : undefined}
              up={back}
              upGesture={back ? innerPeek(`[data-sheet-id="${CSS.escape(row.id)}"]`) : undefined}
              onward={onward}
              aim={came}
              arrived={arrived}
              talk={talk}
              acted={orders.act}
              onSent={onSent}
            >
              {unread}
            </Sheet>
          )}
        </Kept>
        );
      })}
      {gone && missing && (
        <section aria-label="Ordre" data-part="sheet" className="scroller h-full min-w-0 bg-none wrap-anywhere">
          <article ref={lacks} aria-label="Ordre introuvable" className="order-one grid-cols-1">
            <div className="order-sheet max-w-[calc(var(--line)+2*var(--inset))]">
              <header className="order-head">
                <div data-part="name">
                  <h1 tabIndex={-1} className="outline-none">{missing.name}</h1>
                  <p>
                    <b>Introuvable</b>
                    <span>{dated('à', now, now)}</span>
                  </p>
                </div>
                {unread}
              </header>
              {missing.page}
            </div>
          </article>
        </section>
      )}
    </>
  );
}
