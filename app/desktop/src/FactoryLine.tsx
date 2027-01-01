import { Fragment, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { StatusMark } from '#components/status-label';
import { MenuRule, ToolLine } from '#components/tool-menu';
import { Turning } from '#components/turning';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, useFalls, useLate, type Wait } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { inSentence, unsent } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange } from './dialogue';
import { draftAt, Unkept } from './draft';
import { type OrderRow, type Study } from './factory';
import { objections } from './flow';
import { receiptOf, refusal, type Act, type ProjectLine } from './line';
import { lastRead } from './useOrders';
import { until, WaitingLine, whyNot } from './waiting-line';
import { limited } from './writing';

const label = 'grid gap-1 text-sm/5';
const list = new Intl.ListFormat('fr');

/** What is said of a request over its act. The sign alone has the colour: the words stay in ink. */
export const Caution = ({ tone, children }: { tone: 'warning' | 'destructive'; children: ReactNode }) => (
  <p className="m-0 flex gap-2.5 text-foreground">
    <StatusMark tone={tone} className="h-lh" />
    <span className="min-w-0 wrap-break-word">{children}</span>
  </p>
);

/** What goes on after an act, and whether one can leave. */
const goesOn: Partial<Record<Act['act'], string>> = {
  start: 'Fleet écrit ton travail. Tu peux aller ailleurs, il apparaîtra tout seul dans son onglet.',
  retry: 'Fleet relance cet ordre. Tu peux aller ailleurs.',
  resume: 'Fleet reprend cet ordre. Tu peux aller ailleurs.',
  study: 'Fleet lance l’analyse. Tu peux aller ailleurs.',
  improve: 'Fleet lance cette amélioration. Tu peux aller ailleurs.',
};
/** What is still there when it did not leave. */
const stays: Partial<Record<Act['act'], string>> = { start: 'Ta demande reste ici.', suspend: 'Ta raison est gardée.', abandon: 'Ta raison est gardée.' };
/** The failures that tell that Fleet did nothing. After any other, only its receipt says. */
export const refusedBeforeSending = (error: unknown) => !!unsent(error) || error === 'refused' || error === 'incompatible' || error === 'rejected';

/** The act that was sent, what it waits for, and why it did not leave. */
interface Sent {
  act?: Act;
  /** The word of the button that asked, when another page may say why it did not leave. */
  label?: string;
  wait?: Wait;
  problem?: string;
  /** The state of the order when it failed: a newer state leaves that failure behind. */
  at?: string;
  /** Fleet answered that it did not do it. */
  refused?: boolean;
  /** The line of the order that it is done to, or the study, as it was pressed. */
  row?: OrderRow;
  study?: Study;
  /** Fleet has done it, and this is still what the list had then. */
  done?: object;
  /** Whether it goes on, for sure. */
  busy?: boolean;
}
const nothing: Sent = {};
/** They outlive the page that sent them, until one has seen how they ended. The window that closes ends its calls. */
const sends = new Map<string, Sent>();
/** How many places show what was sent. One that takes the place of another is counted within the same turn. */
const places = new Map<string, number>();
const watchers = new Set<() => void>();
const watch = (watcher: () => void) => {
  watchers.add(watcher);
  return () => void watchers.delete(watcher);
};

const stateOfRow = (row: OrderRow) => `${row.movedAt}|${row.phase}|${row.who}|${row.suspended ?? ''}|${row.closedAt ?? ''}`;

/** What is still to be said of what was sent: once it is done, nothing as soon as the list is read again, or once the order has moved since a failure. */
const left = (key: string, listed?: object, row?: OrderRow) => {
  const sent = sends.get(key) ?? nothing;
  if (sent.done && sent.done !== listed) return nothing;
  if (sent.problem && sent.at && row && stateOfRow(row) !== sent.at) return nothing;
  return sent;
};

/**
 * Sends one act, and says what came of it. Without a reply, the receipt tells. With the `row` of the order that it is
 * done to, or with the study, who comes back to it finds what it still waits for, and cannot ask it twice. `listed` is
 * what the list has of that order, another object at each reading, as the study is. A failure is forgotten once the last
 * place that `shows` it has left, or once its order has moved since.
 */
export function useAct(scope: Scope, done: (order: string, act: Act) => void, { row, study, listed = study, shows = true, label, seen = row }: { row?: OrderRow; study?: Study; listed?: OrderRow | Study; shows?: boolean; label?: (act: Act) => string | undefined; seen?: OrderRow } = {}) {
  const own = useId();
  /** No order can have the name of the study. */
  const key = row || study ? cachePrefix(scope) + (row?.id ?? ':study') : own;
  const current = (row && lastRead(scope)) || listed;
  const last = useSyncExternalStore(watch, () => left(key, current, seen));
  const busy = !!last.done || (last.act?.act === 'learn' ? !!last.wait : last.wait?.since !== undefined);
  const sent: Sent = { ...last, busy };
  const now = useRef(listed);
  useEffect(() => void (now.current = listed));
  const set = (next: Sent) => {
    if (next.act) sends.set(key, next);
    else sends.delete(key);
    for (const watcher of watchers) watcher();
  };
  const moved = seen && stateOfRow(seen);
  useEffect(() => {
    const saved = sends.get(key);
    if (!saved?.problem || !moved) return;
    if (!saved.at) void (shows && (saved.at = moved));
    else if (saved.at !== moved) set(nothing);
  }, [key, moved, shows, last.problem]);
  useEffect(() => {
    if (!shows) return;
    places.set(key, (places.get(key) ?? 0) + 1);
    return () => {
      places.set(key, places.get(key)! - 1);
      queueMicrotask(() => void (!places.get(key) && sends.get(key)?.problem && sends.delete(key)));
    };
  }, [key, shows]);
  /** Whether it is done, for sure. What goes `before` it leaves with it, and says what is still there when either fails. */
  async function send(act: Act, says = goesOn[act.act], before?: { call: (told: (wait?: Wait) => void) => Promise<void>; stays: () => string }) {
    const { wait, done: did } = left(key, (row && lastRead(scope)) || now.current, seen);
    if (wait || did) return false;
    const name = label?.(act);
    const told = (wait?: Wait) => wait && set({ act, label: name, row, study, wait });
    try {
      if (before) await before.call(told);
      const { order, refused } = await until(exchange(scope, 'order', act), {
        says,
        told,
        certain: refusedBeforeSending,
        async receipt(since) {
          const orderId = act.act === 'learn' && act.change.kind === 'outcome' ? act.id : row?.id;
          const read = await exchange(scope, 'orders', orderId ? { order: orderId } : {});
          const order = receiptOf(act, read, row?.movedAt ?? Date.parse(read.at) - (Date.now() - since));
          return order ? { version: 1 as const, order, refused: null } : undefined;
        },
      });
      const read = (row && lastRead(scope)) || now.current;
      set(order ? (read ? { act, row, study, done: read } : nothing) : { act, label: name, problem: [`${refusal(refused ?? 'Fleet a refusé')}.`, before?.stays()].filter(Boolean).join(' '), refused: true });
      if (order) done(order, act);
      return !!order;
    } catch (error) {
      const uncertain = act.act === 'learn' && !refusedBeforeSending(error);
      set({ act, label: name, problem: uncertain ? 'Enregistrement non confirmé. Relis le suivi avant de recommencer.'
        : unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. ${before?.stays() ?? stays[act.act] ?? 'Rien n’a changé.'}` });
      return false;
    }
  }
  const names = sent.act && [sent.act.act, 'id' in sent.act && sent.act.id];
  /** What is said of one act, or of all that was asked of one thing. */
  const of = (...about: string[]) => (about.every((name) => names?.includes(name)) ? sent : nothing);
  return { ...sent, busy, send, of, forget: () => void (sends.get(key)?.problem && set(nothing)) };
}

/** What ends or stops an order asks why first. The reason, `given` or written, is kept at `at` until it is done. */
function Ends({ name, during, sent, title = `${name} ce travail ?`, given = '', at, open, toggled, back, variant, off, confirm, children }: { name: string; during: string; sent: Sent; title?: string; given?: string; at: string; open: boolean; toggled: () => void; back?: () => HTMLElement | null; variant?: 'default'; off: boolean; confirm: (reason: string) => Promise<boolean>; children: ReactNode }) {
  const draft = draftAt<string>(at);
  const reason = draft.use() ?? given;
  const limit = limited(reason.trim(), { bytes: 1000 });
  return (
    <AlertDialog
      open={open}
      toggled={toggled}
      back={back}
      title={title}
      action={name}
      variant={variant}
      disabled={!reason.trim() || !!limit.past || off}
      during={during}
      wait={sent.wait}
      problem={sent.problem}
      confirm={async () => {
        const done = await confirm(reason.trim());
        if (done && draft.get() === reason) draft.set(null);
        return done;
      }}
    >
      <p className="m-0 text-muted-foreground">{children}</p>
      <label className={`${label} mt-3`}>
        Pourquoi
        <Textarea className="[--rows:6]" rows={2} limit={limit} value={reason} onChange={(e) => draft.set(e.currentTarget.value)} />
      </label>
      {draft.refused() && <Unkept className="mt-3" />}
    </AlertDialog>
  );
}

const stops = [
  { act: 'suspend', name: 'Suspendre', during: 'Suspension…' },
  { act: 'abandon', name: 'Abandonner', during: 'Abandon…' },
] as const;
type Stop = (typeof stops)[number]['act'];

/**
 * What the owner can do of an order that goes on: the act that frees it, and those that stop it, which a menu asks for.
 * The one that was pressed, once its question has closed, has the place of the first until it is over, with what it waits for.
 */
export function useActs({ scope, order, listed, offline, recalled, shown = true, seen = order, acted }: { scope: Scope; order: OrderRow; listed: OrderRow; offline: boolean; recalled: boolean; shown?: boolean; seen?: OrderRow; acted: () => void }) {
  const label = (act: Act) =>
    act.act === 'retry'
      ? objections(order) > 0
        ? 'Faire vérifier'
        : 'Relancer'
      : act.act === 'resume'
        ? 'Reprendre'
        : stops.find((one) => one.act === act.act)?.name;
  const { wait, busy, problem, row = order, send, of } = useAct(scope, acted, { row: order, listed, shows: shown, label, seen });
  /** What is asked about, and the `problem` that the page told then: behind its question the page stays as it was. `over` once it was done there, until the list is read again. */
  const [asked, put] = useState<{ act: Stop | 'over'; problem?: string }>();
  /** With the `reason` that its page gives, or for a work that goes on `alone`. A question keeps its words as it leaves. */
  const [words, say] = useState<{ reason?: string; alone?: boolean }>({});
  const ask = (act: Stop, as: typeof words = {}) => {
    say(as);
    put({ act, problem });
  };
  const late = useLate(asked?.act === 'over');
  const stopping = useRef<HTMLButtonElement>(null);
  const id = useId();
  const waits = (!asked || late) && (busy || !!wait);
  const off = offline || busy || !!wait || recalled;
  /** While one of them waits they stay as it was pressed: what the order offers since would take its place. */
  const goes = row.closedAt === null && !recalled && !!scope.board.desktop.lines;
  const can = (act: string) => goes && !!row.acts?.includes(act);
  const may = { suspend: can('suspend'), abandon: goes, over: busy };
  /** Somebody else did it meanwhile. */
  if (asked && !wait && !may[asked.act]) put(undefined);
  const contested = objections(row) > 0;
  /** What held it says so still while Fleet reads it again, or once it is put aside: it is not its owner's to lift then. */
  const stuck = goes && row.who === 'owner' && !!row.hold?.includes('`fleet order retry ');
  const stop = stops.find(({ act }) => waits && of(act).act);
  const during = (act: string, word: string) => ({ disabled: off, waiting: waits && of(act).busy && word, wait: waits ? of(act).wait : undefined });
  const ends = ({ act, ...words }: (typeof stops)[number]) => ({
    ...words,
    sent: of(act),
    at: `${cachePrefix(scope)}order:${order.id}:${act}:draft`,
    open: asked?.act === act,
    toggled: () => put((was) => (was?.act === 'over' ? was : undefined)),
    back: () => stopping.current,
    off,
    async confirm(reason: string) {
      const done = await send({ act, id: order.id, reason });
      if (done) put((was) => was && { ...was, act: 'over' });
      return done;
    },
  });
  return {
    wait,
    problem: asked ? asked.problem : problem,
    waits,
    send,
    ask,
    stopping,
    during,
    /** The one that waits, or did not leave. */
    about: asked && !late && !asked.problem ? undefined : stops.find(({ act }) => of(act).act)?.act ?? (of('retry').act && ('retry' as const)),
    frees: stop ? (
      <Button key={stop.act} ref={stopping} variant="outline" atOnce {...during(stop.act, stop.during)}>
        {stop.name}…
      </Button>
    ) : stuck ? (
      <Button key={contested ? 'verify' : 'retry'} variant="default" aria-describedby={contested ? id : undefined} atOnce {...during('retry', contested ? 'Demande…' : 'Relance…')} onClick={() => send({ act: 'retry', id: order.id }, contested ? 'Fleet demande une relecture de plus. Tu peux aller ailleurs.' : undefined)}>
        {contested ? 'Faire vérifier' : 'Relancer'}
      </Button>
    ) : can('resume') ? (
      <Button key="resume" variant="default" atOnce {...during('resume', 'Reprise…')} onClick={() => send({ act: 'resume', id: order.id })}>
        Reprendre
      </Button>
    ) : undefined,
    /** What the first of them does. */
    says: stuck && contested ? <span id={id}>Faire vérifier lance une relecture de plus, sur la version actuelle, par un autre modèle que celui de son agent.</span> : undefined,
    tools: stops.filter(({ act }) => may[act]).map(({ act, name }) => ({ label: `${name}…`, open: () => ask(act), disabled: off })),
    asks: (goes || !!wait) && (
      <>
        <Ends variant="default" {...ends(stops[0])}>
          Fleet ne relance plus son agent, ni aucune relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux.
        </Ends>
        <Ends title={words.alone ? 'Continuer sans Fleet ?' : undefined} given={words.reason} {...ends(stops[1])}>
          {words.alone
            ? 'Fleet cesse de suivre ce travail, et note pourquoi. Son agent, sa branche et sa PR restent. La relecture et la fusion sont alors à toi.'
            : 'Fleet cesse de le suivre. Son agent, sa branche et sa PR restent comme ils sont.'}
        </Ends>
      </>
    ),
  };
}
export type OrderActs = ReturnType<typeof useActs>;

/** The lines of a menu that change under the finger: a press that was meant for the one before does nothing. */
export function Steady({ acts, children }: { acts: string; children: ReactNode }) {
  const falls = useFalls(acts);
  return (
    <div className="contents" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
      {children}
    </div>
  );
}

/** What a page of works needs to act on their orders. */
export interface WorkActs {
  scope: Scope;
  /** The ones that go on. None when their daemon takes no act from this window. */
  orders?: readonly OrderRow[];
  offline: boolean;
  acted: () => void;
  /** Opens the page of an order, whichever page its work was left on. */
  leads: (order: string) => void;
}

/**
 * The same from the menu of a work: the lines of its order, and the question that one of them asks once that menu is gone.
 * What it says stays under the work (`Asked`). `asking` is told while a question is open.
 */
export function useOrderMenu({ scope, orders, offline, acted, leads, work, asking }: WorkActs & { work?: { name: string; order?: string }; asking: (open: boolean) => void }) {
  /** What is asked stays what it was, whatever becomes of the work, and keeps its words as it leaves. */
  const [asked, ask] = useState<{ act: (typeof stops)[number]['act']; order: OrderRow; of: string; open: boolean }>();
  const open = !!asked?.open;
  useLayoutEffect(() => {
    if (!open) return;
    asking(true);
    return () => asking(false);
  }, [open]);
  const listed = orders?.find(({ id }) => id === work?.order);
  const menu = useAct(scope, acted, { row: listed, shows: false, label: (act) => (act.act === 'resume' ? 'Reprendre' : undefined) });
  const order = asked && (orders?.find(({ id }) => id === asked.order.id) ?? asked.order);
  const dialog = useAct(scope, acted, { row: order, shows: open, label: (act) => stops.find((one) => one.act === act.act)?.name });
  const off = offline || menu.busy || !!menu.wait;
  const row = menu.row ?? listed;
  const can = (act: string) => !!row?.acts?.includes(act);
  const close = () => ask((one) => one && { ...one, open: false });
  const ends = ({ act, ...words }: (typeof stops)[number]) => ({
    ...words,
    title: `${words.name} «\u00a0${asked?.of ?? ''}\u00a0»\u00a0?`,
    sent: dialog.of(act),
    at: `${cachePrefix(scope)}order:${order!.id}:${act}:draft`,
    open: open && asked!.act === act,
    toggled: close,
    off: offline || dialog.busy || !!dialog.wait,
    confirm: (reason: string) => dialog.send({ act, id: order!.id, reason }),
  });
  return {
    /** What these lines are. */
    offers: `${listed?.id} ${row?.acts}`,
    lines: listed && (
      <>
        <MenuRule />
        {can('resume') && (
          <ToolLine
            tool={{
              label: 'Reprendre',
              disabled: off,
              open() {
                void menu.send({ act: 'resume', id: listed.id });
                leads(listed.id);
              },
            }}
          />
        )}
        {stops.filter(({ act }) => act === 'abandon' || can(act)).map(({ act, name }) => (
          <ToolLine key={act} tool={{ label: `${name}…`, disabled: off, open: () => ask({ act, order: listed, of: work!.name, open: true }) }} />
        ))}
      </>
    ),
    question: order && (
      <Fragment key={order.id}>
        <Ends variant="default" {...ends(stops[0])}>
          Fleet ne relance plus son agent, ni aucune relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux, dans Usine.
        </Ends>
        <Ends {...ends(stops[1])}>
          Fleet cesse de le suivre. Son agent, sa branche et sa PR restent comme ils sont.
        </Ends>
      </Fragment>
    ),
    /** The order of the question that is open. */
    asked: open ? asked?.order.id : undefined,
  };
}

interface OfWork {
  scope: Scope;
  order: OrderRow;
  /** A question says it already. */
  quiet: boolean;
}

/** What a work says, unless what its order was asked is on its way. */
export function Sending({ scope, order, quiet, children }: OfWork & { children: ReactNode }) {
  const { busy } = useAct(scope, () => {}, { row: order, shows: false });
  const late = useLate(busy && !quiet);
  if (!late) return children;
  return (
    <>
      <Turning className="mr-1.5 inline size-[1em] align-[-0.1em] phone:size-[1em]" />
      Envoi…
    </>
  );
}

/** Under it, what its order was asked: for how long, how to check it, why it did not leave. */
export function Asked({ scope, order, quiet }: OfWork) {
  const { wait, problem, label } = useAct(scope, () => {}, { row: order });
  if (quiet || (!wait && !problem)) return null;
  const says = problem && label ? `${label} : ${problem}` : problem;
  return (
    <div className="flex flex-wrap items-center gap-x-3">
      {wait && (
        <Button variant="outline" className={`mb-2 ${wait.reading ? '' : 'data-waiting:hidden'}`} waiting="Envoi…" wait={wait}>
          Vérifier l’envoi
        </Button>
      )}
      <WaitingLine className="mb-2 phone:mb-2" wait={wait} problem={says} />
    </div>
  );
}

/**
 * The line of a project. With a `task`, asked about once its owner pauses, it says which reserved
 * names the task writes as a path. An older daemon refuses the question: nothing is said then.
 */
export function useLine(scope: Scope, offline: boolean, project: string, task?: string) {
  const [line, setLine] = useState<ProjectLine>();
  useEffect(() => {
    if (offline) return;
    if (task?.trim() === '') return setLine(undefined);
    let live = true;
    const show = (read?: ProjectLine) => live && setLine(read);
    const timer = setTimeout(() => exchange(scope, 'line', { project, task }).then(show, () => show()), task ? 500 : 0);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [offline, project, task]);
  return line?.project === project ? line : undefined;
}

/**
 * Says which reserved names a request writes as a path, before an order starts on it. It holds
 * nothing back. The answer is about the text of a moment ago: a name that left it goes at once.
 */
export function Named({ scope, offline, project, task }: { scope: Scope; offline: boolean; project: string; task: string }) {
  const said = useLine(scope, offline, project, task)?.named ?? [];
  const named = said.filter((name) => task.toLowerCase().includes(name.toLowerCase()));
  return (
    <div role="status" className="text-sm/5 empty:hidden">
      {named.length > 0 && (
        <Caution tone="warning">
          Cette demande nomme {list.format(named)}. Aucun travail lancé d’ici n’y touche, même si elle l’autorise : si c’est ce qui doit changer, passe par un terminal.
        </Caution>
      )}
    </div>
  );
}
