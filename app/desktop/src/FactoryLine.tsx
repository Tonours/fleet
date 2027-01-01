import { Fragment, useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
import { Disclosure } from '#components/disclosure';
import { Rail } from '#components/rail';
import { StatusLabel, StatusMark } from '#components/status-label';
import { MenuRule, ToolLine } from '#components/tool-menu';
import { Turning } from '#components/turning';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button, useFalls, useLate, type Wait } from '#components/ui/button';
import { Input, verbatim } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { failureOf, failures, inSentence, unsent } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange } from './dialogue';
import { draftAt, Unkept } from './draft';
import { line as stations, pieceName, type OrderRow, type Study } from './factory';
import { objections } from './flow';
import {
  adds,
  cameOf,
  changes,
  drafted,
  mistakes,
  receiptOf,
  refusal,
  seenIn,
  taught,
  troubleOf,
  written,
  opens,
  type Act,
  type Draft,
  type Lesson,
  type ProjectLine,
  type Workflow,
} from './line';
import { lastRead } from './useOrders';
import { until, WaitingLine, whyNot } from './waiting-line';
import { inOne, limited } from './writing';

const why = (error: unknown) => failures[failureOf(error)] ?? 'Demande impossible';
const label = 'grid gap-1 text-sm/5';
const hint = 'text-xs/5 text-muted-foreground';
const list = new Intl.ListFormat('fr');

function Problem({ children }: { children?: ReactNode }) {
  return (
    <div role="alert" className="text-sm/5 empty:hidden">
      {children && (
        <StatusLabel as="p" tone="warning" className="m-0 whitespace-pre-line">
          {children}
        </StatusLabel>
      )}
    </div>
  );
}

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
const certain = ['locked', 'canceled', 'invalidated', 'refused', 'incompatible', 'rejected'];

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
export function useAct(scope: Scope, done: (order: string, act: Act) => void, { row, study, listed = study, shows = true }: { row?: OrderRow; study?: Study; listed?: OrderRow | Study; shows?: boolean } = {}) {
  const own = useId();
  /** No order can have the name of the study. */
  const key = row || study ? cachePrefix(scope) + (row?.id ?? ':study') : own;
  const current = (row && lastRead(scope)) || listed;
  const last = useSyncExternalStore(watch, () => left(key, current, row));
  const busy = !!last.done || last.wait?.since !== undefined;
  const sent: Sent = { ...last, busy };
  const now = useRef(listed);
  useEffect(() => void (now.current = listed));
  const set = (next: Sent) => {
    if (next.act) sends.set(key, next);
    else sends.delete(key);
    for (const watcher of watchers) watcher();
  };
  const moved = row && stateOfRow(row);
  useEffect(() => {
    const saved = sends.get(key);
    if (saved?.problem && saved.at && moved && saved.at !== moved) set(nothing);
  }, [key, moved]);
  useEffect(() => {
    if (!shows) return;
    places.set(key, (places.get(key) ?? 0) + 1);
    return () => {
      places.set(key, places.get(key)! - 1);
      queueMicrotask(() => void (!places.get(key) && sends.get(key)?.problem && sends.delete(key)));
    };
  }, [key, shows]);
  /** Whether it is done, for sure. */
  async function send(act: Act, says = goesOn[act.act], label?: string) {
    const { wait, done: did } = left(key, (row && lastRead(scope)) || now.current, row);
    if (wait || did) return false;
    try {
      const { order, refused } = await until(exchange(scope, 'order', act), {
        says,
        told: (wait) => wait && set({ act, label, row, study, wait }),
        certain: (error) => certain.includes(String(error)),
        async receipt(since) {
          const read = await exchange(scope, 'orders', row ? { order: row.id } : {});
          const order = receiptOf(act, read, row?.movedAt ?? Date.parse(read.at) - (Date.now() - since));
          return order ? { version: 1 as const, order, refused: null } : undefined;
        },
      });
      const read = (row && lastRead(scope)) || now.current;
      const at = row && stateOfRow(row);
      set(order ? (read ? { act, row, study, done: read } : nothing) : { act, label, at, problem: `${refusal(refused ?? 'Fleet a refusé')}.`, refused: true });
      if (order) done(order, act);
      return !!order;
    } catch (error) {
      const at = row && stateOfRow(row);
      set({ act, label, at, problem: unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. ${stays[act.act] ?? 'Rien n’a changé.'}` });
      return false;
    }
  }
  const names = sent.act && [sent.act.act, 'id' in sent.act && sent.act.id];
  /** What is said of one act, or of all that was asked of one thing. */
  const of = (...about: string[]) => (about.every((name) => names?.includes(name)) ? sent : nothing);
  return { ...sent, busy, send, of, forget: () => void (sends.get(key)?.problem && set(nothing)) };
}

const stops = [
  { act: 'suspend', name: 'Suspendre', during: 'Suspension…' },
  { act: 'abandon', name: 'Abandonner', during: 'Abandon…' },
] as const;

/**
 * What ends or stops an order asks why first. The reason, kept at `at`, stays until it is done. Asked from the menu of a
 * work, the question names it (`of`).
 */
function Ends({ name, during, sent, at, open, toggled, back, variant, off, of, confirm, children }: { name: string; during: string; sent: Sent; at: string; open: boolean; toggled: () => void; back?: () => HTMLElement | null; variant?: 'default'; off: boolean; of?: string; confirm: (reason: string) => Promise<boolean>; children: ReactNode }) {
  const draft = draftAt<string>(at);
  const reason = draft.use() ?? '';
  const limit = limited(reason.trim(), { bytes: 1000 });
  return (
    <AlertDialog
      open={open}
      toggled={toggled}
      back={back}
      title={of === undefined ? `${name} cet ordre ?` : `${name} «\u00a0${of}\u00a0»\u00a0?`}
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

/**
 * What the owner can do of an order that goes on: the act that frees it, and those that stop it, which a menu asks for.
 * The one that was pressed, once its question has closed, has the place of the first until it is over, with what it waits for.
 */
export function useActs({ scope, order, listed, offline, recalled, shown = true, acted }: { scope: Scope; order: OrderRow; listed: OrderRow; offline: boolean; recalled: boolean; shown?: boolean; acted: () => void }) {
  const { wait, busy, problem, row = order, send, of } = useAct(scope, acted, { row: order, listed, shows: shown });
  /** What is asked about, and the `problem` that the page told then: behind its question the page stays as it was. `over` once it was done there, until the list is read again. */
  const [asked, ask] = useState<{ act: (typeof stops)[number]['act'] | 'over'; problem?: string }>();
  const late = useLate(asked?.act === 'over');
  const stopping = useRef<HTMLButtonElement>(null);
  const id = useId();
  const waits = (!asked || late) && (busy || !!wait);
  const off = offline || busy || !!wait;
  /** While one of them waits they stay as it was pressed: what the order offers since would take its place. */
  const goes = row.closedAt === null && !recalled && !!scope.board.desktop.lines;
  const can = (act: string) => goes && !!row.acts?.includes(act);
  const may = { suspend: can('suspend'), abandon: goes, over: busy };
  /** Somebody else did it meanwhile. */
  if (asked && !wait && !may[asked.act]) ask(undefined);
  const contested = objections(row) > 0;
  /** What held it says so still while Fleet reads it again, or once it is put aside: it is not its owner's to lift then. */
  const stuck = goes && row.who === 'owner' && !!row.hold?.includes('`fleet order retry ');
  const stop = stops.find(({ act }) => waits && of(act).act);
  const during = (act: string, word: string) => ({ disabled: off, waiting: of(act).busy && word, wait: of(act).wait });
  const ends = ({ act, ...words }: (typeof stops)[number]) => ({
    ...words,
    sent: of(act),
    at: `${cachePrefix(scope)}order:${order.id}:${act}:draft`,
    open: asked?.act === act,
    toggled: () => ask((was) => (was?.act === 'over' ? was : undefined)),
    back: () => stopping.current,
    off,
    async confirm(reason: string) {
      const done = await send({ act, id: order.id, reason }, undefined, words.name);
      if (done) ask((was) => was && { ...was, act: 'over' });
      return done;
    },
  });
  return {
    wait,
    problem: asked ? asked.problem : problem,
    waits,
    frees: stop ? (
      <Button key={stop.act} ref={stopping} variant="outline" atOnce {...during(stop.act, stop.during)}>
        {stop.name}…
      </Button>
    ) : stuck ? (
      <Button key={contested ? 'verify' : 'retry'} variant="default" aria-describedby={contested ? id : undefined} atOnce {...during('retry', contested ? 'Demande…' : 'Relance…')} onClick={() => send({ act: 'retry', id: order.id }, contested ? 'Fleet demande une relecture de plus. Tu peux aller ailleurs.' : undefined, contested ? 'Faire vérifier' : 'Relancer')}>
        {contested ? 'Faire vérifier' : 'Relancer'}
      </Button>
    ) : can('resume') ? (
      <Button key="resume" variant="default" atOnce {...during('resume', 'Reprise…')} onClick={() => send({ act: 'resume', id: order.id }, undefined, 'Reprendre')}>
        Reprendre
      </Button>
    ) : undefined,
    /** What the first of them does. */
    says: stuck && contested ? <span id={id}>Faire vérifier lance une relecture de plus, sur la version actuelle, par un autre modèle que celui de son agent.</span> : undefined,
    tools: stops.filter(({ act }) => may[act]).map(({ act, name }) => ({ label: `${name}…`, open: () => ask({ act, problem }), disabled: off })),
    asks: (goes || !!wait) && (
      <>
        <Ends variant="default" {...ends(stops[0])}>
          Fleet ne réveille plus son agent et ne lance plus de relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux.
        </Ends>
        <Ends {...ends(stops[1])}>
          Fleet cesse de le suivre. Son agent, sa branche et sa PR restent comme ils sont.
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
  const menu = useAct(scope, acted, { row: listed, shows: false });
  const order = asked && (orders?.find(({ id }) => id === asked.order.id) ?? asked.order);
  const dialog = useAct(scope, acted, { row: order, shows: open });
  const off = offline || menu.busy || !!menu.wait;
  const row = menu.row ?? listed;
  const can = (act: string) => !!row?.acts?.includes(act);
  const close = () => ask((one) => one && { ...one, open: false });
  const ends = ({ act, ...words }: (typeof stops)[number]) => ({
    ...words,
    sent: dialog.of(act),
    at: `${cachePrefix(scope)}order:${order!.id}:${act}:draft`,
    open: open && asked!.act === act,
    toggled: close,
    off: offline || dialog.busy || !!dialog.wait,
    of: asked?.of ?? '',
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
                void menu.send({ act: 'resume', id: listed.id }, undefined, 'Reprendre');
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
          Fleet ne réveille plus son agent et ne lance plus de relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux, dans Usine.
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

const pieces: Record<string, string> = {
  'review.threat': 'quand le changement le demande',
  'review.attack_tests': 'quand la relecture en demande',
};

/**
 * The line of a project, on which every order it starts will go. It shows what Etabli asks, which no
 * one changes here, and lets the owner ask for more at the step where it counts.
 */
export function LineEditor({ scope, project, offline }: { scope: Scope; project: string; offline: boolean }) {
  /** What is not saved yet, with the revision that it was written on. */
  const kept = draftAt<{ revision: string | null; draft: Draft }>(`${cachePrefix(scope)}line:${project}:draft`);
  const typed = kept.use();
  const [read, setRead] = useState<ProjectLine>();
  const [step, setStep] = useState<'edit' | 'review'>('edit');
  const [said, setSaid] = useState<{ tone: 'good' | 'bad'; text: string }>();
  /** What is being saved, the line or what puts a proposal aside, and why it was not. */
  const [sent, setSent] = useState<{ lesson?: string; wait?: Wait; problem?: string }>({});
  const busy = !!sent.wait;
  const id = useId();
  /** The draft goes once it asks for nothing more than the line as it is now. */
  const settle = ({ workflow, recipe }: ProjectLine) => {
    const left = kept.get();
    if (left && !changes(workflow, written(left.draft, workflow.dismissed), recipe.wakes).length) kept.set(null);
  };

  useEffect(() => {
    if (offline || read) return;
    let live = true;
    exchange(scope, 'line', { project }).then(
      (line) => {
        if (!live) return;
        settle(line);
        setRead(line);
      },
      (error: unknown) => live && setSaid({ tone: 'bad', text: `${why(error)}.` }),
    );
    return () => {
      live = false;
    };
  }, [offline, read]);

  if (!read) {
    return said ? <Problem>{said.text}</Problem> : <p className="m-0 text-sm/5 text-muted-foreground">Lecture de la ligne…</p>;
  }
  const saved = drafted(read.workflow);
  const draft: Draft = { ...saved, ...typed?.draft };
  const base = typed ? typed.revision : read.revision;
  const change = (part: Partial<Draft>) => {
    const next = { ...draft, ...part };
    // Kept once it asks for nothing, it would undo what the line becomes.
    kept.set(JSON.stringify(next) === JSON.stringify(saved) ? null : { revision: base, draft: next });
    setSaid(undefined);
    if (!busy) setSent({});
  };
  const now: Workflow = written(draft, read.workflow.dismissed);
  const open = opens({ ...read, workflow: now });
  const made = changes(read.workflow, now, read.recipe.wakes);
  // An editor that was left has saved it since.
  if (step === 'review' && !made.length && !read.problem) setStep('edit');
  const wrong = mistakes(now);
  const moved = base !== read.revision;
  const drop = () => {
    kept.set(null);
    setStep('edit');
    setSaid(undefined);
    setSent({});
  };
  /** Over `revision`, which is the one that the changes shown were compared with. */
  async function save(revision: string | null, whole: Workflow = now, lesson?: string) {
    if (busy) return;
    setSaid(undefined);
    try {
      const reply = await until(exchange(scope, 'line', { project, revision: revision ?? undefined, workflow: whole }), {
        says: lesson ? 'Fleet écarte cette proposition.' : 'Fleet écrit ces étapes.',
        told: (wait) => setSent({ lesson, wait }),
        certain: (error) => certain.includes(String(error)),
        async receipt() {
          const line = await exchange(scope, 'line', { project });
          /** What left can only take the place of the line that it was written over: over another one, Fleet refuses it. */
          if (line.revision === revision) return undefined;
          /** One that cannot be read is told as the line without any step. */
          const same = !line.problem && !changes(line.workflow, whole, line.recipe.wakes).length && JSON.stringify(line.workflow.dismissed) === JSON.stringify(whole.dismissed);
          return same ? line : { ...line, refused: `order workflow refused: the line of ${project} changed since it was read` };
        },
      });
      // Another editor of this line can have gone on writing.
      const later = kept.get();
      if (reply.refused) {
        settle(reply);
        /** With a draft of the line as it was, that is said over the page, with what to do. */
        setSent({ lesson, problem: kept.get() && reply.revision !== revision ? undefined : `${refusal(reply.refused)}.` });
      } else {
        if (whole === now && later === typed) kept.set(null);
        // Only what a proposal became was saved: the rest of the draft goes on from there.
        else if (whole !== now && later) kept.set({ revision: reply.revision, draft: later.draft });
        setSaid({ tone: 'good', text: lesson ? 'Proposition écartée. Elle ne reviendra pas.' : 'Enregistré. Les prochains ordres suivront cette ligne.' });
      }
      setRead(reply);
      setStep('edit');
    } catch (error) {
      setSent({ lesson, problem: unsent(error) ?? `Pas enregistré : ${inSentence(whyNot(error))}. ${lesson ? 'Rien n’a changé.' : 'Tes changements restent ici.'}` });
    }
  }
  const lessons = read.lessons.filter((one) => one.id === sent.lesson || changes(now, taught(now, one), read.recipe.wakes).length > 0);
  const refuse = (lesson: Lesson) =>
    // Alone, on the line as it is saved: a draft beside it is neither sent nor lost.
    save(read.revision, { ...read.workflow, dismissed: [...read.workflow.dismissed, lesson.id] }, lesson.id);
  const asks = (gives: readonly string[]) => (
    <ul className="m-0 grid list-none gap-1 p-0 text-sm/5 text-muted-foreground">
      {read.recipe.evidence
        .filter(({ name }) => gives.includes(name))
        .map(({ name, when }) => (
          <li key={name}>
            {pieceName(name)}
            {when && !(name === 'review.threat' && draft.threatAlways) && ` · ${pieces[name] ?? 'selon le changement'}`}
          </li>
        ))}
      {gives.includes('base.current') && !read.recipe.evidence.some(({ name }) => name === 'base.current') && <li>{pieceName('base.current')}</li>}
    </ul>
  );
  const own: Record<string, ReactNode> = {
    planning: (
      <label className={label}>
        Consignes pour l’agent
        <Textarea
          rows={3}
          value={draft.guidance}
          aria-describedby={id + 'guidance'}
          onChange={(e) => change({ guidance: e.currentTarget.value })}
        />
        <span id={id + 'guidance'} className={hint}>Une par ligne. Il les lit avec la demande.</span>
      </label>
    ),
    building: (
      <>
        <fieldset className="m-0 grid gap-2 border-0 p-0">
          <legend className="mb-1 p-0 text-sm/5 text-muted-foreground">Étapes en plus</legend>
          {draft.steps.map((one, i) => {
            const set = (part: Partial<typeof one>) =>
              change({ steps: draft.steps.map((step, at) => (at === i ? { ...step, ...part } : step)) });
            return (
              <div key={i} className="grid gap-2 @xl:grid-cols-[10rem_minmax(0,1fr)_auto]">
                <Input aria-label={`Nom de l’étape ${i + 1}`} placeholder="changelog" value={one.name} onChange={(e) => set({ name: e.currentTarget.value })} />
                <div>
                  <Textarea
                    rows={1}
                    aria-label={`Ce que demande l’étape ${i + 1}`}
                    placeholder="ajoute une ligne à CHANGELOG.md"
                    value={one.ask}
                    limit={limited(inOne(one.ask), { characters: 300 })}
                    onChange={(e) => set({ ask: e.currentTarget.value })}
                  />
                </div>
                <Button
                  variant="ghost"
                  className="justify-self-start"
                  aria-label={`Retirer l’étape ${i + 1}`}
                  onClick={() => change({ steps: draft.steps.filter((_, at) => at !== i) })}
                >
                  Retirer
                </Button>
              </div>
            );
          })}
          {draft.steps.length < 5 && (
            <Button variant="outline" className="justify-self-start" onClick={() => change({ steps: [...draft.steps, { name: '', ask: '' }] })}>
              Ajouter une étape
            </Button>
          )}
          <p className={`m-0 ${hint}`}>L’agent dit ce qu’il en a fait à chaque version qu’il remet. Fleet ne le vérifie pas.</p>
        </fieldset>
        <label className={label}>
          Fichiers et dossiers réservés
          <Textarea
            {...verbatim}
            rows={2}
            value={draft.keep}
            aria-describedby={id + 'keep'}
            onChange={(e) => change({ keep: e.currentTarget.value })}
          />
          <span id={id + 'keep'} className={hint}>
            Un nom par ligne. Un ordre qui y touche s’arrête. Etabli réserve déjà {read.recipe.keep.join(', ')}.
            {!!open.length && ` Il ouvre ${list.format(open)}, avec une relecture de sécurité à chaque version : écris ce nom ici pour le fermer.`}
          </span>
        </label>
        <label className={label}>
          Fleet t’appelle
          <NativeSelect
            className="max-w-[20rem]"
            value={draft.wakes ?? read.recipe.wakes}
            onChange={(e) => {
              const wakes = Number(e.currentTarget.value);
              change({ wakes: wakes === read.recipe.wakes ? null : wakes });
            }}
          >
            {Array.from({ length: read.recipe.wakes }, (_, i) => i + 1).map((n) => (
              <option key={n} value={n}>
                après {n} {n > 1 ? 'réveils' : 'réveil'} sans résultat
              </option>
            ))}
          </NativeSelect>
        </label>
      </>
    ),
    checking: <p className={`m-0 ${hint}`}>GitHub dit lesquels : la règle de la branche les exige.</p>,
    reviewing: (
      <>
        <label className="flex cursor-pointer items-start gap-2 text-sm/5">
          <input
            type="checkbox"
            className="m-0 mt-0.5 accent-foreground"
            checked={draft.threatAlways}
            onChange={(e) => change({ threatAlways: e.currentTarget.checked })}
          />
          Relecture de sécurité à chaque changement
        </label>
        <label className={label}>
          Relecteur
          <NativeSelect
            className="max-w-[20rem]"
            value={draft.reviewers.join(',')}
            onChange={(e) => change({ reviewers: e.currentTarget.value.split(',').filter(Boolean) })}
          >
            <option value="">L’ordre d’Etabli</option>
            {[...new Set([...read.families, ...(draft.reviewers.length ? [draft.reviewers.join(',')] : [])])].map((one) => (
              <option key={one} value={one}>
                {one.replaceAll(',', ', puis ')} d’abord
              </option>
            ))}
          </NativeSelect>
          <span className={hint}>Jamais de la famille qui a écrit le changement.</span>
        </label>
      </>
    ),
    ready: <p className="m-0 text-sm/5 text-muted-foreground">Toujours toi, sur GitHub.</p>,
  };
  return (
    <article aria-label={`Ligne de ${project}`} className="grid content-start gap-6 [&_:is(input,textarea)]:scroll-mb-32 half:[&_:is(input,textarea)]:scroll-mb-44 thin:min-[32.5rem]:[&_:is(input,textarea)]:scroll-mb-14">
      <header className="grid gap-1.5">
        <h3 className="m-0 text-lg/6 font-semibold">Ligne de {project}</h3>
        <p className="m-0 text-sm/5 text-muted-foreground">
          Ce que suivra chaque nouvel ordre. Tu peux demander plus que la recette d’Etabli, jamais moins. Les ordres en cours gardent la leur.
        </p>
      </header>
      {read.problem && <Problem>{`Aucun ordre ne part : ${read.file} est illisible. Enregistre cette ligne pour le remplacer.\n${read.problem}`}</Problem>}
      {moved && made.length > 0 && (
        <Problem>Cette ligne a changé depuis ton brouillon. Compare avant d’enregistrer, ou repars de la version actuelle.</Problem>
      )}
      {!sent.lesson && sent.problem && !made.length && !read.problem && <Problem>{sent.problem}</Problem>}
      {/* The proposal that it was about can have left the line since. */}
      {sent.lesson && sent.problem && !lessons.some(({ id }) => id === sent.lesson) && <Problem>{sent.problem}</Problem>}
      <div role="status" className="text-sm/5 empty:hidden">
        {said?.tone === 'good' && <StatusLabel tone="success">{said.text}</StatusLabel>}
      </div>
      {step === 'edit' && lessons.length > 0 && (
        <section aria-label="Propositions" className="grid gap-4">
          <h4 className="m-0 text-sm/5 font-medium">Ce que montrent les derniers ordres</h4>
          <ul className="m-0 grid list-none gap-4 p-0 text-sm/5">
            {lessons.map((lesson) => (
              <li key={lesson.id} className="grid gap-1">
                <span>
                  {troubleOf(lesson)} <span className="text-muted-foreground">· {seenIn(lesson)}</span>
                </span>
                <span className="text-muted-foreground">{adds(lesson)}</span>
                <div className="mt-1 flex flex-wrap gap-2">
                  <Button variant="outline" onClick={() => change(drafted(taught(now, lesson)))}>
                    Ajouter à la ligne
                  </Button>
                  <Button variant="ghost" disabled={offline || busy || moved} wait={sent.lesson === lesson.id ? sent.wait : undefined} onClick={() => refuse(lesson)}>
                    Écarter
                  </Button>
                  {sent.lesson === lesson.id && <WaitingLine wait={sent.wait} problem={sent.problem} />}
                </div>
              </li>
            ))}
          </ul>
        </section>
      )}
      {step === 'edit' ? (
        <ol aria-label="Étapes de la ligne" className="m-0 list-none p-0">
          {stations.map(({ phase, name, gives }, i) => (
            <Rail key={phase} mark={phase === 'ready' ? 'locked' : 'open'} name={name} last={i === stations.length - 1}>
              {gives.length > 0 && asks(gives)}
              <div className="mt-1 grid gap-4">{own[phase]}</div>
            </Rail>
          ))}
        </ol>
      ) : (
        <dl aria-label="Changements" className="m-0 grid gap-5 text-sm/5">
          {made.map(({ what, before, after }) => (
            <div key={what} className="grid gap-1">
              <dt className="font-medium">{what}</dt>
              <dd className="m-0 whitespace-pre-line text-muted-foreground">
                <span className="sr-only">Avant : </span>
                <del className="decoration-1">{before}</del>
              </dd>
              <dd className="m-0 whitespace-pre-line">
                <span className="sr-only">Après : </span>
                {after}
              </dd>
            </div>
          ))}
        </dl>
      )}
      {step === 'edit' && read.effects.length > 0 && (
        <Disclosure summary="Ce que tes ajouts ont changé">
          <ul className="m-0 grid list-none gap-1 p-0 text-sm/5">
            {read.effects.map((effect) => (
              <li key={effect.id}>
                {troubleOf(effect)} <span className="text-muted-foreground">· {cameOf(effect)}</span>
              </li>
            ))}
          </ul>
        </Disclosure>
      )}
      {wrong.length > 0 && <Problem>{wrong.map((one) => `${one}.`).join('\n')}</Problem>}
      {(made.length > 0 || read.problem) && (
        <div className="sticky bottom-0 flex flex-wrap items-center gap-2 bg-background py-3 thin:py-1">
          {kept.refused() && <Unkept className="w-full thin:sr-only" />}
          {step === 'edit' ? (
            <Button variant="default" disabled={busy || wrong.length > 0} onClick={() => setStep('review')}>
              Revoir {made.length > 1 ? `les ${made.length} changements` : 'le changement'}
            </Button>
          ) : (
            <>
              <Button variant="default" className="min-w-32!" disabled={offline || busy || wrong.length > 0} during="Enregistrement…" wait={sent.wait} onClick={() => save(read.revision)}>
                Enregistrer
              </Button>
              <Button variant="outline" disabled={busy} onClick={() => setStep('edit')}>
                Continuer à modifier
              </Button>
            </>
          )}
          <Button variant="ghost" disabled={busy} onClick={drop}>
            {moved ? 'Repartir de la version actuelle' : 'Annuler mes changements'}
          </Button>
          {!sent.lesson && (
            <WaitingLine
              wait={sent.wait}
              problem={sent.problem}
              className={step === 'review' ? 'upright:min-h-10 upright:empty:flex upright:empty:invisible' : undefined}
            />
          )}
        </div>
      )}
    </article>
  );
}
