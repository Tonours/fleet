import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { MenuChoice, ToolMenu } from '#components/tool-menu';
import { Button, firstClick, type Wait } from '#components/ui/button';
import { Input, verbatim } from '#components/ui/input';
import { Textarea } from '#components/ui/textarea';
import { inSentence, unsent } from './board';
import type { Scope } from './desktop';
import { cachePrefix, composing, exchange, launches } from './dialogue';
import { draftAt, Unkept } from './draft';
import { pieceName } from './factory';
import { refusedBeforeSending } from './FactoryLine';
import { RuleHistory } from './FactoryRules';
import {
  adds,
  calls,
  cameOf,
  changes,
  compared,
  drafted,
  lineChanged,
  mistakes,
  opens,
  refusal,
  rows,
  ruled,
  sameLine,
  seenIn,
  taught,
  troubleOf,
  written,
  type Draft,
  type Lesson,
  type ProjectLine,
} from './line';
import { moving } from './motion';
import { onToField } from './phone';
import { UndoLine } from './undo';
import { until, WaitingLine, whyNot } from './waiting-line';
import { inOne, limited } from './writing';

type Typed = { revision: string | null; draft: Draft };
type Step = Draft['steps'][number];
type Removal = { at: number; step: Step };
type Part = keyof typeof rows;
interface Editor {
  kept: ReturnType<typeof draftAt<Typed>>;
  current: () => Draft;
  change: (part: Partial<Draft>) => void;
}

const keys = new WeakMap<Step, number>();
let next = 0;
const cachedLines = new Map<string, ProjectLine>();
function keyOf(step: Step) {
  if (!keys.has(step)) keys.set(step, ++next);
  return keys.get(step)!;
}

function Instructions({ kept, current, change }: Editor) {
  const text = kept.useOf(() => current().guidance);
  const hint = useId();
  return (
    <label className="grid gap-1">
      Consignes pour l’agent
      <Textarea aria-describedby={hint} rows={3} value={text} limit={ruled(text)} onChange={(e) => change({ guidance: e.currentTarget.value })} />
      <span id={hint} className="fact">
        Une par ligne. Il les lit avec la demande.
      </span>
    </label>
  );
}

function Extra({ kept, current, change, removed }: Editor & { removed: (one: Removal) => void }) {
  const steps = kept.useOf(() => current().steps);
  const box = useRef<HTMLDivElement>(null);
  const remove = (at: number) => {
    const group = box.current!;
    const items = [...group.querySelectorAll<HTMLElement>(':scope > :not([inert])')];
    const timed = moving();
    const height = group.offsetHeight;
    const before = items.map((el) => el.offsetTop);
    if (timed) {
      const ghost = items[at].cloneNode(true) as HTMLElement;
      ghost.inert = true;
      ghost.removeAttribute('data-step');
      Object.assign(ghost.style, { position: 'absolute', top: before[at] + 'px', width: '100%' });
      group.append(ghost);
      const fade = ghost.animate([{}, { opacity: 0 }], { ...timed('leave', 'in'), fill: 'forwards' });
      fade.onfinish = fade.oncancel = () => ghost.remove();
    }
    flushSync(() => {
      change({ steps: steps.filter((_, i) => i !== at) });
      removed({ at, step: steps[at] });
    });
    if (timed) {
      group.animate([{ height: height + 'px' }, { height: group.offsetHeight + 'px' }], timed('settle', 'out'));
      items
        .slice(at + 1)
        .forEach((el, i) => el.animate([{ translate: '0 ' + (before[at + i + 1] - el.offsetTop) + 'px' }, { translate: '0 0' }], timed('settle', 'out')));
    }
    group.querySelector<HTMLButtonElement>(':scope > button')?.focus({ preventScroll: true });
  };
  return (
    <fieldset className="m-0 min-w-0 border-0 p-0">
      <legend className="mb-1 p-0">Étapes en plus</legend>
      <div ref={box} className="relative grid content-start gap-3">
        {steps.map((one, i) => {
          const set = (part: Partial<Step>) => {
            const updated = { ...one, ...part };
            keys.set(updated, keyOf(one));
            change({ steps: steps.map((step, index) => (i === index ? updated : step)) });
          };
          return (
            <div data-step key={keyOf(one)} className="grid gap-2 @xl:grid-cols-[10rem_minmax(0,1fr)_auto]">
              <Input
                {...verbatim}
                aria-label={`Nom de l’étape ${i + 1}`}
                placeholder="journal"
                value={one.name}
                onChange={(e) => set({ name: e.currentTarget.value })}
              />
              <div>
                <Textarea
                  rows={1}
                  aria-label={`Ce que demande l’étape ${i + 1}`}
                  placeholder="Ajoute une ligne à CHANGELOG.md"
                  value={one.ask}
                  limit={limited(inOne(one.ask), { characters: 300 })}
                  onChange={(e) => set({ ask: e.currentTarget.value })}
                />
              </div>
              <Button variant="ghost" className="justify-self-start" aria-label={`Retirer l’étape ${i + 1}`} onClick={() => remove(i)}>
                Retirer
              </Button>
            </div>
          );
        })}
        {steps.length < 5 && (
          <Button variant="outline" className="justify-self-start" onClick={() => change({ steps: [...steps, { name: '', ask: '' }] })}>
            Ajouter une étape
          </Button>
        )}
        <p className="fact">L’agent dit ce qu’il en a fait à chaque version qu’il remet. Fleet ne le vérifie pas.</p>
      </div>
    </fieldset>
  );
}

function Reserved({ kept, current, change, read }: Editor & { read: ProjectLine }) {
  const hint = useId();
  const keep = kept.useOf(() => current().keep);
  const open = opens({ ...read, workflow: written(current(), []) });
  return (
    <label className="grid gap-1">
      Fichiers et dossiers réservés
      <Textarea {...verbatim} aria-describedby={hint} rows={2} value={keep} onChange={(e) => change({ keep: e.currentTarget.value })} />
      <span id={hint} className="fact">
        Un nom par ligne. Un travail qui y touche s’arrête. Etabli réserve déjà {read.recipe.keep.join(', ')}.
        {!!open.length &&
          ` Il ouvre ${new Intl.ListFormat('fr').format(open)}, avec une relecture de sécurité à chaque version : écris ce nom ici pour le fermer.`}
      </span>
    </label>
  );
}

function Row({ title, was, now = was, act, children }: { title?: string; was: string[]; now?: string[]; act?: ReactNode; children?: ReactNode }) {
  return (
    <div>
      <div className="flex items-center justify-between gap-3">
        <div>
          {title && <div className="font-medium">{title}</div>}
          {!children &&
            compared(was, now).map(({ text, is }, i) =>
              is === 'gone' ? (
                <del key={i} className="block text-muted-foreground">
                  {text}
                </del>
              ) : (
                <span key={i} className={!title ? 'block font-medium' : is === 'new' ? 'block' : 'block text-muted-foreground'}>
                  {text}
                </span>
              ),
            )}
        </div>
        {act}
      </div>
      {children}
    </div>
  );
}

/** What is said over the page comes in sight when it is new: its act can be far under it. */
const reveal = (said: HTMLElement | null) => said?.scrollIntoView({ block: 'center' });

interface Props {
  project: string;
  scope: Scope;
  offline: boolean;
  children: ReactNode;
}

export function ProjectSteps({ project, scope, offline, children }: Props) {
  const kept = draftAt<Typed>(`${cachePrefix(scope)}line:${project}:draft`);
  const daemon = JSON.stringify(scope.board.daemon ?? null);
  const lineKey = `${cachePrefix(scope)}${daemon}:line:${project}`;
  const [read, setRead] = useState<ProjectLine | undefined>(() => cachedLines.get(lineKey));
  const remember = (line: ProjectLine) => {
    cachedLines.set(lineKey, line);
    setRead(line);
  };
  const [error, fail] = useState<string>();
  /** What was saved, and the line that it gave: another one is not what its owner wrote. */
  const [sent, tell] = useState<{ text: string; revision: ProjectLine['revision'] }>();
  const [pending, wait] = useState<{ id?: string; wait: Wait }>();
  /** Why the steps, or what puts this proposal aside, were not saved. */
  const [missed, miss] = useState<{ id?: string; text: string }>();
  const [review, compare] = useState(false);
  const [opened, open] = useState<Part[]>([]);
  const [undo, offer] = useState<Removal>();
  const saving = useRef(false);
  /** Counts the lines that a save gave: a reading asked before one of them is older than it. */
  const given = useRef(0);
  useEffect(
    () => () => {
      open([]);
      if (!saving.current) compare(false);
    },
    [],
  );
  const form = useRef<HTMLFormElement>(null);
  const saved = read && drafted(read.workflow);
  const current = () => kept.get()?.draft ?? saved!;
  const workflow = () => written(current(), read!.workflow.dismissed);
  const settle = (line: ProjectLine) => {
    const left = kept.get();
    if (!left || !sameLine(line.workflow, written(left.draft, line.workflow.dismissed), line.recipe.wakes)) return false;
    kept.set(null);
    return true;
  };
  const unread = useEffectEvent(() => !read);
  useEffect(() => {
    if (offline) return;
    let live = true;
    const before = given.current;
    exchange(scope, 'line', { project }).then(
      (line) => {
        if (!live || before !== given.current) return;
        if (settle(line)) miss(undefined);
        fail(undefined);
        remember(line);
      },
      (error) => live && unread() && fail(whyNot(error)),
    );
    return () => {
      live = false;
    };
  }, [offline, scope.target, daemon, project]);
  const count = kept.useOf(() => (read ? changes(read.workflow, workflow(), read.recipe.wakes).length : 0));
  kept.useOf(() => {
    if (!read) return '';
    const { reviewers, wakes, threatAlways } = current();
    return JSON.stringify([reviewers, wakes, threatAlways]);
  });
  const invalid = kept.useOf(() => !!read && !!mistakes(workflow()).length);
  const moved = kept.useOf((typed) => !!typed && typed.revision !== read?.revision);
  const refused = kept.useOf(() => kept.refused());
  const enough = kept.useOf(() => !!read && current().steps.length >= 5);
  kept.useOf(() =>
    read?.lessons
      .map((one) => {
        const now = workflow();
        return changes(now, taught(now, one), read.recipe.wakes).length;
      })
      .join(),
  );
  const reviewing = review && !!(count || read?.problem);
  if (review && !reviewing) compare(false);
  useLayoutEffect(() => {
    if (reviewing) form.current!.focus();
  }, [reviewing]);
  const change = (part: Partial<Draft>) => {
    /** Another window can have written in the other fields since. */
    kept.change((left) => {
      const draft = { ...(left?.draft ?? saved!), ...part };
      return JSON.stringify(draft) === JSON.stringify(saved) ? null : { revision: left ? left.revision : read!.revision, draft };
    });
    compare(false);
    tell(undefined);
    fail(undefined);
    miss(undefined);
  };
  const restore = () => {
    if (!undo) return;
    const steps = [...current().steps];
    steps.splice(undo.at, 0, undo.step);
    flushSync(() => {
      change({ steps });
      offer(undefined);
    });
    const field = form.current?.querySelectorAll<HTMLInputElement>('[data-step] input')[undo.at];
    form.current?.focus({ preventScroll: true });
    onToField(field ?? null);
  };
  const editor = { kept, current, change };
  const add = ({ add }: Lesson) => {
    const draft = current();
    if (add.guidance) change({ guidance: [draft.guidance, add.guidance].filter(Boolean).join('\n') });
    else if (add.step) change({ steps: [...draft.steps, add.step] });
    else if (add.wakes) change({ wakes: add.wakes });
    else change({ threatAlways: true });
  };

  async function save(line: ProjectLine, lesson?: Pick<Lesson, 'id'>) {
    if (pending) return;
    fail(undefined);
    tell(undefined);
    miss(undefined);
    saving.current = true;
    const before = kept.get();
    const whole = lesson ? { ...line.workflow, dismissed: [...line.workflow.dismissed, lesson.id] } : workflow();
    try {
      const reply = await until(exchange(scope, 'line', { project, revision: line.revision ?? undefined, workflow: whole }), {
        says: lesson ? 'Fleet écarte cette proposition.' : 'Fleet écrit ces étapes.',
        certain: refusedBeforeSending,
        told: (value) => value && wait({ id: lesson?.id, wait: value }),
        async receipt() {
          const found = await exchange(scope, 'line', { project });
          /** What left can only take the place of the line that it was written over: over another one, Fleet refuses it. */
          if (found.revision === line.revision) return undefined;
          /** One that cannot be read is told as the line without any step. */
          return !found.problem && sameLine(found.workflow, whole, found.recipe.wakes) ? found : { ...found, refused: `order workflow refused: the line of ${project} changed since it was read` };
        },
      });
      given.current++;
      remember(reply);
      compare(false);
      if (reply.refused) {
        settle(reply);
        const text = refusal(reply.refused) + '.';
        /** With a draft of the steps as they were, that is said over the page, with what to do. */
        if (kept.get() && reply.revision !== line.revision) fail(text);
        else miss({ id: lesson?.id, text });
      } else {
        const later = kept.get();
        if (!lesson && before === later) kept.set(null);
        else if (later && (!lesson || later.revision === line.revision)) kept.set({ ...later, revision: reply.revision });
        fail(undefined);
        tell({ revision: reply.revision, text: lesson ? 'Proposition écartée. Elle ne reviendra pas.' : 'Enregistré. Les prochains travaux suivront ces étapes.' });
      }
    } catch (error) {
      miss({ id: lesson?.id, text: unsent(error) ?? `Pas enregistré : ${inSentence(whyNot(error))}. ${lesson ? 'Rien n’a changé.' : 'Tes changements restent ici.'}` });
    } finally {
      saving.current = false;
      wait(undefined);
    }
  }

  if (!read)
    return (
      <>
        <p role={error ? 'alert' : 'status'}>{error ?? (offline ? 'Hors connexion' : 'Lecture des étapes…')}</p>
        {error || offline ? children : null}
      </>
    );
  const { recipe, workflow: was } = read;
  const now = workflow();
  const draft = current();
  const openNames = opens({ ...read, workflow: now });
  const toggle = (part: Part) => open(opened.includes(part) ? opened.filter((p) => p !== part) : [...opened, part]);
  const button = (part: Part, name: string) => {
    const verb = opened.includes(part) ? 'Fermer' : 'Changer';
    return (
      <Button
        variant="ghost"
        className="shrink-0 px-0 text-foreground"
        aria-label={verb + ' · ' + name}
        aria-expanded={opened.includes(part)}
        onClick={() => toggle(part)}
      >
        {verb}
      </Button>
    );
  };
  const families = [...new Set([...read.families, draft.reviewers.join(',')].filter(Boolean))];
  const menu = (name: string, choices: ReactNode) => (
    <ToolMenu
      side="bottom"
      align="end"
      trigger={
        <Button variant="ghost" className="shrink-0 px-0 text-foreground" aria-label={'Changer · ' + name}>
          Changer
        </Button>
      }
    >
      {choices}
    </ToolMenu>
  );
  const only = (step: Part) => ({ was: rows[step](was, recipe), now: rows[step](now, recipe) });
  const stale = moved && count && !reviewing;
  const lessons = read.lessons.filter((one) => changes(was, taught(was, one), recipe.wakes).length);
  const sends = !!(count || read.problem);
  const dismissal = pending?.id ? { id: pending.id, wait: pending.wait }
    : missed?.id ? { id: missed.id, problem: missed.text } : undefined;
  /** What it was about can have left the page since. */
  const shown = !reviewing && (lessons.some(({ id }) => id === missed?.id) || read.health?.blocked.some(({ id }) => id === missed?.id));
  const astray = missed && !(missed.id ? shown : sends) ? missed.text : undefined;
  const warning = stale
    ? [
        error === lineChanged + '.' ? 'Rien n’est enregistré.' : (error ?? astray),
        'Ces étapes ont changé depuis ton brouillon. Relis la comparaison avec la version actuelle.',
      ]
        .filter(Boolean)
        .join(' ')
    : (error ?? astray);
  const evidence = recipe.evidence.some(({ name }) => name === 'base.current') ? recipe.evidence : [...recipe.evidence, { name: 'base.current', when: null }];
  const n = Math.max(1, count);
  const drop = () => {
    kept.set(null);
    compare(false);
    offer(undefined);
    fail(undefined);
    tell(undefined);
    miss(undefined);
  };
  const added = (lesson: Lesson) => !changes(now, taught(now, lesson), recipe.wakes).length;
  return (
    <>
      <form
        ref={form}
        tabIndex={-1}
        aria-label={reviewing ? 'Changements' : 'Étapes du projet'}
        className="outline-none"
        onSubmit={(e) => e.preventDefault()}
        onKeyDown={(e) => {
          if (e.defaultPrevented || composing(e.nativeEvent)) return;
          if (e.key === 'Escape' && (opened.length || reviewing)) {
            e.preventDefault();
            if (reviewing && pending) return;
            compare(false);
            open([]);
            form.current?.focus({ preventScroll: true });
          } else if (launches(e.nativeEvent)) {
            e.preventDefault();
            if (!e.repeat) form.current?.querySelector<HTMLButtonElement>('[data-variant=default]')?.click();
          }
        }}
      >
        <section className="project-section">
          <h2>Étapes</h2>
          <div>
            {warning && (
              <p key={error ?? astray} ref={error || astray ? reveal : undefined} role="alert" className="my-2 text-destructive">
                {warning}
              </p>
            )}
            {read.problem && (
              <p role="alert">
                Aucun travail ne part. {read.file} est illisible. Enregistre ces étapes pour le remplacer. {read.problem}
              </p>
            )}
            <ol aria-label="Étapes" className="m-0 list-none p-0">
              <li>
                <Row title="Plan" was={['Écrit par l’agent']} />
              </li>
              <li>
                <Row title="Code" {...only('code')} act={!reviewing && button('code', 'Code')}>
                  {opened.includes('code') && (
                    <div className="@container grid gap-4 pt-2">
                      <Instructions {...editor} />
                      <Extra {...editor} removed={offer} />
                    </div>
                  )}
                </Row>
              </li>
              <li>
                <Row title="Contrôles" was={['Demandés par GitHub, selon la règle de la branche']} />
              </li>
              <li>
                <Row
                  title="Relecture"
                  {...only('review')}
                  act={
                    !reviewing &&
                    menu(
                      'Relecture',
                      <>
                        <MenuChoice
                          name="Relecteur"
                          value={draft.reviewers.join(',')}
                          all={[['', 'L’ordre d’Etabli'], ...families.map((one) => [one, one.replaceAll(',', ', puis ') + ' d’abord'] as const)]}
                          choose={(value) => change({ reviewers: value.split(',').filter(Boolean) })}
                        />
                        <MenuChoice
                          name="Relecture de sécurité"
                          value={String(draft.threatAlways)}
                          all={[
                            ['false', 'Selon le changement'],
                            ['true', 'À chaque changement'],
                          ]}
                          choose={(value) => change({ threatAlways: value === 'true' })}
                        />
                      </>,
                    )
                  }
                />
              </li>
              <li>
                <Row title="Fusion" was={['Toujours toi, sur GitHub.']} />
              </li>
              <li>
                <Row
                  title="Arrêt"
                  {...only('stop')}
                  act={
                    !reviewing &&
                    menu(
                      'Arrêt',
                      <MenuChoice
                        name="T’appeler"
                        value={String(draft.wakes ?? recipe.wakes)}
                        all={Array.from({ length: recipe.wakes }, (_, i) => [String(i + 1), calls(i + 1)])}
                        choose={(value) => change({ wakes: +value === recipe.wakes ? null : +value })}
                      />,
                    )
                  }
                />
              </li>
            </ol>
            <Disclosure className="border-0 [&>summary]:text-muted-foreground" summary="Un projet peut en demander plus que Fleet, jamais moins.">
              <p>Les travaux en cours gardent leurs étapes. La relecture revient toujours à une autre famille de modèles.</p>
              <ul>
                {evidence.map(({ name, when }) => (
                  <li key={name}>
                    {pieceName(name)}
                    {when &&
                      !(name === 'review.threat' && draft.threatAlways) &&
                      (name === 'review.attack_tests' ? ' · quand la relecture en demande' : ' · selon le changement')}
                  </li>
                ))}
              </ul>
            </Disclosure>
          </div>
        </section>
        <section className="project-section">
          <h2>Réservé</h2>
          <div>
            <Row {...only('keep')} act={!reviewing && button('keep', 'Réservé')}>
              {opened.includes('keep') && <Reserved {...editor} read={read} />}
            </Row>
            {!opened.includes('keep') && (
              <p className="m-0 text-muted-foreground">
                Aucun travail n’y touche, même si la demande l’autorise.
                {!!openNames.length &&
                  ` Exception pour ${new Intl.ListFormat('fr').format(openNames)}, avec une relecture de sécurité à chaque version. Ajoute ce nom pour le réserver.`}
              </p>
            )}
          </div>
        </section>
        <Problems {...editor} shown={opened.includes('code')} read={read} />
        {sent && sent.revision === read.revision && <p role="status">{sent.text}</p>}
        <div data-part="sends" className="sticky bottom-0 z-10 flex flex-wrap items-center gap-2 bg-background empty:hidden">
          {undo && !enough && (
            <UndoLine key={keyOf(undo.step)} undo={restore} forget={() => offer(undefined)}>
              Étape retirée
            </UndoLine>
          )}
          {sends && (
            <>
              <Button
                variant="default"
                disabled={invalid || !!pending || (reviewing && offline)}
                wait={!pending?.id ? pending?.wait : undefined}
                during="Enregistrement…"
                onClick={firstClick(() => {
                  if (reviewing) return save(read);
                  open([]);
                  offer(undefined);
                  compare(true);
                })}
              >
                {reviewing ? `Enregistrer ${n} changement${n > 1 ? 's' : ''}` : n > 1 ? `Revoir les ${n} changements` : 'Revoir le changement'}
              </Button>
              {reviewing && (
                <Button variant="outline" disabled={!!pending} onClick={() => compare(false)}>
                  Continuer à modifier
                </Button>
              )}
              <Button variant="ghost" className="phone:px-1" disabled={!!pending} onClick={drop}>
                {moved ? 'Repartir de la version actuelle' : 'Annuler tout'}
              </Button>

              {refused && <Unkept className="half:sr-only" />}
              {!pending?.id && !missed?.id && (
                <WaitingLine
                  wait={pending?.wait}
                  problem={missed?.text}
                  className={reviewing ? 'upright:min-h-10 upright:empty:flex upright:empty:invisible' : undefined}
                />
              )}
            </>
          )}
        </div>
      </form>
      <section className="project-section">
        <h2>Appris</h2>
        <div className="grid gap-5">
          {!reviewing && read.health && (
            <RuleHistory
              health={read.health}
              now={scope.board.at}
              guidance={now.guidance}
              refuse={(lesson) => save(read, lesson)}
              disabled={offline || !!pending || moved}
              dismissal={dismissal}
              remove={(label) => change({ guidance: draft.guidance.split('\n').filter((s) => s.trim() !== label).join('\n') })}
            />
          )}
          {!reviewing && !!lessons.length && (
            <section aria-label="Propositions du projet">
              <ul className="m-0 grid list-none gap-4 p-0">
                {lessons.map((one) => (
                  <li key={one.id} className="flex flex-wrap items-start gap-2">
                    <div className="min-w-[min(100%,16rem)] flex-1">
                      <div className="font-medium">{adds(one)}</div>
                      <div className="text-muted-foreground">{troubleOf(one)}</div>
                      <div className="fact">{seenIn(one)}</div>
                    </div>
                    <div className="flex flex-wrap gap-2">
                      {added(one) && pending?.id !== one.id ? (
                        <Button variant="outline" onClick={() => form.current?.focus()}>
                          Revoir
                        </Button>
                      ) : (
                        <>
                          <Button variant="outline" onClick={() => add(one)}>
                            Ajouter
                          </Button>
                          <Button
                            variant="ghost"
                            disabled={offline || !!pending}
                            wait={pending?.id === one.id ? pending.wait : undefined}
                            onClick={() => save(read, one)}
                          >
                            Écarter
                          </Button>
                        </>
                      )}
                    </div>
                    {dismissal?.id === one.id && <WaitingLine wait={dismissal.wait} problem={dismissal.problem} />}
                  </li>
                ))}
              </ul>
            </section>
          )}
          {!!read.effects.length && (
            <Disclosure summary="Ce que tes ajouts ont changé">
              {read.effects.map((one) => (
                <p key={one.id}>
                  {troubleOf(one)} · {cameOf(one)}
                </p>
              ))}
            </Disclosure>
          )}
          {children}
        </div>
      </section>
    </>
  );
}

function Problems({ kept, current, shown, read }: Editor & { shown: boolean; read: ProjectLine }) {
  const wrong = kept.useOf(() => mistakes(written(current(), read.workflow.dismissed), shown).join('. '));
  return (
    wrong && (
      <p role="alert" className="my-2 text-destructive">
        {wrong}.
      </p>
    )
  );
}
