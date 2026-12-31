import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode } from 'react';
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
import { line as stations, pieceName, type OrderPage, type OrderRow } from './factory';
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
  wait?: Wait;
  problem?: string;
  /** Fleet answered that it did not do it. */
  refused?: boolean;
  /** The line of the order that it is done to, as it was pressed. */
  row?: OrderRow;
  /** Fleet has done it, and this is what was read of the orders by then. */
  done?: OrderPage;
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

/** What is still to be said of what was sent: once it is done, nothing as soon as the orders are read again. */
const left = (scope: Scope, key: string) => {
  const sent = sends.get(key) ?? nothing;
  return sent.done && sent.done !== lastRead(scope) ? nothing : sent;
};

/**
 * Sends one act, and says what came of it. Without a reply, the receipt tells. With the `row` of the order that it is
 * done to, who comes back to it finds what it still waits for, and cannot ask it twice. A failure is forgotten once the
 * last place that `shows` it has left.
 */
export function useAct(scope: Scope, done: (order: string) => void, row?: OrderRow, shows = true) {
  const own = useId();
  const key = row ? cachePrefix(scope) + row.id : own;
  const last = useSyncExternalStore(watch, () => left(scope, key));
  const busy = !!last.done || last.wait?.since !== undefined;
  const sent: Sent = { ...last, busy };
  useEffect(() => {
    if (!shows) return;
    places.set(key, (places.get(key) ?? 0) + 1);
    return () => {
      places.set(key, places.get(key)! - 1);
      queueMicrotask(() => void (!places.get(key) && sends.get(key)?.problem && sends.delete(key)));
    };
  }, [key, shows]);
  const set = (next: Sent) => {
    if (next.act) sends.set(key, next);
    else sends.delete(key);
    for (const watcher of watchers) watcher();
  };
  /** Whether it is done, for sure. */
  async function send(act: Act, says = goesOn[act.act]) {
    const { wait, done: did } = left(scope, key);
    if (wait || did) return false;
    try {
      const { order, refused } = await until(exchange(scope, 'order', act), {
        says,
        told: (wait) => wait && set({ act, row, wait }),
        certain: (error) => certain.includes(String(error)),
        async receipt(since) {
          const read = await exchange(scope, 'orders', row ? { order: row.id } : {});
          const order = receiptOf(act, read, row?.movedAt ?? Date.parse(read.at) - (Date.now() - since));
          return order ? { version: 1 as const, order, refused: null } : undefined;
        },
      });
      const read = lastRead(scope);
      set(order ? (row && read ? { act, row, done: read } : nothing) : { act, problem: `${refusal(refused ?? 'Fleet a refusé')}.`, refused: true });
      if (order) done(order);
      return !!order;
    } catch (error) {
      set({ act, problem: unsent(error) ?? `Pas parti : ${inSentence(whyNot(error))}. ${stays[act.act] ?? 'Rien n’a changé.'}` });
      return false;
    }
  }
  const names = sent.act && [sent.act.act, 'id' in sent.act && sent.act.id];
  /** What is said of one act, or of all that was asked of one thing. */
  const of = (...about: string[]) => (about.every((name) => names?.includes(name)) ? sent : nothing);
  return { ...sent, busy, send, of, forget: () => void (sends.get(key)?.problem && set(nothing)) };
}

const stops = [
  {
    act: 'suspend',
    name: 'Suspendre',
    during: 'Suspension…',
    variant: 'default',
    says: 'Fleet ne réveille plus son agent et ne lance plus de relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux',
  },
  {
    act: 'abandon',
    name: 'Abandonner',
    during: 'Abandon…',
    variant: 'destructive',
    says: 'Fleet cesse de le suivre. Son agent, sa branche et sa PR restent comme ils sont',
  },
] as const;
type Stop = (typeof stops)[number];

/**
 * What ends or stops an order asks why first. The reason, kept with the order, stays until it is done. Asked from the menu
 * of a work, the question names it (`of`), and waits itself for what it `sent`.
 */
function Ends({ scope, order, stop: { act, name, during, variant, says }, open, toggled, back, off, send, of, sent }: {
  scope: Scope;
  order: OrderRow;
  stop: Stop;
  open: boolean;
  toggled: (open: boolean) => void;
  back?: () => HTMLElement | null;
  off: boolean;
  send: (act: Act) => Promise<boolean>;
  of?: string;
  sent?: Sent;
}) {
  const draft = draftAt<string>(`${cachePrefix(scope)}order:${order.id}:${act}:draft`);
  const reason = draft.use() ?? '';
  const limit = limited(reason.trim(), { bytes: 1000 });
  /** It closes once that is done, even when it was asked before this question opened, or elsewhere. */
  const waited = useRef(false);
  useEffect(() => {
    if (waited.current && !sent?.wait && !sent?.problem) toggled(false);
    waited.current = !!sent?.wait;
  });
  return (
    <AlertDialog
      open={open}
      toggled={toggled}
      back={back}
      sent={sent}
      title={of === undefined ? `${name} cet ordre ?` : `${name} «\u00a0${of}\u00a0»\u00a0?`}
      action={name}
      during={during}
      variant={variant}
      disabled={!reason.trim() || !!limit.past || off}
      confirm={async () => {
        if ((await send({ act, id: order.id, reason: reason.trim() })) && draft.get() === reason) draft.set(null);
      }}
    >
      <p className="m-0 text-muted-foreground">
        {says}
        {of !== undefined && act === 'suspend' && ', dans Usine'}.
      </p>
      <label className={`${label} mt-3`}>
        Pourquoi
        <Textarea className="[--rows:6]" rows={2} readOnly={!!sent?.wait} limit={limit} value={reason} onChange={(e) => draft.set(e.currentTarget.value)} />
      </label>
      {draft.refused() && <Unkept className="mt-3" />}
    </AlertDialog>
  );
}

/**
 * What the owner can do of an order that goes on: the act that frees it, and those that stop it, which a menu asks for.
 * The one that was pressed has the place of the first until it is over, with what it waits for.
 */
export function useActs({ scope, order, offline, lost, acted }: { scope: Scope; order: OrderRow; offline: boolean; lost: boolean; acted: () => void }) {
  const { wait, busy, problem, row = order, send, of } = useAct(scope, acted, order);
  const [asked, ask] = useState<Stop['act']>();
  const stopping = useRef<HTMLButtonElement>(null);
  const id = useId();
  const waits = busy || !!wait;
  const off = offline || waits;
  /** While one of them waits they stay as it was pressed: what the order offers since would take its place. */
  const goes = row.closedAt === null && !lost && !!scope.board.desktop.lines;
  const can = (act: string) => goes && !!row.acts?.includes(act);
  /** Somebody else did it meanwhile. */
  if (asked === 'suspend' && !can('suspend')) ask(undefined);
  const contested = objections(row) > 0;
  /** What held it says so still while Fleet reads it again, or once it is put aside: it is not its owner's to lift then. */
  const stuck = goes && row.who === 'owner' && !!row.hold?.includes('`fleet order retry ');
  const stop = stops.find(({ act }) => waits && of(act).act);
  const during = (act: string, word: string) => ({ disabled: off, waiting: of(act).busy && word, wait: of(act).wait });
  return {
    wait,
    problem,
    waits,
    frees: stop ? (
      <Button key={stop.act} ref={stopping} variant="outline" {...during(stop.act, stop.during)}>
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
    tools: stops.filter(({ act }) => (act === 'abandon' ? goes : can(act))).map(({ act, name }) => ({ label: `${name}…`, open: () => ask(act), disabled: off })),
    asks: goes && stops.map((stop) => (
      <Ends key={stop.act} scope={scope} order={order} stop={stop} open={asked === stop.act} toggled={(open) => ask(open ? stop.act : undefined)} back={() => stopping.current} off={off} send={send} />
    )),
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
  const [asked, ask] = useState<{ act: Stop['act']; order: OrderRow; of: string; open: boolean }>();
  const open = !!asked?.open;
  useLayoutEffect(() => {
    if (!open) return;
    asking(true);
    return () => asking(false);
  }, [open]);
  const listed = orders?.find(({ id }) => id === (open ? asked!.order.id : work?.order));
  const order = listed ?? asked?.order;
  const { wait, busy, row = listed, send, of } = useAct(scope, acted, order, open);
  const off = offline || busy || !!wait;
  const can = (act: string) => !!row?.acts?.includes(act);
  const close = () => ask((one) => one && { ...one, open: false });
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
              disabled: off && !of('resume').wait,
              open() {
                void send({ act: 'resume', id: listed.id });
                leads(listed.id);
              },
            }}
          />
        )}
        {/* The one that waits opens again, and says so. */}
        {stops.filter(({ act }) => act === 'abandon' || can(act)).map(({ act, name }) => (
          <ToolLine key={act} tool={{ label: `${name}…`, disabled: off && !of(act).wait, open: () => ask({ act, order: listed, of: work!.name, open: true }) }} />
        ))}
      </>
    ),
    question: order && stops.map((stop) => (
      <Ends key={stop.act} scope={scope} order={order} stop={stop} open={open && asked!.act === stop.act} toggled={close} off={off} send={send} of={asked?.of ?? ''} sent={of(stop.act)} />
    )),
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
  const { busy } = useAct(scope, () => {}, order, false);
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
  const { wait, problem } = useAct(scope, () => {}, order);
  if (quiet || (!wait && !problem)) return null;
  return (
    <div className="flex flex-wrap items-center gap-x-3">
      {wait && (
        <Button variant="outline" className={`mb-2 ${wait.reading ? '' : 'data-waiting:hidden'}`} waiting="Envoi…" wait={wait}>
          Vérifier l’envoi
        </Button>
      )}
      <WaitingLine className="mb-2 phone:mb-2" wait={wait} problem={problem} />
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
  const [busy, setBusy] = useState(false);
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
  };
  /** Over `revision`, which is the one that the changes shown were compared with. */
  async function save(revision: string | null, whole: Workflow = now, done = 'Enregistré. Les prochains ordres suivront cette ligne.') {
    if (busy) return;
    setBusy(true);
    try {
      const reply = await exchange(scope, 'line', { project, revision: revision ?? undefined, workflow: whole });
      // Another editor of this line can have gone on writing.
      const later = kept.get();
      if (reply.refused) {
        settle(reply);
        setSaid({ tone: 'bad', text: `${refusal(reply.refused)}.` });
      } else {
        if (whole === now && later === typed) kept.set(null);
        // Only what a proposal became was saved: the rest of the draft goes on from there.
        else if (whole !== now && later) kept.set({ revision: reply.revision, draft: later.draft });
        setSaid({ tone: 'good', text: done });
      }
      setRead(reply);
      setStep('edit');
    } catch (error) {
      setSaid({ tone: 'bad', text: unsent(error) ?? `${why(error)}. Rouvre cette ligne pour voir si elle a changé.` });
    }
    setBusy(false);
  }
  const lessons = read.lessons.filter((one) => changes(now, taught(now, one), read.recipe.wakes).length > 0);
  const refuse = (lesson: Lesson) =>
    // Alone, on the line as it is saved: a draft beside it is neither sent nor lost.
    save(
      read.revision,
      { ...read.workflow, dismissed: [...read.workflow.dismissed, lesson.id] },
      'Proposition écartée. Elle ne reviendra pas.',
    );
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
      <div role="status" className="text-sm/5 empty:hidden">
        {said?.tone === 'good' && <StatusLabel tone="success">{said.text}</StatusLabel>}
      </div>
      {said?.tone === 'bad' && !moved && <Problem>{said.text}</Problem>}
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
                <span className="mt-1 flex flex-wrap gap-2">
                  <Button variant="outline" onClick={() => change(drafted(taught(now, lesson)))}>
                    Ajouter à la ligne
                  </Button>
                  <Button variant="ghost" disabled={offline || busy || moved} onClick={() => refuse(lesson)}>
                    Écarter
                  </Button>
                </span>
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
            <Button variant="default" disabled={wrong.length > 0} onClick={() => setStep('review')}>
              Revoir {made.length > 1 ? `les ${made.length} changements` : 'le changement'}
            </Button>
          ) : (
            <>
              <Button variant="default" disabled={offline || busy || wrong.length > 0} onClick={() => save(read.revision)}>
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
        </div>
      )}
    </article>
  );
}
