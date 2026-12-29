import { CircleCheck, CircleDashed, TriangleAlert } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Disclosure } from '#components/disclosure';
import { Dot } from '#components/dot';
import { Rail } from '#components/rail';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import { dated, dateLabel, failureOf, failures } from './board';
import type { Scope } from './desktop';
import { exchange } from './dialogue';
import {
  axes,
  factText,
  fails,
  groups,
  isGiven,
  mover,
  phases,
  pieceName,
  say,
  severity,
  span,
  stations,
  took,
  type FullOrder,
  type OrderPage,
  type OrderRow,
  type Piece,
  type Standing,
  type Station,
} from './factory';
import { Acts, LineEditor, NewOrder } from './FactoryLine';
import { Studied } from './FactoryStudy';
import { WebLink } from './WebLink';

/** How soon a reading that failed is tried again, and how often a daemon that cannot tell of a change is asked. */
const again = 20_000;
/** Between two readings that the daemon answers when something changed, so that a busy factory is not a loop. */
const breath = 250;

const standings: Record<Standing, { Icon: typeof CircleCheck; sign: string; says?: string }> = {
  given: { Icon: CircleCheck, sign: 'text-success' },
  declared: { Icon: CircleCheck, sign: 'text-success', says: 'dit par l’agent' },
  waiting: { Icon: CircleDashed, sign: 'text-muted-foreground' },
  unread: { Icon: CircleDashed, sign: 'text-muted-foreground', says: 'à relire' },
  missing: { Icon: CircleDashed, sign: 'text-muted-foreground' },
};

/** What an order is about, for want of a title once its work is pruned. */
const titleOf = (order: OrderRow) => order.title ?? order.slug;
/** Nothing after a title says twice that it is the owner's turn: the group does. */
const stateOf = (order: OrderRow) =>
  order.closedAt !== null || order.who === 'owner' ? phases[order.phase] : `${phases[order.phase]} · ${mover(order)}`;

/** Two lists of closed orders, the newer reading of each one kept. */
const joined = (first: OrderRow[], then: OrderRow[]) => [
  ...first,
  ...then.filter(({ id }) => !first.some((row) => row.id === id)),
];

const entry =
  'grid w-full cursor-pointer gap-1 rounded-sm px-3 py-2.5 text-left hover:bg-accent focus-visible:bg-surface-strong aria-[current]:bg-secondary';

function Line({ order, now, chosen, choose }: { order: OrderRow; now: string; chosen: boolean; choose: () => void }) {
  return (
    <li>
      <button
        type="button"
        aria-current={chosen || undefined}
        onClick={choose}
        className={entry}
      >
        <span className="line-clamp-2 text-sm/5 font-medium">{titleOf(order)}</span>
        <span className="flex items-baseline justify-between gap-3 text-xs/5 text-muted-foreground">
          <span className="min-w-0 truncate">{stateOf(order)}</span>
          <span className="shrink-0 tabular-nums">{dateLabel(order.closedAt ?? order.createdAt, now)}</span>
        </span>
      </button>
    </li>
  );
}

function Proof({ piece, quiet }: { piece: Piece; quiet: boolean }) {
  const { Icon, sign, says } = fails(piece) ? { Icon: TriangleAlert, sign: 'text-warning', says: undefined } : standings[piece.state];
  return (
    <li className="grid grid-cols-[1rem_minmax(0,1fr)] gap-x-2 text-sm/5">
      <Icon aria-hidden className={cn('mt-0.5 size-4', sign)} />
      <span className={quiet ? 'text-muted-foreground' : undefined}>
        {pieceName(piece.name)}
        {isGiven(piece) && <span className="sr-only"> · acquis</span>}
        {says && !quiet && <span className="text-muted-foreground"> · {says}</span>}
      </span>
      {/* What the agent wrote of its own piece is long, and in its own words: the PR has it. */}
      {!isGiven(piece) && !quiet && piece.why && (
        <span className="col-start-2 text-muted-foreground">{say(piece.why)}</span>
      )}
    </li>
  );
}

function Step({ station, last }: { station: Station; last: boolean }) {
  return (
    <Rail
      mark={station.state}
      name={station.name}
      last={last}
      aside={
        station.ms !== undefined && (
          <span className="shrink-0 text-xs/5 text-muted-foreground tabular-nums">{span(station.ms)}</span>
        )
      }
    >
      {station.pieces.length > 0 && (
        <ul className="m-0 grid list-none gap-1.5 p-0">
          {station.pieces.map((piece) => (
            <Proof key={piece.name} piece={piece} quiet={station.state === 'next' && !isGiven(piece)} />
          ))}
        </ul>
      )}
    </Rail>
  );
}

function Detail({ order, now, acts }: { order: FullOrder; now: string; acts?: ReactNode }) {
  const counts = took(order.tally);
  const reviews = order.reviews.filter(({ findings, questions, notReviewed }) => findings?.length || questions?.length || notReviewed?.length);
  // A look that changed nothing is no step of the order.
  const facts = order.facts.filter(({ kind, phase }) => kind !== 'pull' || phase).reverse();
  const missing = order.phase === 'delivered' ? (order.missingAtMerge ?? []) : [];
  return (
    <article aria-label={titleOf(order)} className="grid content-start gap-6">
      <header className="grid gap-1.5">
        <h3 tabIndex={-1} className="m-0 text-lg/6 font-semibold text-balance outline-none">
          {titleOf(order)}
        </h3>
        <p className="m-0 text-sm/5 text-muted-foreground">
          {order.project}/{order.slug}
          {order.pr && (
            <>
              {' · PR '}
              <WebLink href={order.pr.url} text={'#' + order.pr.number} />
            </>
          )}
          {' · '}
          {order.closedAt === null
            ? `commencé ${dated('à', order.createdAt, now)}`
            : `${order.phase === 'delivered' ? 'livré' : 'abandonné'} ${dated('à', order.closedAt, now)}`}
        </p>
      </header>

      {order.closedAt === null && (
        <p className="m-0 text-base text-foreground">
          {order.who === 'owner' ? (
            <StatusLabel tone="attention">{say(order.action)}.</StatusLabel>
          ) : (
            <>
              <span className="font-medium">{mover(order)}</span>
              <span className="text-muted-foreground"> · {say(order.action)}</span>
            </>
          )}
        </p>
      )}
      {acts}
      {missing.length > 0 && (
        <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
          Fusionné alors qu’il manquait encore ceci : {missing.map(pieceName).join(', ').toLowerCase()}.
        </StatusLabel>
      )}

      <ol aria-label="Étapes" className="m-0 list-none p-0">
        {stations(order).map((station, i, all) => (
          <Step key={station.phase} station={station} last={i === all.length - 1} />
        ))}
      </ol>

      <div>
        {reviews.map(({ axis, round, findings, questions, notReviewed, omitted }) => {
          const all = [...(findings ?? []), ...(questions ?? [])];
          const unread = notReviewed ?? [];
          const said = [
            all.length > 0 && `${all.length} ${all.length > 1 ? 'remarques' : 'remarque'}`,
            unread.length > 0 && `${unread.length} ${unread.length > 1 ? 'fichiers non lus' : 'fichier non lu'}`,
          ].filter(Boolean);
          return (
            <Disclosure
              key={axis}
              summary={`${axes[axis] ?? axis}${round ? `, tour ${round}` : ''} · ${said.join(', ')}`}
            >
              {all.map((one, i) => (
                <p key={i} className="text-sm/5 whitespace-pre-line">
                  <span className="font-medium">{severity(one.severity)}</span> · {one.text}
                </p>
              ))}
              {omitted > 0 && <p className="text-sm/5 text-muted-foreground">{omitted} de plus dans le rapport.</p>}
              {unread.length > 0 && (
                <p className="text-sm/5 break-words text-muted-foreground">
                  Non lu : {unread.slice(0, 20).join(', ')}
                  {unread.length > 20 && ` et ${unread.length - 20} de plus`}.
                </p>
              )}
            </Disclosure>
          );
        })}
        {counts.length > 0 && (
          <Disclosure summary="Ce que l’ordre a demandé">
            <ul className="m-0 grid list-none gap-1 p-0 text-sm/5">
              {counts.map((count) => (
                <li key={count}>{count}</li>
              ))}
            </ul>
          </Disclosure>
        )}
        <Disclosure summary="Journal">
          <ol className="m-0 grid list-none gap-1 p-0 text-sm/5">
            {facts.map((fact, i) => (
              <li key={i} className="flex items-baseline justify-between gap-3">
                <span>{factText(fact)}</span>
                {fact.at !== null && (
                  <span className="shrink-0 text-xs/5 text-muted-foreground tabular-nums">{dateLabel(fact.at, now)}</span>
                )}
              </li>
            ))}
            {order.earlier > 0 && <li className="text-muted-foreground">Le début du journal n’est pas affiché.</li>}
          </ol>
        </Disclosure>
      </div>
    </article>
  );
}

/** What the right side shows: an order, the line of a project, a request to write, or what the traces show. */
type Pick = { order: string } | { line: string } | 'new' | 'study';

interface Props {
  scope: Scope;
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null;
  close: () => void;
}

/**
 * The factory: the orders on the left, the line that one of them follows on the right. The daemon alone
 * moves an order. This window reads it again by itself, and keeps what it last read when a reading fails.
 */
export function Factory({ scope, connection, close }: Props) {
  const [page, setPage] = useState<OrderPage>();
  /** Every closed order read so far, the latest first, and where the older ones go on. */
  const [past, setPast] = useState<{ rows: OrderRow[]; next: string | null }>({ rows: [], next: null });
  const [picked, pick] = useState<Pick>();
  /** Counts what the owner did here, which is read at once. */
  const [acted, setActed] = useState(0);
  const [read, setRead] = useState<{ order: FullOrder; at: string }>();
  /** Each reading says its own failure: one that works does not hide the other. */
  const [failure, setFailure] = useState<string>();
  const [lost, setLost] = useState<string>();
  const [busy, setBusy] = useState(false);
  const detail = useRef<HTMLDivElement>(null);

  const all = page ? groups({ open: page.open, closed: past.rows }) : [];
  const right = picked ?? (all[0] && { order: all[0].rows[0].id });
  const chosen = typeof right === 'object' && 'order' in right ? right.order : undefined;
  const lineOf = typeof right === 'object' && 'line' in right ? right.line : undefined;
  /** What the owner may do here, and not only see. */
  const acts = !!scope.board.desktop.lines;
  /** A project can stop taking orders while one of its own goes on. */
  const own = acts && !!page?.projects.length;
  /** What the traces show, for the one who can act on it. */
  const study = acts ? page?.study : undefined;
  const proposed = study?.improvements.filter(({ state }) => state === 'open').length ?? 0;
  /** Changes when the chosen order does: it is then read at once. */
  const known = [...(page?.open ?? []), ...past.rows];
  const moved = page?.mark ?? known.find(({ id }) => id === chosen)?.movedAt;
  const why = (error: unknown) => failures[failureOf(error)] ?? 'Lecture impossible';

  // One reading at a time: a late answer never covers a newer one.
  useEffect(() => {
    if (!connection) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    /** The page that the window has. The daemon answers the next call as soon as it changes. */
    let after: string | undefined;
    const read = async () => {
      let wait = again;
      try {
        const reply = (await exchange(scope, 'orders', after ? { after } : {})) as OrderPage;
        if (!live) return;
        after = reply.mark;
        if (after) wait = breath;
        setPage(reply);
        setPast(({ rows, next }) => {
          // A page that meets none of the known ones left some out: start again from it.
          const meets = !reply.next || reply.closed.some(({ id }) => rows.some((row) => row.id === id));
          return meets && rows.length ? { rows: joined(reply.closed, rows), next } : { rows: reply.closed, next: reply.next };
        });
        setFailure(undefined);
      } catch (error) {
        after = undefined;
        if (live) setFailure(why(error));
      }
      if (live) timer = setTimeout(() => void read(), wait);
    };
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [connection, acted]);

  // The order goes on being read while it is chosen, whatever the list does meanwhile.
  useEffect(() => {
    setLost(undefined);
    if (!connection || !chosen) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const read = async () => {
      try {
        const reply = await exchange(scope, 'orders', { order: chosen });
        if (!live || !('order' in reply)) return;
        setRead(reply);
        setLost(undefined);
      } catch (error) {
        if (live) setLost(why(error));
      }
      if (live) timer = setTimeout(() => void read(), again);
    };
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [connection, chosen, moved, acted]);

  async function more() {
    const before = past.next;
    if (busy || !before || !connection) return;
    setBusy(true);
    try {
      const reply = (await exchange(scope, 'orders', { before })) as OrderPage;
      setPast((known) => (known.next === before ? { rows: joined(known.rows, reply.closed), next: reply.next } : known));
    } catch (error) {
      setFailure(why(error));
    }
    setBusy(false);
  }

  const go = (next: Pick) => {
    pick(next);
    // In one column the right side is under the list.
    if (detail.current && detail.current.offsetTop > 0) detail.current.scrollIntoView({ block: 'nearest' });
  };
  const now = scope.board.at;
  /** While the link is down nothing is read, so nothing fails either. */
  const stopped = connection ? failure : 'Connexion à Fleet interrompue';
  const waiting = page?.open.filter(({ who }) => who === 'owner').length ?? 0;
  const shown = read?.order.id === chosen ? read : undefined;
  return (
    <Dialog
      label="Usine"
      close={close}
      dismissible
      className="h-[min(94vh,56rem)] max-h-none w-[min(96vw,72rem)]"
      header={
        <>
          <h2 className="m-0 text-sm/5 font-semibold">Usine</h2>
          {page && (
            <p className="m-0 text-xs/5 text-muted-foreground">
              {[
                page.open.length ? `${page.open.length} en cours` : 'Rien en cours',
                waiting > 0 && `${waiting} t’attend${waiting > 1 ? 'ent' : ''}`,
                page.projects.length ? `sur ${page.projects.join(', ')}` : undefined,
              ]
                .filter(Boolean)
                .join(' · ')}
            </p>
          )}
        </>
      }
    >
      <div role="status" className="text-sm/5 empty:hidden">
        {!page && !stopped && 'Lecture des ordres…'}
        {stopped && (
          <StatusLabel as="p" tone="warning" className="m-0 mb-3">
            {stopped}
            {page && `. Dernière lecture ${dated('à', page.at, now)}.`}
          </StatusLabel>
        )}
      </div>
      {page && !all.length && !own && (
        <div className="mx-auto grid max-w-[32rem] gap-2 py-16 text-center">
          <p className="m-0 text-base font-medium">{page.projects.length ? 'Aucun ordre pour l’instant' : 'Aucun projet ne prend d’ordre'}</p>
          <p className="m-0 text-sm/5 text-muted-foreground">
            {page.projects.length
              ? 'Un ordre porte une demande jusqu’à une PR prête à fusionner : plan, code, contrôles, relecture. Lance le premier avec '
              : 'Pour ouvrir l’usine à un projet, ajoute dans son fichier de configuration la ligne '}
            <code>{page.projects.length ? `fleet order start ${page.projects[0]} --slug <nom> --task "<demande>"` : 'orders: true'}</code>.
          </p>
        </div>
      )}
      {page && (all.length > 0 || own) && (
        // The hidden words are placed in it: outside, they would let the whole window scroll its header away.
        <div className="relative grid gap-x-10 gap-y-6 @4xl:grid-cols-[20rem_minmax(0,1fr)]">
          <nav aria-label="Ordres" className="-mx-3 grid content-start gap-5 @4xl:mr-0">
            {own && (
              <Button variant="outline" className="mx-3 justify-self-start" aria-pressed={right === 'new'} onClick={() => go('new')}>
                Nouvel ordre
              </Button>
            )}
            {all.map(({ name, rows }) => (
              <section key={name} aria-label={name} className="grid gap-1">
                <h3 className="m-0 flex items-center gap-2 px-3 text-xs/5 font-medium text-muted-foreground">
                  {name === 'T’attend' && <Dot tone="attention" />}
                  {name}
                </h3>
                <ul className="m-0 grid list-none gap-0.5 p-0">
                  {rows.map((row) => (
                    <Line
                      key={row.id}
                      order={row}
                      now={now}
                      chosen={row.id === chosen}
                      choose={() => go({ order: row.id })}
                    />
                  ))}
                </ul>
              </section>
            ))}
            {past.next && (
              <Button variant="ghost" className="mx-3 justify-self-start" aria-disabled={busy || !connection} onClick={() => void more()}>
                Plus anciens
              </Button>
            )}
            {study && (own || study.last || study.unread > 0) && (
              <section aria-label="Améliorer" className="grid gap-1">
                <h3 className="m-0 px-3 text-xs/5 font-medium text-muted-foreground">Améliorer</h3>
                <button type="button" aria-current={right === 'study' || undefined} onClick={() => go('study')} className={entry}>
                  <span className="text-sm/5 font-medium">Analyse des traces</span>
                  <span className="text-xs/5 text-muted-foreground">
                    {study.last?.status === 'running'
                      ? 'en cours'
                      : proposed > 0
                        ? `${proposed} ${proposed > 1 ? 'propositions' : 'proposition'}`
                        : study.unread < study.every
                          ? `${study.unread} sur ${study.every} ordres pour la prochaine`
                          : `${study.unread} ordres à lire`}
                  </span>
                </button>
              </section>
            )}
            {own && (
              <section aria-label="Lignes" className="grid gap-1">
                <h3 className="m-0 px-3 text-xs/5 font-medium text-muted-foreground">Lignes</h3>
                <ul className="m-0 grid list-none gap-0.5 p-0">
                  {page.projects.map((project) => (
                    <li key={project}>
                      <button type="button" aria-current={project === lineOf || undefined} onClick={() => go({ line: project })} className={entry}>
                        <span className="text-sm/5 font-medium">{project}</span>
                        {!!page.lessons[project] && (
                          <span className="text-xs/5 text-muted-foreground">
                            {page.lessons[project]} {page.lessons[project] > 1 ? 'propositions' : 'proposition'}
                          </span>
                        )}
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
            )}
          </nav>
          <div ref={detail} className="min-w-0 max-w-[44rem]">
            <div role="status" className="text-sm/5 empty:hidden">
              {chosen && !shown && !lost && !stopped && 'Lecture de l’ordre…'}
              {chosen && lost && !stopped && (
                <StatusLabel as="p" tone="warning" className="m-0 mb-3">
                  {lost}
                  {shown && `. Cet ordre a été lu ${dated('à', shown.at, now)}.`}
                </StatusLabel>
              )}
            </div>
            {shown && (
              <Detail
                key={shown.order.id}
                order={shown.order}
                now={now}
                acts={acts && shown.order.closedAt === null && <Acts scope={scope} order={shown.order} offline={!connection || !!lost} acted={() => setActed((n) => n + 1)} />}
              />
            )}
            {lineOf && <LineEditor key={lineOf} scope={scope} project={lineOf} offline={!connection} />}
            {right === 'study' && study && (
              <Studied
                scope={scope}
                study={study}
                now={now}
                offline={!connection}
                acted={() => setActed((n) => n + 1)}
                opens={(work) => (known.some(({ id }) => id === work) ? () => go({ order: work }) : undefined)}
              />
            )}
            {right === 'new' && (
              <NewOrder
                scope={scope}
                projects={page.projects}
                offline={!connection}
                started={(order) => {
                  setActed((n) => n + 1);
                  go({ order });
                }}
              />
            )}
            {!right && (
              <p className="m-0 max-w-[32rem] text-sm/5 text-muted-foreground">
                Un ordre porte une demande jusqu’à une PR prête à fusionner : plan, code, contrôles, relecture. La fusion reste à toi.
              </p>
            )}
          </div>
        </div>
      )}
    </Dialog>
  );
}
