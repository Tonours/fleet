import { expectationNames, sameAs, type OrderAPI } from './factory.ts';
import type { LearningChange } from './learning.ts';
import { inWords } from './waiting.ts';
import { inOne, limited, type Limit } from './writing.ts';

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

export const seenIn = ({ orders: names, of }: Pick<Lesson, 'orders' | 'of'>) => `Vu dans ${names.length} des ${of} derniers travaux : ${names.join(', ')}`;
/** Counts, not a rate: so few works make none. */
export function cameOf({ before, after }: Effect): string {
  const seen = (n: number, of: number) => (of ? `${n || 'aucun'} ${n > 1 ? 'travaux' : 'travail'} sur ${of}` : 'aucun travail fini');
  return `Avant, ${seen(before.seen, before.of)}. Depuis, ${seen(after.seen, after.of)}.`;
}

/** When its agent has brought nothing for so many times, its owner is told. */
export const calls = (n: number) => `après ${inWords(n)} ${n > 1 ? 'essais qui n’apportent' : 'essai qui n’apporte'} rien`;

/** What a proposal adds, in the words of the line. */
export function adds({ add }: Lesson): string {
  if (add.guidance) return add.guidance;
  if (add.step) return `Étape ${add.step.name} : ${add.step.ask}`;
  if (add.wakes) return `T’appeler ${calls(add.wakes)}`;
  return 'Une relecture de sécurité à chaque changement';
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

/** What the daemon takes of the rules: how many, and how long each one. */
const rules = { lines: 10, characters: 300 };

/**
 * Where some rules stand to these limits, one on each line. The first one that does not fit is marked where it is, in the
 * middle of the others.
 */
export function ruled(text: string): Limit {
  const all: { at: number; rule: string }[] = [];
  let at = 0;
  for (const line of text.split('\n')) {
    const rule = line.trim();
    if (rule) all.push({ at: at + line.indexOf(rule), rule });
    at += line.length + 1;
  }
  let near: { says: string; left: number } | undefined;
  for (const [i, { at, rule }] of all.slice(0, rules.lines).entries()) {
    const { past, says } = limited(rule, rules);
    if (!says) continue;
    const which = all.length > 1 ? `Consigne ${i + 1} : ${says[0].toLowerCase()}${says.slice(1)}` : says;
    if (past) return { past, says: which, from: at + rule.length - past.length };
    const left = rules.characters - [...rule].length;
    if (!near || left < near.left) near = { says: which, left };
  }
  const extra = all[rules.lines];
  if (!extra) return { past: '', says: near?.says };
  const n = all.length - rules.lines;
  return { past: text.slice(extra.at).trimEnd(), says: `${n} ${n > 1 ? 'consignes' : 'consigne'} de trop, ${rules.lines} au plus`, from: extra.at };
}

/** What the daemon would refuse of a line, said before it is sent. Its fields tell by themselves what is too long in them, while they are `shown`. */
export function mistakes({ keep, steps, guidance }: Workflow, shown = false): string[] {
  const found: (string | false | undefined)[] = [
    keep.length > 20 && 'Vingt noms réservés au plus',
    !shown && guidance.length > rules.lines && 'Dix consignes au plus',
    steps.length > 5 && 'Cinq étapes au plus',
  ];
  const path = keep.find((name) => name.includes('/') || long(name, 64) || name === '.' || name === '..');
  found.push(path && `« ${path} » n’est pas le nom d’un seul fichier ou dossier`);
  const wide = !shown && guidance.find((line) => long(line, rules.characters));
  found.push(wide && `Une consigne tient en 300 caractères : « ${wide.slice(0, 40)}… »`);
  const odd = [...keep, ...guidance, ...steps.map(({ ask }) => ask)].find((line) => control.test(line));
  found.push(odd && `« ${odd.replace(/\p{Cc}/gu, ' ').slice(0, 40)} » contient une tabulation ou un caractère invisible`);
  for (const { name, ask } of steps) {
    if (!/^[a-z0-9-]{1,32}$/.test(name)) found.push(`Le nom d’une étape s’écrit en minuscules, chiffres et tirets : « ${name || ask.slice(0, 40)} »`);
    else if (!ask) found.push(`L’étape « ${name} » ne demande rien`);
    else if (!shown && long(ask, 300)) found.push(`L’étape « ${name} » tient en 300 caractères`);
  }
  for (const all of [keep, guidance, steps.map(({ name }) => name)]) {
    const again = twice(all);
    found.push(again && `« ${again} » est écrit deux fois`);
  }
  return found.filter((one): one is string => !!one);
}

const parts = ['guidance', 'steps', 'keep', 'wakes', 'threatAlways', 'reviewers'] as const;

/** The parts that a new line changes of the one that was read. A line without a number of wakes has the daemon's one. */
export const changes = (was: Workflow, now: Workflow, most: number) =>
  parts.filter((part) => {
    if (part === 'steps') return was.steps.length !== now.steps.length ||
      was.steps.some(({ name, ask }, i) => name !== now.steps[i].name || ask !== now.steps[i].ask);
    return JSON.stringify(was[part] ?? most) !== JSON.stringify(now[part] ?? most);
  });

/** Whether the daemon has this very line, with what was put aside. */
export const sameLine = (one: Workflow, other: Workflow, most: number) =>
  !changes(one, other, most).length && JSON.stringify(one.dismissed) === JSON.stringify(other.dismissed);

/** What the page of a project says of a line at each of its rows: a sentence, or one for each thing that is asked. */
export const rows = {
  code({ guidance, steps }: Workflow) {
    const asked = [...guidance.map((rule) => `Consigne : ${rule}`), ...steps.map(({ name, ask }) => `Étape ${name} : ${ask}`)];
    return asked.length ? asked : ['Par l’agent, sans consigne de ta part'];
  },
  review({ threatAlways, reviewers }: Workflow, { evidence }: ProjectLine['recipe']) {
    const required = evidence.some(({ name, when }) => name === 'review.threat' && !when);
    const first = reviewers.length ? `, ${reviewers.join(', puis ')} d’abord` : '';
    return [`Par un autre modèle${first}, deux tours au plus. Avec une relecture de sécurité ${threatAlways ? 'à chaque changement' : required ? 'à chaque changement, imposée par Etabli' : 'quand le changement le demande'}`];
  },
  stop: ({ wakes }: Workflow, recipe: ProjectLine['recipe']) => [`T’appelle ${calls(wakes ?? recipe.wakes)}`],
  keep({ keep }: Workflow, recipe: ProjectLine['recipe']) {
    const names = [...new Set([...recipe.keep, ...keep])];
    const repeated = keep.filter((name) => recipe.keep.includes(name));
    return [names.join(', ') || 'Aucun nom', ...(repeated.length ? ['Par le projet : ' + repeated.join(', ')] : [])];
  },
} satisfies Record<string, (line: Workflow, recipe: ProjectLine['recipe']) => string[]>;

/** A sentence that stays, one that a change takes away, or one that it brings. */
export interface Said {
  text: string;
  is: 'kept' | 'gone' | 'new';
}

/** What a row said and what it says now, in one list: what goes stands over what comes in its place. */
export function compared(was: readonly string[], now: readonly string[]): Said[] {
  const all: Said[] = [];
  let at = 0;
  let fresh: Said[] = [];
  const upTo = (end: number) => {
    all.push(...was.slice(at, end).map((text) => ({ text, is: 'gone' as const })), ...fresh);
    fresh = [];
    at = end;
  };
  for (const text of now) {
    const found = was.indexOf(text, at);
    if (found < 0) fresh.push({ text, is: 'new' });
    else {
      upTo(found);
      all.push({ text, is: 'kept' });
      at = found + 1;
    }
  }
  upTo(was.length);
  return all;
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
export const lineChanged = 'Ces étapes ont changé entre-temps';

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
  [/^order workflow refused: (?:the line of .+ changed since .+)$/, () => lineChanged],
];

export function refusal(text: string): string {
  for (const [pattern, words] of refusals) {
    const found = pattern.exec(text);
    if (found) return words(...found.slice(1));
  }
  return text;
}
