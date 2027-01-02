import { Activity, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { StatusLabel } from '#components/status-label';
import { dated } from './board';
import { threadOf } from './beside';
import { CallRow, Hearing } from './Call';
import { providerLabel, type DiscussionAction } from './Conversation';
import type { Member, Scope } from './desktop';
import { isHalted, outageOf, ranked, type OrderRow } from './factory';
import { detailed, stateOf, type StepPhase } from './flow';
import { githubStaleAt } from './lonePull';
import type { Onward } from './Margin';
import { asideOf } from './Objection';
import { OrderOutcome } from './OrderOutcome';
import { withAside } from './settle';
import { Sheet, type SheetQuestion } from './Sheet';
import { SheetMount } from './sheetMount';
import { useOrder, type Orders } from './useOrders';
import type { Waiting } from './waiting';

/** An order that a link leads to, on one of its steps when it names one, else what comes first. Each use of the link is another one. */
export interface Aim {
  id: string;
  step?: StepPhase;
  /** It has just started: its sheet comes from under its sentence. */
  starts?: boolean;
}

interface Props {
  scope: Scope;
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null;
  orders: Orders;
  /** The order sheet space is on screen. */
  shown: boolean;
  /** A newly started order is still being read beside the Chief, so `#order-pane` is hidden until it arrives. */
  starting?: boolean;
  /** Leads to the question that the agent of an order asks, when it waits for an answer. */
  answer: (thread?: string) => (() => void) | undefined;
  /** Resolves actionable questions belonging to an order, to answer directly inside its sheet. */
  question?: Omit<SheetQuestion, 'items'> & { of: (order: OrderRow) => readonly Waiting[] };
  /** Opens the terminal of the agent of an order. */
  work: (thread?: string) => (() => void) | undefined;
  /** The order in hand that shows. */
  order?: string;
  /** Every one that they have in hand. */
  held: readonly string[];
  /** The link that led here last. */
  aim?: Aim;
  /** Opens the page of a project. */
  onProject?: (project: string) => void;
  /** Opens the outage page when Fleet's command does not run. */
  toOutage: () => void;
  /** Opens the page of a new work. */
  toNew?: () => void;
  /** Returns to the linked page that opened this sheet, when one did. */
  up?: () => void;
  /** Label of the linked page that `up` returns to. */
  upLabel?: string;
  /** The project whose page `up` returns to, when it is one. */
  upProject?: string;
  /** Where they go from the one that shows, once it is merged. */
  onward: Onward;
  /** The page of an order shows. */
  arrived: (page: HTMLElement) => void;
  /** The order that was asked for and could not be read, or none. */
  loses: (id?: string) => void;
  /** What stands in the place of its sheet, under its name. */
  missing?: { name: string; page: ReactNode };
  /** Speaks of an order to the Chief. */
  talk?: DiscussionAction;
  /** The one that has just started is read: its sheet takes the whole window. */
  begins: (aim: Aim) => void;
  /** The owner turned to the Chief while a newly started order was still being read. */
  stayedWithChief: () => void;
  /** Fleet has what the owner wrote to an agent. */
  onSent: () => void;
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

/** Keeps the open order sheets mounted in `#order-pane`, reads older orders on demand, and handles launch arrival. */
export function OrderSheets({
  scope,
  connection,
  orders,
  shown,
  starting = false,
  answer,
  question,
  work,
  order,
  held,
  aim,
  onProject,
  toOutage,
  toNew,
  up,
  upLabel,
  upProject,
  onward,
  arrived,
  loses,
  missing,
  talk,
  begins,
  stayedWithChief,
  onSent,
}: Props) {
  const { page, past, skew } = orders;
  /** The one that shows. It stays while another space does, as long as its owner has it in hand. */
  const [on, follow] = useState(order);
  const next = shown ? order : held.find((id) => id === on);
  if (next !== on) follow(next);
  /** The link that led to it. */
  const came = aim?.id === on ? aim : undefined;
  const now = scope.board.at;
  const offline = !connection;
  const acts = !!scope.board.desktop.lines;
  const open = ranked(page?.open ?? []);
  const failure = outageOf(open);
  const members = scope.board.desktop.missions.flatMap((mission) => mission.members);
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
  const awaited = (!!on && !page && !orders.failure) || (!!older && !read && !lost);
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
    turned.current = !!document.activeElement?.closest('#main-pane');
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
    if (turned.current) stayedWithChief();
    else begins(came);
  }, [shown, whole, came, begins, stayedWithChief]);
  /** The sheets that are drawn: the one that shows and those of the works in hand that their owner opened. */
  const [drawn, draw] = useState<readonly string[]>([]);
  const sheets = drawn.filter((id) => held.includes(id));
  if (row && !sheets.includes(row.id)) sheets.push(row.id);
  if (sheets.length !== drawn.length || sheets.some((id, i) => id !== drawn[i])) draw(sheets);

  const threadOfOrder = ({ threadId, project, slug }: OrderRow) =>
    threadId ?? threadOf(`${project}/${slug}`, scope.board.desktop.missions) ?? undefined;
  const memberOf = (one: OrderRow): Member | undefined => {
    const id = threadOfOrder(one);
    return id ? members.find((member) => member.id === id) : undefined;
  };
  const byOf = (one: OrderRow) => {
    const harness = memberOf(one)?.pane?.harness;
    return harness ? providerLabel(harness) : 'Son agent';
  };

  const failed = orders.failure && (
    <StatusLabel as="p" tone="warning" className="my-3">
      {orders.failure}.{page && ` Les ordres continuent, cette page date ${dated('de', page.at, now)}.`}
    </StatusLabel>
  );
  const unread = (
    <div role="status" className="empty:hidden">
      {!offline && failed}
      {lost && !offline && (
        <StatusLabel as="p" tone="warning" className="mt-3 mb-0">
          {older ? `L’ordre ${older} n’a pas pu être lu` : lost}
          {read && `. Le journal et les remarques datent ${dated('de', read.at, now)}.`}
        </StatusLabel>
      )}
    </div>
  );

  return (
    <>
      {whole && !row && <CallRow here="sheet" />}
      {awaited && !came?.starts && (
        <section aria-label="Ordre" data-part="sheet" tabIndex={-1} className="column scroller h-full min-w-0 outline-none wrap-anywhere [overflow-anchor:none]">
          <p className="appear my-6 text-muted-foreground [animation-delay:300ms] [animation-fill-mode:backwards]">
            {offline && older ? `L’ordre ${older} sera lu au prochain relevé.` : 'Lecture de l’ordre…'}
          </p>
          {!page && failed}
        </section>
      )}
      {!row && !awaited && !gone && orders.failure && on && (
        <section aria-label="Ordre" data-part="sheet" className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]">
          <div className="my-6">{failed}</div>
        </section>
      )}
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
                shown={shown && !starting}
                recalled={recalled}
                answer={answer(threadOfOrder(row))}
                question={question ? { ...question, items: carried } : undefined}
                blocked={failure && isHalted(row) ? toOutage : undefined}
                work={work(threadOfOrder(row))}
                onProject={onProject ? () => onProject(row.project) : undefined}
                start={toNew}
                up={up}
                upLabel={upLabel}
                upProject={upProject}
                onward={onward}
                aim={starting ? undefined : came}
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
