import { expectationNames, sameAs, type OrderAPI } from './factory.ts';
import type { LearningChange } from './learning.ts';
import { inOne } from './writing.ts';

/**
 * The line of a project, as `desktop-line` of `docs/protocol.md` gives it: Etabli's recipe, which
 * stays, and what its owner asks on top. A window changes a draft, then sends the whole line back.
 */
export interface Workflow {
  threatAlways: boolean;
  /** Names of files and folders that no order may change. */
  keep: string[];
  /** The families to ask first. */
  reviewers: string[];
  /** Wakes that bring nothing before the owner is told, when fewer than the daemon's. */
  wakes: number | null;
  steps: { name: string; ask: string }[];
  guidance: string[];
  /** The proposals that the owner does not want. */
  dismissed: string[];
}

/** Something that came back in orders of the project. */
interface Trouble {
  id: string;
  kind: string;
  value: string | null;
}

export interface Lesson extends Trouble {
  /** The names of the orders it came in, among the last `of` ones. */
  orders: string[];
  of: number;
  add: { threatAlways: boolean; wakes: number | null; step: { name: string; ask: string } | null; guidance: string | null };
}

export interface Effect extends Trouble {
  before: { seen: number; of: number };
  after: { seen: number; of: number };
}

export interface RuleHealth {
  sample: number;
  limit: number;
  capacity: Record<string, { used: number; max: number }>;
  blocked: (Omit<Lesson, 'add'> & { add?: Lesson['add'] | null })[];
  rules: {
    field: string;
    label: string;
    exposures: number;
    since: number | null;
    lastUsed: number | null;
    lastHit: number | null;
    eligible: number;
    recurrences: number;
    suggestion: 'retire' | 'consolidate' | 'promote' | null;
  }[];
}

export interface ProjectLine {
  version: 1;
  project: string;
  file: string;
  /** Of the file as it was read. A project that asks nothing more has none. */
  revision: string | null;
  /** Why the file cannot be used: no order starts until it is mended. */
  problem: string | null;
  refused: string | null;
  workflow: Workflow;
  /** `open` has the names that an order may change, for a Threat review of each version. An older daemon leaves it out. */
  recipe: { evidence: { name: string; when: string | null }[]; keep: string[]; open?: string[]; wakes: number };
  families: string[];
  lessons: Lesson[];
  effects: Effect[];
  health?: RuleHealth;
  /** The reserved names that the `task` asked about writes as a path. */
  named: string[];
}

/** What an order of the project may change although a name of the recipe reserves it. */
export const opens = ({ recipe, workflow }: ProjectLine) => {
  const kept = workflow.keep.map((name) => name.toLowerCase());
  return (recipe.open ?? []).filter((name) => !kept.includes(name.toLowerCase()));
};

export type Act =
  | { act: 'learn'; id: string; revision: number; change: LearningChange }
  | { act: 'start'; project: string; slug: string; task: string; repo?: string; expected?: string; mustNotChange?: string }
  | { act: 'retry'; id: string }
  | { act: 'abandon' | 'suspend'; id: string; reason: string }
  | { act: 'resume'; id: string }
  | { act: 'study' }
  | { act: 'improve' | 'dismiss'; id: string };

export type LineAPI = {
  line: [{ project: string; revision?: string; workflow?: Workflow; task?: string }, ProjectLine];
  order: [Act, { version: 1; order: string | null; refused: string | null }];
};

/** A later revision can be a different owner's decision. Check what was recorded too. */
function learningReceipt({ id, revision, change }: Extract<Act, { act: 'learn' }>, read: OrderAPI['orders'][1]) {
  if (change.kind === 'outcome') {
    if (!('order' in read) || read.order.id !== id) return;
    const seen = read.order.learning;
    if (!seen || seen.revision <= revision || seen.source !== 'owner') return;
    const outcome = read.order.phase === 'abandoned' ? 'abandoned' : change.outcome;
    const restart = seen.restartSource === 'owner' ? seen.restart : null;
    if (seen.outcome === outcome && seen.cause === change.cause && seen.pr === (change.pr ?? null) && restart === (change.restart ?? null)) return id;
    return;
  }
  if ('order' in read) return;
  const one = read.study?.improvements.find((item) => item.id === id);
  const progress = one?.learning;
  if (!one || !progress || progress.revision <= revision) return;
  switch (change.kind) {
    case 'launch':
      // The study says whether the request changed, never which edit was sent.
      if (change.request !== undefined || progress.edited !== false) return;
      if (one.state === 'started' && one.work && progress.reportIncluded === !!change.includeReport) return one.work;
      return;
    case 'dismiss':
      return one.state === 'dismissed' && progress.reason === change.reason ? id : undefined;
    case 'activate':
      return one.state === 'started' && progress.activatedAt != null ? id : undefined;
    case 'verdict': {
      const { verdict } = progress;
      if (one.state === 'started' && verdict?.value === change.verdict && verdict.finding === change.finding &&
          verdict.orders.length === change.orders.length && verdict.orders.every((order, i) => order === change.orders[i])) return id;
    }
  }
}

/**
 * What an act left behind it, as its reply would have named it: nothing when Fleet has not done it. What is older is not
 * its receipt: `from` is the last move of its order that the window had read, or the hour of the press for the daemon.
 */
export function receiptOf(act: Act, read: OrderAPI['orders'][1], from: number): string | undefined {
  if (act.act === 'learn') return learningReceipt(act, read);
  if ('order' in read) {
    const { id, phase, facts } = read.order;
    const did = act.act === 'abandon' ? phase === 'abandoned' : facts.some(({ kind, by, at }) => kind === act.act && by === 'owner' && at !== null && at > from);
    return did ? id : undefined;
  }
  const { open, closed, study } = read;
  if (act.act === 'start') return [...open, ...closed].find((row) => sameAs(row, act) && row.createdAt >= from)?.id;
  if (act.act === 'study') return study?.last && (study.last.startedAt ?? 0) >= from ? (study.last.id ?? act.act) : undefined;
  const one = study?.improvements.find(({ id }) => id === act.id);
  if (one?.state !== (act.act === 'improve' ? 'started' : 'dismissed')) return undefined;
  return one.work ?? one.id;
}

/** A line as it is typed: a list is a text, one line for each. */
export interface Draft extends Omit<Workflow, 'keep' | 'guidance' | 'dismissed'> {
  keep: string;
  guidance: string;
}

export const drafted = ({ dismissed: _, ...workflow }: Workflow): Draft => ({
  ...workflow,
  keep: workflow.keep.join('\n'),
  guidance: workflow.guidance.join('\n'),
});

const lines = (text: string) => text.split('\n').map((line) => line.trim()).filter(Boolean);

/** `dismissed` is not typed: it stays as it was last read. */
export const written = (draft: Draft, dismissed: string[]): Workflow => ({
  threatAlways: draft.threatAlways,
  keep: lines(draft.keep),
  reviewers: draft.reviewers,
  wakes: draft.wakes,
  steps: draft.steps.map(({ name, ask }) => ({ name: name.trim(), ask: inOne(ask) })).filter(({ name, ask }) => name || ask),
  guidance: lines(draft.guidance),
  dismissed,
});

const troubles: Record<string, (value: string) => string> = {
  check: (name) => `Le contrôle ${name} échoue sur une version que l’agent croyait finie`,
  file: (path) => `Les relectures reviennent sur ${path}`,
  tests: () => 'Un test est retiré, sauté ou assoupli',
  threat: () => 'La relecture de sécurité trouve un point grave',
  stall: () => 'Son agent s’arrête sans rien apporter',
};
export const troubleOf = ({ kind, value, id }: Trouble) => troubles[kind]?.(value ?? '') ?? id;

const orders = (n: number) => `${n} ${n > 1 ? 'ordres' : 'ordre'}`;
export const seenIn = ({ orders: names, of }: Pick<Lesson, 'orders' | 'of'>) => `${names.length} des ${of} derniers ordres : ${names.join(', ')}`;
/** Counts, not a rate: so few orders make none. */
export const cameOf = ({ before, after }: Effect) =>
  `avant, ${before.of ? `${before.seen} sur ${orders(before.of)}` : 'aucun ordre terminé'} ; depuis, ${after.of ? `${after.seen} sur ${orders(after.of)}` : 'aucun ordre terminé'}`;

/** What a proposal adds, in the words of the line. */
export function adds({ add }: Lesson): string {
  if (add.guidance) return `Consigne : « ${add.guidance} »`;
  if (add.step) return `Étape « ${add.step.name} » : ${add.step.ask}`;
  if (add.wakes) return `Fleet t’appelle après ${add.wakes} ${add.wakes > 1 ? 'réveils' : 'réveil'} sans résultat`;
  return 'Relecture de sécurité à chaque changement';
}

/** The line with a proposal, or without a change when it already has it. */
export function taught(line: Workflow, { add }: Lesson): Workflow {
  return {
    ...line,
    threatAlways: line.threatAlways || add.threatAlways,
    wakes: add.wakes === null ? line.wakes : Math.min(line.wakes ?? add.wakes, add.wakes),
    steps: add.step && !line.steps.some(({ name }) => name === add.step!.name) ? [...line.steps, add.step] : line.steps,
    guidance: add.guidance && !line.guidance.includes(add.guidance) ? [...line.guidance, add.guidance] : line.guidance,
  };
}

/** As the daemon counts them. */
const long = (text: string, most: number) => [...text].length > most;
const twice = (all: string[]) => {
  const seen = new Set<string>();
  return all.find((one) => seen.size === seen.add(one.toLowerCase()).size);
};

const control = /\p{Cc}/u;

/** What the daemon would refuse of a line, said before it is sent. */
export function mistakes({ keep, steps, guidance }: Workflow): string[] {
  const found: (string | false | undefined)[] = [
    keep.length > 20 && 'Vingt noms réservés au plus',
    guidance.length > 10 && 'Dix consignes au plus',
    steps.length > 5 && 'Cinq étapes au plus',
  ];
  const path = keep.find((name) => name.includes('/') || long(name, 64) || name === '.' || name === '..');
  found.push(path && `« ${path} » n’est pas le nom d’un seul fichier ou dossier`);
  const wide = guidance.find((line) => long(line, 300));
  found.push(wide && `Une consigne tient en 300 caractères : « ${wide.slice(0, 40)}… »`);
  const odd = [...keep, ...guidance, ...steps.map(({ ask }) => ask)].find((line) => control.test(line));
  found.push(odd && `« ${odd.replace(/\p{Cc}/gu, ' ').slice(0, 40)} » contient une tabulation ou un caractère invisible`);
  for (const { name, ask } of steps) {
    if (!/^[a-z0-9-]{1,32}$/.test(name)) found.push(`Le nom d’une étape s’écrit en minuscules, chiffres et tirets : « ${name || ask.slice(0, 40)} »`);
    else if (!ask) found.push(`L’étape « ${name} » ne demande rien`);
    else if (long(ask, 300)) found.push(`L’étape « ${name} » tient en 300 caractères`);
  }
  for (const all of [keep, guidance, steps.map(({ name }) => name)]) {
    const again = twice(all);
    found.push(again && `« ${again} » est écrit deux fois`);
  }
  return found.filter((one): one is string => !!one);
}

export interface Change {
  what: string;
  before: string;
  after: string;
}

const listed = (all: string[]) => (all.length ? all.join('\n') : '(rien)');

/** What a new line changes of the one that was read, part by part. */
export function changes(was: Workflow, now: Workflow, most: number): Change[] {
  const threat = (always: boolean) => (always ? 'à chaque changement' : 'quand le changement le demande');
  const reviewer = (names: string[]) => (names.length ? names.join(', puis ') : 'l’ordre d’Etabli');
  const wakes = (n: number | null) => `après ${n ?? most} ${(n ?? most) > 1 ? 'réveils' : 'réveil'} sans résultat`;
  const all: [keyof Workflow, string, (line: Workflow) => string][] = [
    ['guidance', 'Consignes', ({ guidance }) => listed(guidance)],
    ['steps', 'Étapes en plus', ({ steps }) => listed(steps.map(({ name, ask }) => `${name} : ${ask}`))],
    ['keep', 'Noms réservés', ({ keep }) => listed(keep)],
    ['wakes', 'Fleet t’appelle', (line) => wakes(line.wakes)],
    ['threatAlways', 'Relecture de sécurité', (line) => threat(line.threatAlways)],
    ['reviewers', 'Relecteur', ({ reviewers }) => reviewer(reviewers)],
  ];
  // By value: a line can hold the very word that says it holds none.
  return all
    .filter(([part]) => JSON.stringify(was[part]) !== JSON.stringify(now[part]))
    .map(([, what, words]) => ({ what, before: words(was), after: words(now) }));
}

/** The name of an order, from the first words of what it asks. */
export function slugOf(task: string): string {
  const plain = (lines(task)[0] ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  let slug = '';
  for (const word of plain.match(/[a-z0-9]+/g) ?? []) {
    const longer = slug ? `${slug}-${word}` : word;
    if (longer.length > 30) break;
    slug = longer;
  }
  return slug;
}

/** The daemon's refusals of an act or of a line, in words of the owner. */
const refusals: [RegExp, (...values: string[]) => string][] = [
  [/^thread start refused: \S+ is (?:already a live|held by resolved) thread/, () => 'Un agent porte déjà ce nom. Choisis-en un autre'],
  [/^order \S+ is recorded, but its thread did not start: (.+); see `[^`]+`$/s, (why) => `L’ordre est enregistré, mais son agent n’a pas démarré : ${why}. Tu peux l’abandonner depuis la liste`],
  [/^unknown project (.+)$/, (project) => `Fleet ne connaît plus le projet ${project}`],
  [/ takes no order; /, () => 'Ce projet ne prend pas d’ordre'],
  [/ has \d+ repos: pass --repo$/, () => 'Ce projet a plusieurs dépôts. Demande à Fleet d’écrire l’ordre avec le sien, ou lance-le avec `fleet order start` et `--repo`'],
  [/ has no repo: an order changes one$/, () => 'Ce projet n’a pas de dépôt'],
  [/^the request of an order takes at most (\d+) KiB/, (most) => `Cette demande est trop longue : ${most} Ko au plus. Mets le reste dans un fichier du dépôt`],
  [/^slug must match /, () => 'Ce nom ne convient pas : minuscules, chiffres et tirets'],
  [/^(\w+) takes one line of up to (\d+) characters$/, (name, most) => `« ${expectationNames[name] ?? name} » tient en une ligne de ${most} caractères au plus, sans tabulation`],
  [/ carries this request without these expectations$/, () => 'Un ordre porte déjà cette demande, sans ces attentes. Elles ne changent plus après le lancement'],
  [/^order suspend refused: order \S+ is already suspended$/, () => 'Cet ordre est déjà suspendu'],
  [/^order resume refused: order \S+ is not suspended$/, () => 'Cet ordre n’est plus suspendu'],
  [/^order \S+ refused: order \S+ is (?:already )?\w+$/, () => 'Cet ordre est déjà terminé'],
  [/^order start refused: (.+) cannot be used: (.+)$/s, (file, why) => `Aucun ordre ne part tant que ${file} n’est pas corrigé : ${why}`],
  [/^(?:order study|improvement) refused: Fleet is paused$/, () => 'Fleet est en pause'],
  [/^(?:the assessment changed|the improvement changed)/, () => 'Le suivi a changé. Relis les dernières observations avant de décider'],
  [/^the observations changed/, () => 'Les observations ont changé. Relance l’essai avant de le joindre'],
  [/^the target is not bound, confirm the checkout/, () => 'Vérifie le dépôt dans le terminal avec fleet order study'],
  [/^(?:the target changed|the target is not bound)/, () => 'Le dépôt a changé. Une nouvelle analyse est nécessaire'],
  [/^only a merged change/, () => 'Seule une modification fusionnée dans le dépôt initial peut être activée une fois'],
  [/^the original pull request could not be confirmed as merged/, () => 'Fusion de la PR initiale non confirmée. Vérifie son état et la connexion à GitHub'],
  [/^activate the change before/, () => 'Confirme la mise en service avant de dresser le bilan'],
  [/^evidence must be closed work/, () => 'Cite des ordres terminés sur les projets et dépôts à l’origine du constat, commencés après la mise en service'],
  [/^give a finding and cite/, () => 'Décris ton constat et cite au plus dix ordres distincts'],
  [/^give a different, positive follow-up/, () => 'Indique le numéro de la PR de suivi, distincte de la PR initiale'],
  [/^a restart must follow/, () => 'La reprise doit suivre l’abandon dans le même projet et le même dépôt'],
  [/^only a closed order/, () => 'Seul un ordre terminé peut recevoir un bilan'],
  [/^record the incident before/, () => 'Indique l’incident avant sa cause ou la PR de suivi'],
  [/^an abandoned order cannot/, () => 'Un ordre abandonné n’a pas été livré'],
  [/^import a replay first/, () => 'Importe d’abord un résultat d’essai'],
  [/^an improvement must start its own work$/, () => 'Une amélioration doit lancer son propre ordre'],
  [/^no such improvement/, () => 'Cette amélioration est introuvable'],
  [/^order study refused: one runs already$/, () => 'Une analyse est déjà en cours'],
  [/^order study refused: every closed order was read$/, () => 'Tous les ordres terminés ont été lus'],
  [/^order study refused: Etabli has no /, () => 'La version d’Etabli installée ne sait pas analyser. Mets-la à jour'],
  [/^order study refused: no improvement \S+ waits for you$/, () => 'Cette proposition est déjà décidée'],
  [/^order study refused: no project holds (.+) any more$/, (project) => `Fleet n’a plus de projet pour ${project}`],
  [/^order study refused: \S+ is starting$/, () => 'Cette proposition démarre déjà'],
  [/^order workflow refused: (?:the line of .+ changed since .+)$/, () => 'Cette ligne a changé entre-temps'],
];

export function refusal(text: string): string {
  for (const [pattern, words] of refusals) {
    const found = pattern.exec(text);
    if (found) return words(...found.slice(1));
  }
  return text;
}
