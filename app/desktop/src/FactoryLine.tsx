import { useEffect, useId, useRef, useState, type ReactNode, type Ref } from 'react';
import { Disclosure } from '#components/disclosure';
import { Rail } from '#components/rail';
import { StatusLabel } from '#components/status-label';
import { AlertDialog } from '#components/ui/alert-dialog';
import { Button } from '#components/ui/button';
import { Input, verbatim } from '#components/ui/input';
import { NativeSelect } from '#components/ui/native-select';
import { Textarea } from '#components/ui/textarea';
import { failureOf, failures, unsent } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange } from './dialogue';
import { draftAt, Unkept } from './draft';
import { expectationNames, line as stations, pieceName, type OrderRow } from './factory';
import { objections } from './flow';
import { RuleHistory } from './FactoryRules';
import {
  adds,
  cameOf,
  changes,
  drafted,
  mistakes,
  refusal,
  seenIn,
  slugOf,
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
import { onToField } from './phone';
import { excess, inOne } from './writing';

const why = (error: unknown) => failures[failureOf(error)] ?? 'Demande impossible';
const label = 'grid gap-1 text-sm/5';
const hint = 'text-xs/5 text-muted-foreground';
const list = new Intl.ListFormat('fr');

export function Problem({ children, ref }: { children?: ReactNode; ref?: Ref<HTMLDivElement> }) {
  return (
    <div ref={ref} role="alert" className="text-sm/5 empty:hidden">
      {children && (
        <StatusLabel as="p" tone="warning" className="m-0 whitespace-pre-line">
          {children}
        </StatusLabel>
      )}
    </div>
  );
}

/** Sends one act, and says what came of it. Without an answer, nobody knows: the list tells. */
export function useAct(scope: Scope, done: (order: string) => void) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string>();
  /** Whether it is done, for sure. */
  async function send(act: Act) {
    if (busy) return false;
    setBusy(true);
    setProblem(undefined);
    let order: string | null | undefined;
    try {
      const reply = await exchange(scope, 'order', act);
      order = reply.order;
      if (order) done(order);
      else setProblem(`${refusal(reply.refused ?? 'Fleet a refusé')}.`);
    } catch (error) {
      setProblem(unsent(error) ?? `${why(error)}. La demande est peut-être passée quand même : regarde la liste avant de recommencer.`);
    }
    setBusy(false);
    return !!order;
  }
  return { busy, problem, send };
}

/** What ends or stops an order asks why first. The reason, kept at `at`, stays until it is done. */
function Ends({ name, during, at, variant, off, confirm, children }: { name: string; during: string; at: string; variant?: 'default'; off: boolean; confirm: (reason: string) => Promise<boolean>; children: ReactNode }) {
  const draft = draftAt<string>(at);
  const reason = draft.use() ?? '';
  const extra = excess(reason.trim(), { bytes: 1000 });
  return (
    <AlertDialog
      trigger={
        <Button variant="outline" disabled={off}>
          {name}…
        </Button>
      }
      title={`${name} cet ordre ?`}
      action={name}
      variant={variant}
      disabled={!reason.trim() || !!extra || off}
      during={during}
      confirm={() => confirm(reason.trim()).then((done) => done && draft.get() === reason && draft.set(null))}
    >
      <p className="m-0 text-muted-foreground">{children}</p>
      <label className={`${label} mt-3`}>
        Pourquoi
        <Textarea rows={2} excess={extra} value={reason} onChange={(e) => draft.set(e.currentTarget.value)} />
      </label>
      {draft.refused() && <Unkept className="mt-3" />}
    </AlertDialog>
  );
}

/** What the owner can do of an order that goes on. `children` is what they can do elsewhere. */
export function Acts({ scope, order, offline, acted, children }: { scope: Scope; order: OrderRow; offline: boolean; acted: () => void; children?: ReactNode }) {
  const { busy, problem, send } = useAct(scope, acted);
  const can = (act: string) => !!order.acts?.includes(act);
  const stopped = !!order.hold?.includes('`fleet order retry ');
  const contested = objections(order) > 0;
  const at = `${cachePrefix(scope)}order:${order.id}:`;
  const id = useId();
  const retry = stopped && (
    <Button variant="default" disabled={offline || busy} aria-describedby={contested ? id : undefined} during={contested ? 'Demande…' : 'Relance…'} onClick={() => send({ act: 'retry', id: order.id })}>
      {contested ? 'Faire vérifier' : 'Relancer'}
    </Button>
  );
  return (
    <div className="grid gap-2">
      <div className="flex flex-wrap gap-2">
        {contested && retry}
        {children}
        {!contested && retry}
        {can('resume') && (
          <Button variant="default" disabled={offline || busy} during="Reprise…" onClick={() => send({ act: 'resume', id: order.id })}>
            Reprendre
          </Button>
        )}
        {can('suspend') && (
          <Ends name="Suspendre" during="Suspension…" at={at + 'suspend:draft'} variant="default" off={offline || busy} confirm={(reason) => send({ act: 'suspend', id: order.id, reason })}>
            Fleet ne réveille plus son agent et ne lance plus de relecture. Ce qui tourne déjà va à son terme. Tu le reprends quand tu veux.
          </Ends>
        )}
        <Ends name="Abandonner" during="Abandon…" at={at + 'abandon:draft'} off={offline || busy} confirm={(reason) => send({ act: 'abandon', id: order.id, reason })}>
          Fleet cesse de le suivre. Son agent, sa branche et sa PR restent comme ils sont.
        </Ends>
      </div>
      {contested && (
        <p id={id} className="m-0 max-w-[62ch] text-muted-foreground">
          Faire vérifier lance une relecture de plus, sur la version actuelle, par un autre modèle que celui de son agent.
        </p>
      )}
      <Problem>{problem}</Problem>
    </div>
  );
}

/**
 * The line of a project. With a `task`, asked about once its owner pauses, it says which reserved
 * names the task writes as a path. An older daemon refuses the question: nothing is said then.
 */
function useLine(scope: Scope, offline: boolean, project: string, task?: string) {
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
        <StatusLabel as="p" tone="warning" className="m-0">
          Cette demande nomme {list.format(named)}. Aucun ordre n’y touche, même si elle l’autorise : si c’est ce qui doit changer, fais-le faire hors d’un ordre.
        </StatusLabel>
      )}
    </div>
  );
}

type Typed = { task: string; expected?: string; mustNotChange?: string; slug?: string; project?: string };

/** A request to carry to a PR. */
export function NewOrder({ scope, projects, expects, offline, started }: { scope: Scope; projects: string[]; expects: boolean; offline: boolean; started: (order: string) => void }) {
  const draft = draftAt<Typed>(`${cachePrefix(scope)}order:draft`);
  const typed = draft.use();
  const form: Typed = { task: '', ...typed };
  const project = form.project && projects.includes(form.project) ? form.project : projects[0];
  // With the project that shows: another one can be the first of the list once this opens again.
  const change = (part: Partial<Typed>) => draft.set({ ...form, project, ...part });
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  const { busy, problem, send } = useAct(scope, (order) => {
    // The form can have been left, and what it held changed since: then it stays as it is.
    if (draft.get() !== typed) return;
    change({ task: '', expected: undefined, mustNotChange: undefined, slug: undefined });
    if (here.current) started(order);
  });
  const refused = useRef<HTMLDivElement>(null);
  const from = useRef<HTMLElement>(null);
  /** On a phone the button stays in sight, and its answer can come lower than the page shows. */
  useEffect(() => {
    if (!problem) return;
    refused.current?.scrollIntoView({ block: 'nearest' });
    // Closed while the order started, the field has lost the focus.
    if (document.activeElement === document.body) onToField(from.current);
  }, [problem]);
  const slug = form.slug ?? slugOf(form.task);
  const said = (text = '') => (expects ? inOne(text) : '');
  const extra = {
    task: excess(form.task.trim(), { bytes: 64 * 1024 }),
    expected: excess(said(form.expected), { characters: 300 }),
    mustNotChange: excess(said(form.mustNotChange), { characters: 300 }),
  };
  const line = useLine(scope, offline, project);
  const kept = line && [...new Set([...line.recipe.keep, ...line.workflow.keep])];
  const open = line ? opens(line) : [];
  const id = useId();
  return (
    <form
      aria-label="Nouvel ordre"
      className="grid content-start gap-5"
      onSubmit={(e) => {
        e.preventDefault();
        from.current = document.activeElement as HTMLElement;
        if (!offline) void send({ act: 'start', project, slug: slug.trim(), task: form.task.trim(), expected: said(form.expected) || undefined, mustNotChange: said(form.mustNotChange) || undefined });
      }}
    >
      <header className="grid gap-1.5">
        <h3 className="m-0 text-lg/6 font-semibold">Nouvel ordre</h3>
        <p className="m-0 text-sm/5 text-muted-foreground">
          Une demande, un changement, une PR. Un agent la porte jusqu’à ce qu’elle soit prête, et tu fusionnes.
        </p>
      </header>
      {/* What is typed while it starts would go with it. */}
      <fieldset disabled={busy} className="m-0 grid gap-5 border-0 p-0">
        {projects.length > 1 && (
          <label className={label}>
            Projet
            <NativeSelect value={project} onChange={(e) => change({ project: e.currentTarget.value })}>
              {projects.map((one) => (
                <option key={one}>{one}</option>
              ))}
            </NativeSelect>
          </label>
        )}
        <label className={label}>
          Demande
          <Textarea
            rows={9}
            required
            excess={extra.task}
            value={form.task}
            placeholder="Ce qui doit changer, pourquoi, et comment on saura que c’est bon."
            aria-describedby={id}
            onChange={(e) => change({ task: e.currentTarget.value })}
          />
          <span id={id} className={`${hint} empty:hidden`}>
            {!!kept?.length && `Fichiers et dossiers réservés : ${list.format(kept)}. Un ordre n’y touche pas, même si la demande l’autorise. Fais-les changer hors d’un ordre.`}
            {!!open.length && ` Exception : sous ${list.format(open)}, un ordre change ce que la demande dit. Chaque version reçoit alors une relecture de sécurité.`}
          </span>
        </label>
        {draft.refused() && <Unkept />}
        <Named scope={scope} offline={offline} project={project} task={form.task} />
        {expects && (
          <>
            <label className={label}>
              {expectationNames.expected}
              <Textarea rows={1} excess={extra.expected} value={form.expected ?? ''} onChange={(e) => change({ expected: e.currentTarget.value })} />
              <span className={hint}>Facultatif. Une chose qu’on peut voir ou tester une fois le changement fait.</span>
            </label>
            <label className={label}>
              {expectationNames.mustNotChange}
              <Textarea rows={1} excess={extra.mustNotChange} value={form.mustNotChange ?? ''} onChange={(e) => change({ mustNotChange: e.currentTarget.value })} />
              <span className={hint}>Facultatif. La relecture dit si le changement respecte ces deux phrases, et tu les revois avant de fusionner.</span>
            </label>
          </>
        )}
        <label className={label}>
          Nom
          <Input
            required
            pattern="[a-z0-9][a-z0-9\-]{0,29}"
            title="Minuscules, chiffres et tirets, 30 au plus"
            value={slug}
            onChange={(e) => change({ slug: e.currentTarget.value || undefined })}
          />
          <span className={hint}>Il nomme la branche et l’espace de travail.</span>
        </label>
      </fieldset>
      <Problem ref={refused}>{problem}</Problem>
      <div data-part="sends">
        <Button type="submit" variant="default" waiting={busy && 'Lancement…'} disabled={offline || !form.task.trim() || Object.values(extra).some(Boolean)}>
          Lancer sur {project}
        </Button>
      </div>
    </form>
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
  const refuse = (lesson: Pick<Lesson, 'id'>) =>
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
                    excess={excess(inOne(one.ask), { characters: 300 })}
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
      {step === 'edit' && read.health && (
        <RuleHistory
          health={read.health}
          now={scope.board.at}
          guidance={now.guidance}
          refuse={refuse}
          disabled={offline || busy || moved}
          remove={(label) => change({ guidance: draft.guidance.split('\n').filter((s) => s.trim() !== label).join('\n') })}
        />
      )}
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
