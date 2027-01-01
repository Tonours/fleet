import { ChevronDown, CornerDownLeft, Pencil } from 'lucide-react';
import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { flushSync } from 'react-dom';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Field, Textarea } from '#components/ui/textarea';
import type { Scope } from './desktop';
import { cachePrefix, composing, launches } from './dialogue';
import { draftAt, Unkept } from './draft';
import { expectationNames, titleOf, type OrderRow } from './factory';
import { Caution, Named, useAct, useLine } from './FactoryLine';
import { opens, slugOf, type Act } from './line';
import { assemble, pastedLimit, type Paste } from './pasted';
import { PastedRow, usePasted } from './PastedText';
import { actOf, onToField } from './phone';
import { alikeOf, projectsIn } from './sentence';
import { WaitingLine } from './waiting-line';
import { inOne, limited } from './writing';

/** `chosen` is the project that the owner took in the list. The one that the sentence names is read there each time. */
type Typed = { task: string; pastes?: readonly Paste[]; expected?: string; mustNotChange?: string; slug?: string; chosen?: string };

const writtenAt = (scope: Scope) => draftAt<Typed>(`${cachePrefix(scope)}order:draft`);
/** Starts the form with words that the search did not find, when no request is already written. */
export function seedNewWork(scope: Scope, task: string) {
  const draft = writtenAt(scope);
  if (draft.get()?.task?.trim() || draft.get()?.pastes?.length) return;
  draft.set({ ...draft.get(), task });
}
/** A name that Fleet takes stays as it was written. */
const nameOf = (text = '') => (/^[a-z0-9][a-z0-9-]{0,29}$/.test(text) ? text : slugOf(text));
const list = new Intl.ListFormat('fr');
const quiet = 'text-muted-foreground';
const command = /Mac|iP/.test(navigator.userAgent) ? '⌘' : 'Ctrl';
/** What the review reads beside the request, with what each one is for. */
const kinds = [
  ['expected', 'Ce qu’on pourra tester'],
  ['mustNotChange', 'Ce qui reste tel quel'],
] as const;

/** Ctrl or Cmd with Enter presses the act from a word of the page, as it does from its fields. */
function pressFromWord(e: KeyboardEvent) {
  const act = !e.defaultPrevented && launches(e.nativeEvent) && actOf(e.target as Element);
  if (!act) return;
  e.preventDefault();
  if (!e.repeat) act.click();
}

/** The name of a work: the one that its sentence gives, until the owner writes another. */
function Name({ name, own, off, set }: { name: string; own?: string; off: boolean; set: (own?: string) => void }) {
  const [before, edit] = useState<{ own?: string }>();
  const word = useRef<HTMLButtonElement>(null);
  const end = (kept?: string) => {
    if (!off) set(nameOf(kept) || undefined);
    edit(undefined);
  };
  if (before)
    return (
      <Input
        autoFocus
        aria-label="Nom du travail"
        className="w-auto max-w-72 min-w-0 flex-[1_1_10rem]"
        readOnly={off}
        value={own ?? name}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => set(e.currentTarget.value)}
        onBlur={() => end(own)}
        onKeyDown={(e) => {
          if (off || (e.key !== 'Enter' && e.key !== 'Escape') || launches(e.nativeEvent) || composing(e.nativeEvent)) return;
          e.preventDefault();
          flushSync(() => end(e.key === 'Enter' ? own : before.own));
          word.current?.focus();
        }}
      />
    );
  return (
    <button
      ref={word}
      type="button"
      className="word"
      data-empty={!name || undefined}
      disabled={off}
      aria-label={name ? `Nom du travail : ${name}. Le changer` : 'Nom du travail : aucun. L’écrire'}
      onClick={() => edit({ own })}
    >
      <span className="truncate">{name || 'quel nom ?'}</span>
      <Pencil aria-hidden />
    </button>
  );
}

/** What no work of a project touches, and what one changes only when its request says so. */
function Reserved({ id, scope, offline, project }: { id: string; scope: Scope; offline: boolean; project: string }) {
  const line = useLine(scope, offline, project);
  const kept = line && [...new Set([...line.recipe.keep, ...line.workflow.keep])];
  const open = line ? opens(line) : [];
  return (
    <p id={id} className="m-0 empty:hidden">
      {!!kept?.length && `Fichiers et dossiers réservés : ${list.format(kept)}. Aucun travail lancé d’ici n’y touche, même si la demande l’autorise : pour les changer, passe par un terminal.`}
      {!!open.length && ` Exception : sous ${list.format(open)}, un travail change ce que la demande dit. Chaque version reçoit alors une relecture de sécurité.`}
    </p>
  );
}

/** What a sentence is read against. */
interface Known {
  /** The ones that take orders. */
  projects: string[];
  /** Every order that this window knows. */
  orders: OrderRow[];
}

/**
 * The launch of a work. It is held over its page, which can be left: who comes back finds it on its way, then what came
 * of it.
 */
export function useLaunch(scope: Scope, started: (order: string, name: string) => void) {
  const written = writtenAt(scope);
  const typed = useRef<Typed>(null);
  const [sent, setSent] = useState<{ project?: string } & Known>({ projects: [], orders: [] });
  const { send, ...answer } = useAct(scope, (order) => {
    const writtenSince = written.get() !== typed.current;
    if (!writtenSince) written.set(null);
    const full = assemble(typed.current!.task, typed.current!.pastes);
    started(order, titleOf(full) || nameOf(typed.current!.slug));
  });
  return {
    ...answer,
    sent,
    start(act: Extract<Act, { act: 'start' }>, known: Known) {
      typed.current = written.get();
      setSent({ project: act.project, ...known });
      void send(act);
    },
  };
}

interface Props extends Known {
  scope: Scope;
  /** The daemon takes the two sentences that the review reads. */
  expects: boolean;
  offline: boolean;
  /** What led here: each time, the page is at its top and its sentence takes the focus. */
  aim?: unknown;
  launch: ReturnType<typeof useLaunch>;
  /** Leads to an order that is there already. */
  show: (order: string) => void;
}

/**
 * A work starts from a sentence. The page says which project it reads there. When it reads none, or more than one, it
 * asks, and takes none by itself. The same words as an order that goes on lead to it, and start nothing.
 */
export function NewWork({ scope, expects, offline, aim, launch, show, ...known }: Props) {
  const draft = writtenAt(scope);
  const form: Typed = { task: '', ...draft.use() };
  const pastes = form.pastes ?? [];
  const fullTask = assemble(form.task, pastes);
  const change = (part: Partial<Typed>) => draft.set({ ...form, ...part });
  const { busy, wait, problem, refused, sent, start, forget } = launch;
  /** While it starts, the page stays as it was sent: the list can have the order before its answer comes. */
  const { projects, orders } = busy ? sent : known;
  /** What came of it was read here. */
  useEffect(() => forget, []);
  const field = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    field.current?.closest('.scroller')?.scrollTo(0, 0);
    onToField(field.current);
  }, [aim]);
  const answer = useRef<HTMLDivElement>(null);
  const from = useRef<HTMLElement>(null);
  /** On a phone the button stays in sight, and its answer can come lower than the page shows. */
  useEffect(() => {
    if (!problem) return;
    answer.current?.scrollIntoView({ block: 'nearest' });
    const lost = document.activeElement === document.body;
    if (lost) onToField(from.current);
  }, [problem]);

  const empty = !fullTask.trim();
  const choice = useRef<HTMLSelectElement>(null);
  const chosen = projects.find((one) => one === form.chosen);
  /** The one that was chosen takes no more: neither the sentence nor the only one left takes its place. */
  const gone = !!form.chosen && !chosen;
  const several = projects.length > 1 || gone;
  const named = projectsIn(fullTask, projects);
  const read = several ? (named.length === 1 ? named[0] : undefined) : projects[0];
  const project = gone ? undefined : (chosen ?? read);
  const unsettled = chosen ? !named.includes(chosen) && named.length > 0 : named.length > 1;
  const slug = nameOf(form.slug) || slugOf(fullTask);
  const said = (text = '') => (expects ? inOne(text) : '');
  const expected = said(form.expected);
  const mustNotChange = said(form.mustNotChange);
  const fullTaskLimit = limited(fullTask.trim(), { bytes: 64 * 1024 });
  const leadingBytes = new TextEncoder().encode(form.task.slice(0, form.task.length - form.task.trimStart().length)).length;
  const { limit: taskLimit, over: overPastes } = pastedLimit(form.task, pastes, fullTaskLimit, 64 * 1024 + leadingBytes);
  const limits = {
    task: taskLimit,
    expected: limited(expected, { characters: 300 }),
    mustNotChange: limited(mustNotChange, { characters: 300 }),
  };
  const pasted = usePasted({
    field,
    words: form.task,
    pastes,
    readOnly: busy,
    change: ({ words: nextTask, pastes: nextPastes }) =>
      change({ task: nextTask, pastes: nextPastes.length ? [...nextPastes] : undefined }),
  });
  const refusedElsewhere = refused && project !== sent.project;
  const alike = alikeOf(fullTask, { project, slug }, orders);
  const twin = alike?.same ? alike.order : undefined;
  const off = !twin && (offline || empty || (!!project && !slug) || Object.values(limits).some(({ past }) => past));

  function go() {
    if (off) return;
    if (twin) {
      const onlyWrittenHere = expected || mustNotChange;
      if (!onlyWrittenHere) {
        pasted.reset();
        draft.set(null);
      }
      show(twin.id);
    } else if (project) {
      pasted.reset();
      start({ act: 'start', project, slug, task: fullTask.trim(), expected: expected || undefined, mustNotChange: mustNotChange || undefined }, known);
    } else {
      choice.current?.focus();
      choice.current?.showPicker?.();
    }
  }

  const id = useId();
  const requestId = useId();
  const there = alike && alike.order.project !== project && ` dans ${alike.order.project}`;
  const link = alike && (
    <Button variant="link" className="inline-block truncate rounded-none border-0 p-0 align-bottom font-normal text-foreground pointer-coarse:-my-3" onClick={() => (twin ? go() : show(alike.order.id))}>
      {alike.order.title ?? alike.order.slug}
    </Button>
  );
  return (
    <form
      aria-label="Nouveau travail"
      data-part="begin"
      noValidate
      onKeyDown={pressFromWord}
      onSubmit={(e) => {
        e.preventDefault();
        from.current = document.activeElement as HTMLElement;
        go();
      }}
    >
      <h1 tabIndex={-1} className="outline-none">Nouveau travail</h1>
      <div className="grid">
        <label htmlFor={requestId} className="sr-only">Demande</label>
        <PastedRow
          pastes={pastes}
          over={overPastes}
          readOnly={busy}
          onOpen={pasted.open}
          onRemove={pasted.remove}
          className="pb-2"
        />
        {pasted.ui}
        <Field
          id={requestId}
          ref={field}
          box="request"
          className="block w-full pr-2 [--over:0px] [--under:0px]"
          rows={2}
          required
          readOnly={busy}
          limit={limits.task}
          value={form.task}
          placeholder={several ? 'Que faut-il faire, et dans quel projet ?' : 'Que faut-il faire ?'}
          aria-describedby={project && id}
          onBlur={pasted.onBlur}
          onPaste={pasted.onPaste}
          onInput={pasted.onInput}
          onKeyDown={(e) => void pasted.onKeyDown(e)}
          onChange={(e) => pasted.onEdit(e.currentTarget.value)}
        />
      </div>
      {draft.refused() && <Unkept />}
      {project && <Named scope={scope} offline={offline} project={project} task={fullTask} />}
      {expects && (
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,15rem),1fr))] gap-x-5 gap-y-3">
          {kinds.map(([kind, hint]) => (
            <label key={kind} className="grid content-start gap-1 text-foreground">
              <span>
                {expectationNames[kind]} <span className={`ml-1 ${quiet}`}>facultatif</span>
              </span>
              <Textarea className="[--rows:8]" rows={1} readOnly={busy} limit={limits[kind]} value={form[kind] ?? ''} placeholder={hint} onChange={(e) => change({ [kind]: e.currentTarget.value })} />
            </label>
          ))}
          <p className="col-span-full -mt-1 mb-0">La relecture dira si ces deux phrases tiennent. Elles sont fixées au lancement.</p>
        </div>
      )}
      <div data-part="phrase">
        <div>
          Dans
          {several ? (
            <span className="word" data-empty={!project || undefined}>
              <select ref={choice} aria-label="Projet" required disabled={busy} value={project ?? ''} onChange={(e) => change({ chosen: e.currentTarget.value })}>
                {!project && <option value="">quel projet ?</option>}
                {projects.map((one) => (
                  <option key={one}>{one}</option>
                ))}
              </select>
              <span aria-hidden className="truncate">
                {project ?? 'quel projet ?'}
              </span>
              <ChevronDown aria-hidden />
            </span>
          ) : (
            <span className="font-medium">{project}</span>
          )}
          {several && (
            <span aria-live="polite" className={quiet}>
              {gone ? (
                `${form.chosen} ne prend plus de travail`
              ) : unsettled ? (
                `ta phrase nomme ${list.format(named)}`
              ) : !project ? (
                empty ? 'ta phrase peut le dire' : 'ta phrase ne le dit pas'
              ) : (
                !chosen && (
                  <>
                    <span className="sr-only">{project}, </span>lu dans ta phrase
                  </>
                )
              )}
            </span>
          )}
        </div>
        <div>
          sous le nom
          {empty && !form.slug ? <span className={quiet}>que donnera ta phrase</span> : <Name name={slug} own={form.slug} off={busy} set={(own) => change({ slug: own })} />}
        </div>
      </div>
      <div ref={answer} role="alert" className="text-sm/5 empty:hidden">
        {refused && !refusedElsewhere && <Caution tone="destructive">Fleet ne l’a pas lancé. {problem} Ta demande reste ici.</Caution>}
      </div>
      <div data-part="sends">
        <Button type="submit" variant="default" atOnce waiting={busy && 'Lancement…'} wait={wait} disabled={off}>
          {twin ? 'Voir ce travail' : project ? `Lancer sur ${project}` : empty ? 'Lancer' : 'Choisir le projet'}
          <kbd aria-hidden className="inline-flex items-center gap-1 font-sans font-normal opacity-70 phone:hidden">
            {command}
            <CornerDownLeft className="size-3" />
          </kbd>
        </Button>
        <WaitingLine wait={wait} problem={refused || twin ? undefined : problem}>
          <p aria-live="polite" className="m-0 empty:hidden">
            {twin && twin.closedAt !== null && 'Déjà fusionné sous ce nom. Change le nom pour le refaire.'}
            {twin?.closedAt === null && (
              <>
                Déjà lancé avec ces mots{there} : {link}
              </>
            )}
            {!twin && offline && !empty && 'Fleet ne répond plus : ta demande reste ici.'}
            {!twin && !offline && alike && (
              <>
                Un travail proche avance déjà{there} : {link}
              </>
            )}
          </p>
        </WaitingLine>
      </div>
      {project && <Reserved id={id} scope={scope} offline={offline} project={project} />}
    </form>
  );
}
