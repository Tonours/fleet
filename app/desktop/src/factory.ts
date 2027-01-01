import { isFinished, listedPull, memberPull, type Member, type Reading } from './desktop.ts';
import { memberState } from './facts.ts';
import { awaitsReview, mayLinkWork, type Diagnostics, type Metric, type OutcomeRecord, type Progress, type remedies } from './learning.ts';

/**
 * The orders of the host, as `desktop-orders` of `docs/protocol.md` gives them, already checked by
 * the bridge. The daemon writes for a terminal: the words of this window are here.
 */
export type OrderPhase =
  | 'admitted' | 'planning' | 'building' | 'checking' | 'reviewing' | 'ready' | 'delivered' | 'abandoned';
export type Standing = 'given' | 'declared' | 'waiting' | 'unread' | 'missing';

export interface Piece {
  name: string;
  state: Standing;
  why?: string;
}

export interface Tally {
  ms: Partial<Record<OrderPhase, number>>;
  plans: number;
  versions: number;
  logic: number;
  threat: number;
  failed: number;
  high: number;
  wakes: number;
  stalls: number;
  retries: number;
}

/** A check on the last commit of a PR: a required one, or any that reported when none is required. */
export interface Check {
  name: string;
  state: 'passed' | 'running' | 'failed' | 'skipped' | 'missing' | 'unread';
}

/** The checks on that commit that nothing requires: five names at most, and how many more failed. */
export interface Optional {
  failed: string[];
  more: number;
  running: boolean;
  /** Whether Fleet read all of them, and which ones are required. */
  whole: boolean;
}

/** A sentence of the owner on the change, and what its last review says of it. */
export interface Expectation {
  name: string;
  text: string;
  state: 'shown' | 'contradicted' | 'unchecked';
  /** Where it is seen, or what was missing to tell. */
  place: string | null;
}

/** Closed set of structured hold kinds that the daemon sends on `desktop-orders`. */
export const HOLD_KINDS = [
  'closed', 'several', 'unchecked', 'moving', 'unread', 'contested',
  'command', 'reserved', 'stalled', 'threadGone', 'threadResolved',
  'threadFailed', 'terminal', 'paused',
] as const;
export type HoldKind = (typeof HOLD_KINDS)[number];
export const knownHoldKind = (kind?: string): kind is HoldKind =>
  !!kind && (HOLD_KINDS as readonly string[]).includes(kind);

/** How Fleet was installed on the machine that holds the order. */
export const INSTALL_KINDS = ['clone', 'plugin', 'linked'] as const;
export type InstallKind = (typeof INSTALL_KINDS)[number];
export const knownInstall = (install?: string): install is InstallKind =>
  !!install && (INSTALL_KINDS as readonly string[]).includes(install);

export interface OpenPull {
  number: number;
  branch?: string;
}

/** Structured cause of a hold, sent only to the owner's window. An older daemon leaves it out. */
export interface Held {
  kind: string;
  machine?: string;
  file?: string;
  command?: string;
  install?: string;
  count?: number;
  axis?: string;
  base?: string;
  reason?: string;
  pulls?: OpenPull[];
}

export interface OrderRow {
  id: string;
  project: string;
  /** An older daemon does not say it. */
  repo?: string;
  slug: string;
  /** The name its request asked for, when it was started again under the next one: `menu` for `menu-r2`. */
  asked?: string;
  title: string | null;
  phase: OrderPhase;
  who: 'agent' | 'owner' | 'fleet' | 'github' | 'nobody';
  action: string;
  /** Since when it waits for its owner, when something dates it. Older daemons leave it out. */
  waitsSince?: number;
  hold: string | null;
  /** Structured hold data. Older daemons leave it out; an unknown kind falls back on the sentence. */
  held?: Held;
  /** Why its owner put it aside. */
  suspended?: string | null;
  /** What makes its proof weaker than a rule on GitHub would. Older daemons leave it out. */
  caution?: string | null;
  /** What the daemon can do of it now. Older ones leave it out. */
  acts?: string[];
  /** The PR was not read again since the daemon started, or could not be. */
  stale: boolean;
  thread: string | null;
  /** Its agent, for what it does now. Older daemons leave it out, as they do the checks. */
  threadId?: string;
  /**
   * Its `head` is the commit now proposed. The checks that the base does not ask for come once the owner can merge or
   * merged, when it asks for others. Older daemons leave both out.
   */
  pr: { number: number; url: string; weakened: string[]; checks?: Check[]; optional?: Optional; head?: string } | null;
  evidence: Piece[];
  /** How much its last reviews found that holds nothing back. Older daemons leave it out. */
  remarks?: number;
  /** Left out when its owner said nothing at the start. */
  expectations?: Expectation[];
  /** Set aside on this device for this exact version and review round. Never sent to the daemon. */
  setAside?: boolean;
  createdAt: number;
  closedAt: number | null;
  movedAt: number | null;
  tally: Tally;
  /** The tokens that no cache gave, once they are counted. When not `whole`, there were more. */
  cost?: { total: number; steps: Partial<Record<OrderPhase, number>>; whole: boolean };
}

export interface Finding {
  severity: string;
  text: string;
}

export interface OrderFact {
  kind: string;
  by: string;
  at: number | null;
  phase?: OrderPhase;
  axis?: string;
  round?: number;
  status?: string;
  /** How much of what a review found stands in the way, and how much does not. An older daemon does not say it. */
  blocking?: number;
  remarks?: number;
}

export interface FullOrder extends OrderRow {
  learning?: OutcomeRecord;
  steps: { phase: OrderPhase; at: number }[];
  reviews: {
    axis: string;
    round: number | null;
    /** The commit it read. */
    head?: string;
    findings: Finding[] | null;
    questions: Finding[] | null;
    notReviewed: string[] | null;
    /** Findings and questions that the daemon left out. */
    omitted: number;
  }[];
  /** What its agent wrote of the objections that only it answered. Nobody checked it. */
  answer?: string;
  missingAtMerge: string[] | null;
  facts: OrderFact[];
  earlier: number;
}

/** Something that a model would change, after the traces of the last orders. */
export interface Improvement {
  metric?: Metric;
  remedy?: keyof typeof remedies;
  learning?: Progress;
  id: string;
  /** The project that would change. */
  target: string;
  title: string;
  cause: string;
  request: string;
  proof: string;
  evidence: { id?: string; order: string; project?: string; quote: string }[];
  /** The study that named it. */
  study?: string;
  state: 'open' | 'started' | 'dismissed';
  /** The order or the thread it became. */
  work: string | null;
}

export interface StudyRun {
  requestedModel?: string;
  effectiveModel?: string;
  runner?: string;
  effort?: string;
  reader?: string;
  refused?: number;
  id?: string;
  status: 'running' | 'complete' | 'failed';
  orders: number;
  startedAt: number | null;
  endedAt: number | null;
  reason: string | null;
  model: string | null;
  /** The orders whose traces were not all there. */
  partial: number | null;
  /** How many of its orders each project, each tool and each way of reading counts. Unknown when absent. */
  projects?: Record<string, number> | null;
  tools?: Record<string, number> | null;
  traces?: Record<string, number> | null;
}

export interface Study {
  diagnostics?: Diagnostics;
  /** Closed orders that start a study by themselves, and how many no study read. */
  every: number;
  unread: number;
  last: StudyRun | null;
  /** The other studies that the improvements come from, the last one first. */
  earlier?: StudyRun[];
  improvements: Improvement[];
}

export interface OrderPage {
  /** Knows the revision-checked owner decisions. */
  learning?: boolean;
  version: 1;
  at: string;
  /** Names this page. Sent back as `after`, it makes the daemon answer once the page changes. */
  mark?: string;
  /** The projects that take orders. */
  projects: string[];
  /** A start takes what the owner expects. An older daemon refuses it. */
  expectations?: boolean;
  /** How many changes of its line are proposed for a project, when some are. */
  lessons: Record<string, number>;
  blockedLessons?: Record<string, number>;
  /** On the first page of a daemon that studies its orders. */
  study?: Study;
  open: OrderRow[];
  closed: OrderRow[];
  next: string | null;
}

export type OrderAPI = {
  orders:
    | [{ before?: string; after?: string }, OrderPage]
    | [{ order: string }, { version: 1; at: string; order: FullOrder }];
};

export const ordersOf = (n: number) => `${n} ${n > 1 ? 'ordres' : 'ordre'}`;
export const improvementsOf = (n: number) => `${n} ${n > 1 ? 'améliorations' : 'amélioration'}`;
/** Whether the daemon gave this id to an order. It writes them without i, l, o and u, so hardly a word is one. */
export const isOrder = (id: string) => /^o[0-9a-hjkmnp-tv-z]{9}$/.test(id);
export const objectionsOf = (n: number) => `${n} ${n > 1 ? 'objections graves' : 'objection grave'}`;
export const remarksOf = (n: number) => `${n} ${n > 1 ? 'remarques' : 'remarque'}`;

/** Where the study of the traces is, in one sentence. */
export function studyState({ last, improvements }: Study, at: (ms: number) => string): string {
  if (!last) return 'Aucune analyse pour l’instant.';
  const when = last.endedAt ?? last.startedAt;
  const date = when === null ? '' : ` ${at(when)}`;
  if (last.status === 'running') return `Analyse de ${ordersOf(last.orders)} en cours, commencée${date}. Elle prend quelques minutes.`;
  if (last.status === 'failed') {
    const why = last.reason === 'Fleet stopped while it ran' ? 'Fleet s’est arrêté pendant ce temps' : last.reason;
    return `L’analyse a échoué${date}${why ? ` : ${why.replace(/\.$/, '')}` : ''}.`;
  }
  const none = improvements.some(({ study }) => !study || study === last.id) ? '' : ' Rien à proposer.';
  const model = last.effectiveModel ?? (last.requestedModel ? undefined : last.model);
  return `${ordersOf(last.orders)} ${last.orders > 1 ? 'analysés' : 'analysé'}${date}${model ? `, par ${model}` : ''}.${none}`;
}

const toolNames: Record<string, string> = { claude: 'Claude Code', codex: 'Codex', pi: 'Pi', unknown: 'inconnu' };
const wayNames: Record<string, string> = { whole: 'lues', part: 'lues en partie', none: 'seulement le journal', unknown: 'lecture inconnue' };
const shares = (counts: Record<string, number>, names?: Record<string, string>) =>
  Object.entries(counts)
    .sort(([, a], [, b]) => b - a)
    .map(([name, n], i) => `${names?.[name] ?? name} pour ${i ? n : ordersOf(n)}`)
    .join(', ');

/** What a study read, line by line. */
export function readBy({ orders, projects, tools, traces }: StudyRun): [string, string][] {
  const total = Object.values(tools ?? {}).reduce((sum, n) => sum + n, 0);
  const twice = total > orders ? ' (un ordre qui change d’agent compte pour chacun)' : '';
  return [
    ['Projet', projects ? shares(projects) : 'inconnu'],
    ['Agent', tools ? shares(tools, toolNames) + twice : 'inconnu'],
    ['Traces', traces ? shares(traces, wayNames) : 'détail inconnu'],
  ];
}

/** The orders of two projects can share a name. */
export const orderName = ({ order, project }: Improvement['evidence'][number]) => (project ? `${order} (${project})` : order);

/** The study that named an improvement, when the daemon says which. */
export const studyOf = ({ study: id }: Improvement, { last, earlier = [] }: Study) => (id ? [last, ...earlier].find((run) => run?.id === id) : undefined);

/** The orders that an improvement quotes, among all the ones that its study read. */
export function restsOn(one: Improvement, study: Study): string {
  const names = [...new Map(one.evidence.map((from) => [from.id ?? orderName(from), orderName(from)])).values()];
  const n = names.length;
  const read = studyOf(one, study)?.orders ?? n;
  return `S’appuie sur ${read > n ? `${n} des ${read} ordres lus` : ordersOf(n)} : ${names.join(', ')}.`;
}

const phases: Record<OrderPhase, string> = {
  admitted: 'Reçu',
  planning: 'Plan',
  building: 'Code',
  checking: 'Contrôles',
  reviewing: 'Relecture',
  ready: 'À fusionner',
  delivered: 'Fusionné',
  abandoned: 'Abandonné',
};

const pieces: Record<string, string> = {
  'plan.ready': 'Plan prêt',
  'checks.local': 'Essais de l’agent',
  'checks.required': 'Contrôles de GitHub',
  'review.logic': 'Relecture de la logique',
  'review.spec': 'Réponse au plan',
  'review.threat': 'Relecture de sécurité',
  'review.attack_tests': 'Tests d’attaque gardés',
  'plan.archived': 'Plan archivé',
  'base.current': 'Branche à jour',
  'paths.reserved': 'Fichiers réservés',
};
export const isGiven = ({ state }: Piece) => state === 'given' || state === 'declared';
/** Something went wrong, against what is only yet to come. */
export const fails = ({ state, why = '' }: Piece) =>
  state === 'missing' && (/ (?:failed|was skipped, which is no pass)(?:; |$)/.test(why) || / has \d+ blocking: |, which no order may: /.test(why));
/** How much this review objects to that was answered by the agent alone: nobody else says that it is mended. */
export const contestedIn = ({ why = '' }: Piece) => Number(/ has (\d+) blocking, which only its agent answered$/.exec(why)?.[1] ?? 0);
export const isContested = (piece: Piece) => contestedIn(piece) > 0;
/** A step of the project's own goes by the name its owner gave it. */
export const pieceName = (name: string) => pieces[name] ?? name.replace(/^step\.(.+)$/, 'Étape « $1 »');

export const expectationNames: Record<string, string> = { expected: 'Résultat attendu', mustNotChange: 'À ne pas changer' };

export const axes: Record<string, string> = { logic: 'Logique', threat: 'Sécurité' };
const severities = new Map([['high', 'Grave'], ['medium', 'Moyen'], ['low', 'Mineur']]);
/** A reviewer writes it: any text can come. */
export const severity = (name: string) => severities.get(name) ?? 'Question';

/** The one line that every order follows, with what each step has to give. */
export const line = [
  { phase: 'planning', name: 'Plan', gives: ['plan.ready'] },
  { phase: 'building', name: 'Code', gives: ['paths.reserved', 'checks.local', 'review.spec'] },
  { phase: 'checking', name: 'Contrôles', gives: ['checks.required', 'base.current'] },
  { phase: 'reviewing', name: 'Relecture', gives: ['review.logic', 'review.threat', 'review.attack_tests', 'plan.archived'] },
  { phase: 'ready', name: 'Fusion', gives: [] },
] as const satisfies readonly { phase: OrderPhase; name: string; gives: readonly string[] }[];

/** A length of work, as a person says it. */
export function span(ms: number): string {
  const minutes = Math.floor(ms / 60_000);
  if (minutes < 1) return 'moins d’une minute';
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return minutes % 60 ? `${hours} h ${String(minutes % 60).padStart(2, '0')}` : `${hours} h`;
  return hours % 24 ? `${Math.floor(hours / 24)} j ${hours % 24} h` : `${hours / 24} j`;
}

const axis = (word: string) => (word === 'threat' ? 'de sécurité' : 'de la logique');
const plural = (n: number | string, one: string, many: string) => `${n} ${Number(n) > 1 ? many : one}`;

/** What it says of an order whose agent can run nothing: the file of Fleet's own command that is gone, or else how it failed, which begins with that file too. */
const lost =
  /^Fleet's own command does not run, so every command of its agent is refused: (?:(\/(?:(?!\/fleet (?:answers|failed:|timed|printed) ).)*\/fleet) is gone|(.+))\. Once it runs again, Fleet goes on by itself$/s;

const moment = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' });
/** A date of the daemon as a person says it here, or as it was written when it is none. */
const dated = (iso: string) => (Number.isNaN(Date.parse(iso)) ? iso : moment.format(Date.parse(iso)));

/** What the daemon says of an order: `daemon/orders.rs`, `orders/judge.rs`, `review.rs` and `drive.rs`. What holds it is in `holds.ts`. */
const said: [RegExp, (...values: string[]) => string][] = [
  [/^it changes (.+), which no order may: put it back .+$/, (path) => `Il touche ${path}, réservé. Son agent doit le remettre comme il était, sauf si tu autorises sa modification`],
  [
    /^(.+) requires no check on GitHub, so every one that reports on the PR counts instead\. .+$/s,
    (base) =>
      `Preuve plus faible : ${base} n’exige aucun contrôle sur GitHub. Fleet compte tous ceux qui tournent sur la PR, mais ne verrait pas qu’elle en retire ou en désactive un`,
  ],
  [
    lost,
    (file, failure) =>
      `La commande de Fleet ne se lance plus. Toutes les commandes de son agent sont refusées. ${file ? 'Remets ce fichier en place, l’ordre repartira seul' : 'L’ordre repartira seul dès qu’elle marchera'} : ${file ?? failure}`,
  ],
  [/^the change still moves after (\d+) (\w+) reviews$/, (n, one) => `Le changement bouge encore après ${n} relectures ${axis(one)}`],
  [/^the (\w+) review still blocks after (\d+) rounds$/, (one, n) => `La relecture ${axis(one)} bloque encore après ${n} tours`],
  [/^the (\w+) review failed (\d+) times: (.+)$/s, (one, n, why) => `La relecture ${axis(one)} a échoué ${n} fois : ${why}`],
  [
    /^(\d+) blocking objections? that only its agent answered: .+$/s,
    (n) => `Seul son agent a répondu à ${objectionsOf(Number(n))}. Fais vérifier sa réponse, ou fusionne la PR sur GitHub telle quelle`,
  ],
  [
    /^a long wait on GitHub since (\S+): its CI has not ended on the last commit of PR #(\d+), .+$/s,
    (since, n) =>
      `Longue attente de GitHub depuis le ${dated(since)}. La CI n’a pas fini sur le dernier commit de la PR #${n}, que son agent attend aussi. Regarde ses contrôles sur GitHub. L’ordre repart seul dès qu’ils finissent`,
  ],
  // Who acts next, and on what.
  [/^(.+); its PR was not read: (.+)$/s, (work, why) => `${say(work)}. Sa PR n’a pas pu être lue : ${why}`],
  [/^(.+); its optional checks could not all be read$/s, (work) => `${say(work)}. Ses contrôles facultatifs n’ont pas tous été lus`],
  [/^(.+); (?:others|its optional checks) still run$/s, (work) => `${say(work)}. Des contrôles facultatifs sont encore en cours`],
  [
    /^(.+); look first at its optional checks that failed: (.+?)(?: and (\d+) more)?$/s,
    (work, names, more) => `${say(work)}. Contrôles facultatifs en échec : ${names}${more ? ` et ${more} de plus` : ''}`,
  ],
  [
    /^(.+); includes (\d+) Chief-approved waivers?$/s,
    (work, n) => `${say(work)}. Comprend ${plural(n, 'dérogation approuvée par le Chief', 'dérogations approuvées par le Chief')}`,
  ],
  [
    /^merge (\S+) on GitHub(?:; look first at (.+))?$/s,
    (_, tests) => `Fusionne la PR sur GitHub${tests ? `. Regarde d’abord ${tests}` : ''}`,
  ],
  [/^takes \S+ out of draft$/, () => 'Sort la PR du brouillon'],
  [/^reads the PR again; the last try failed: (.+)$/s, (why) => `Relit la PR, le dernier essai a échoué : ${why}`],
  [/^reads the PR again after its start$/, () => 'Relit la PR après son démarrage'],
  [/^starts its agent$/, () => 'Son agent démarre'],
  [/^suspended, `fleet order resume \S+` takes it up again: .+$/s, () => 'Suspendu'],
  [/^the order is \w+$/, () => 'Plus rien à faire'],
  [/^its agent builds the change$/, () => 'Écrit le changement'],
  [/^its agent writes the plan$/, () => 'Écrit le plan'],
  [/^its agent is starting; .+$/, () => 'Son agent démarre. Si cela dure, regarde son terminal'],
  [/^answer its question: .+$/, () => 'Réponds à la question de son agent'],
  [/^the Chief answers its question, or hands it to you: .+$/, () => 'Le Chief regarde d’abord la question de son agent'],
  [/^sleeps until Fleet wakes it for (.+)$/s, (work) => `En veille. Fleet le réveillera pour ceci : ${lower(say(work))}`],
  [/^([a-z]+\.[a-z0-9_-]+): (.+)$/s, (name, why) => `${pieceName(name)} : ${lower(say(why))}`],
  // Why a piece is missing.
  [
    /^(.+ (?:failed|was skipped, which is no pass|is among too many checks to read)); (.+ (?:was skipped, which is no pass|is among too many checks to read|has not run on this commit))$/,
    (some, others) => `${say(some)} ; ${say(others)}`,
  ],
  [/^no READY plan was handed over with `.+`$/, () => 'Aucun plan prêt n’est remis'],
  [/^the branch has no PR$/, () => 'Pas encore de PR'],
  [/^this version was not handed over with `.+`$/, () => 'L’agent n’a pas encore remis cette version'],
  [/^the plan changed: say how .+$/, () => 'Le plan a changé, l’agent doit dire comment la PR y répond'],
  [/^the plan is not archived with `.+`$/, () => 'L’agent n’a pas encore archivé le plan'],
  [/^(.+) moved: merge it into the branch$/, (base) => `${base} a avancé, la branche doit la reprendre`],
  [/^this version of Fleet does not record it yet$/, () => 'Cette version de Fleet ne sait pas encore le vérifier'],
  [/^no check (.+) requires is known$/, (base) => `Aucun contrôle exigé par ${base} n’est connu`],
  [/^no check has run yet$/, () => 'Aucun contrôle n’a encore tourné'],
  [/^no check ran on this commit$/, () => 'Aucun contrôle n’a tourné sur ce commit'],
  [/^(.+) requires no check: (\d+) passed on this commit$/, (base, n) => `${base} n’exige aucun contrôle, ${plural(n, 'est passé', 'sont passés')} sur ce commit`],
  [/^(\d+) passed, and another can still come$/, (n) => `${plural(n, 'contrôle passé', 'contrôles passés')}, un autre peut encore arriver`],
  [/^(.+) was skipped, which is no pass$/, (names) => `${names} a été sauté, ce qui ne prouve rien`],
  [/^(.+) is among too many checks to read$/, (names) => `${names} se perd parmi trop de contrôles`],
  [/^(.+) has not run on this commit$/, (names) => `${names} n’a pas tourné sur ce commit`],
  [/^round (\d+) starts once the (?:required )?checks pass$/, (n) => `Le tour ${n} commence quand les contrôles passent`],
  [/^round (\d+) runs$/, (n) => `Tour ${n} en cours`],
  [/^the review starts once this version .+$/, () => 'Commence quand l’agent remet cette version'],
  [
    /^round (\d+) of the (\w+) review has (\d+) blocking: .+$/,
    (n, one, count) => `Le tour ${n} de la relecture ${axis(one)} a ${plural(count, 'point bloquant', 'points bloquants')} à corriger ou à réfuter`,
  ],
  [
    /^round (\d+) of the (\w+) review has (\d+) blocking, which only its agent answered$/,
    (n, one, count) => `Le tour ${n} de la relecture ${axis(one)} a ${objectionsOf(Number(count))}, et seul son agent y a répondu`,
  ],
  [/^the change moved since the last (\w+) review: .+$/, (one) => `Le changement a bougé depuis la relecture ${axis(one)}`],
  [
    /^the threat review lists (\d+) attack tests: .+$/,
    (n) => `La relecture de sécurité demande ${plural(n, 'test', 'tests')} à garder dans la suite`,
  ],
  [/^(.+) failed$/, (names) => `${names} en échec`],
  [/^(.+) runs$/, (names) => `${names} en cours`],
  [
    /^(.+) waits for earlier checks on this commit: (.+); awaited since (\S+)$/,
    (names, runs, since) =>
      `${names} attend la fin des contrôles précédents : ${runs.replace(/, (\d+) more$/, ' et $1 de plus')}. Attente depuis le ${dated(since)}`,
  ],
  [
    /^(.+) is among too many checks to read, and some still run: (.+); awaited since (\S+)$/,
    (names, runs, since) =>
      `${names} se perd parmi trop de contrôles, dont certains tournent encore : ${runs.replace(/, (\d+) more$/, ' et $1 de plus')}. Attente depuis le ${dated(since)}`,
  ],
  [/^(.+) runs; awaited since (\S+)$/, (names, since) => `${names} en cours. Attente depuis le ${dated(since)}`],
  // An older daemon names no run.
  [/^(.+) waits for earlier checks$/, (names) => `${names} attend les contrôles précédents`],
  [/^missing$/, () => 'Manque'],
  [/^waits$/, () => 'Attend'],
];

/** The start of a sentence that follows a colon. A name that begins it keeps its letters. */
export const lower = (text: string) => (/^(?:PR|CI|[A-ZÀ-Ý]{2})/.test(text) ? text : text[0].toLowerCase() + text.slice(1));

/** In French, or as the daemon wrote it when this window does not know the sentence. */
export function say(text: string): string {
  for (const [pattern, words] of said) {
    const found = pattern.exec(text);
    if (found) return words(...found.slice(1));
  }
  return text;
}

const kinds: Record<string, string> = {
  plan: 'Plan remis',
  submit: 'Version remise',
  archive: 'Plan archivé',
  retry: 'Relancé par toi',
  suspend: 'Suspendu par toi',
  resume: 'Repris par toi',
  wake: 'Agent réveillé',
  stalled: 'Agent sans résultat, à toi de voir',
  lost: 'Commande de Fleet en panne, à toi de voir',
  back: 'Commande de Fleet revenue',
  update: 'Branche mise à jour',
  opened: 'PR sortie du brouillon',
  pull: 'PR relue',
};

/** What an order did when it came to a phase. */
const reached: Record<OrderPhase, string> = {
  admitted: 'Ordre reçu',
  planning: 'Plan commencé',
  building: 'Code commencé',
  checking: 'Contrôles attendus',
  reviewing: 'Contrôles verts, en relecture',
  ready: 'Tout est acquis, à toi de fusionner',
  delivered: 'PR fusionnée',
  abandoned: 'Ordre abandonné',
};

/** One line of what happened. */
export function factText({ kind, phase, axis: read, round, status, blocking, remarks }: OrderFact): string {
  const review = `Relecture ${axis(read ?? '')}`;
  if (kind === 'review') return `${review} lancée${round ? `, tour ${round}` : ''}`;
  if (kind === 'review_end') {
    const turn = round ? `, tour ${round}` : '';
    if (status !== 'complete') return `${review} sans résultat${turn}`;
    if (blocking === undefined) return `${review} rendue${turn}`;
    return `${review}${turn} : ${blocking ? objectionsOf(blocking) : 'rien de bloquant'}${remarks ? `, ${remarksOf(remarks)}` : ''}`;
  }
  if (phase) return kind === 'phase' || kind === 'pull' ? reached[phase] : `${kinds[kind] ?? kind} · ${phases[phase]}`;
  return kinds[kind] ?? kind;
}

/** What it changes for its order: what is acquired, what stands in the way, or a mere step. */
export function factTone({ kind, phase, status, blocking }: OrderFact): 'success' | 'warning' | 'destructive' | 'muted' | 'next' {
  if (kind === 'review_end') return status !== 'complete' ? 'warning' : blocking ? 'destructive' : blocking === 0 ? 'success' : 'next';
  if (kind === 'lost') return 'destructive';
  if (kind === 'stalled') return 'warning';
  if (phase === 'abandoned') return 'muted';
  const acquired = kind === 'plan' || kind === 'archive' || kind === 'back' || phase === 'reviewing' || phase === 'ready' || phase === 'delivered';
  return acquired ? 'success' : 'next';
}

/** How long something has gone on, to the second at first. */
export const age = (ms: number) => (ms < 60_000 ? `${Math.max(0, Math.floor(ms / 1000))} s` : span(ms));

const figures = new Intl.NumberFormat('fr-FR');
/** The tokens of an order in all, under a head that says so. */
export const costOf = ({ cost }: OrderRow) => (cost?.total ? `${cost.whole ? '' : 'au moins '}${figures.format(cost.total)}` : 'pas encore comptés');
/** Those of one of its steps. The daemon leaves out a step where it found none. */
export function costIn({ cost }: OrderRow, phase: OrderPhase) {
  if (!cost?.total) return '';
  const used = cost.steps[phase];
  return used ? figures.format(used) : cost.whole ? 'aucun' : 'non compté';
}

/** What the order took, in counts. A count of zero is left out. */
export function took({ plans, versions, logic, threat, failed, high, wakes, stalls, retries }: Tally): string[] {
  const counts: [number, string, string][] = [
    [plans, 'plan remis', 'plans remis'],
    [versions, 'version', 'versions'],
    [logic, 'relecture de la logique', 'relectures de la logique'],
    [threat, 'relecture de sécurité', 'relectures de sécurité'],
    [high, 'point grave trouvé', 'points graves trouvés'],
    [failed, 'relecture sans résultat', 'relectures sans résultat'],
    [wakes, 'réveil', 'réveils'],
    [stalls, 'arrêt faute de progrès', 'arrêts faute de progrès'],
    [retries, 'relance de ta part', 'relances de ta part'],
  ];
  return counts.filter(([n]) => n > 0).map(([n, one, many]) => plural(n, one, many));
}

/** Since when an order waits for the owner, else when it last moved. */
export const sinceOf = ({ waitsSince, movedAt, createdAt }: OrderRow) => waitsSince ?? movedAt ?? createdAt;

const retryableKinds = new Set<HoldKind>(['stalled', 'reserved', 'moving', 'unread', 'contested']);

/**
 * Fleet's own command holds it: it goes on by itself once that command runs again. While its PR cannot be read, the
 * daemon does not try the command for it, and gives it the read to wait for.
 */
export const isHalted = ({ who, hold, held }: OrderRow) =>
  who === 'owner' && (held && knownHoldKind(held.kind) ? held.kind === 'command' : lost.test(hold ?? ''));
/** Fleet is paused for this order. */
export const isPaused = ({ who, action, held }: OrderRow) =>
  who === 'owner' && (held && knownHoldKind(held.kind) ? held.kind === 'paused' : action.startsWith('Fleet is paused: '));
/** Whether this hold can be lifted by `fleet order retry`. */
export const isRetryableHold = ({ hold, held }: OrderRow) =>
  held && knownHoldKind(held.kind) ? retryableKinds.has(held.kind) : !!hold?.includes('`fleet order retry ');
/** Fleet has it on record, and its agent is not there yet. */
export const isStarting = ({ who, action }: OrderRow) => who === 'fleet' && action === 'starts its agent';
/** GitHub takes long: the daemon tells its owner, who has nothing to do, and it goes on by itself. */
export const slow = /^a long wait on GitHub since (\S+): /;
export const isSlow = ({ hold }: OrderRow) => slow.test(hold ?? '');
/** Its owner has the next move. */
export const isMine = (order: OrderRow) => order.who === 'owner' && !isHalted(order) && !isSlow(order);

/** Fleet's own command does not run: one thing to mend, however many orders it holds. */
export interface Outage {
  held: OrderRow[];
  since: number;
  /** The one that is gone. */
  file?: string;
  /** How it fails while its files are there. The daemon keeps the first one that it met. */
  failure?: string;
  /** The machine where the command failed, when the daemon names it. */
  machine?: string;
  /** How Fleet was installed on that machine, when known. */
  install?: InstallKind;
}

/** The daemon tries the command for each order in turn: the one that moved last says how it is now. */
export function outageOf(orders: OrderRow[]): Outage | undefined {
  const held = orders.filter(isHalted);
  const [last] = [...held].sort((a, b) => (b.movedAt ?? 0) - (a.movedAt ?? 0));
  if (!last) return undefined;
  if (last.held?.kind === 'command') {
    const { file, reason, machine, install } = last.held;
    return {
      held,
      since: Math.min(...held.map(sinceOf)),
      file,
      failure: file ? undefined : reason,
      ...(machine && { machine }),
      ...(knownInstall(install) && { install }),
    };
  }
  const [said, file, failure] = lost.exec(last.hold ?? '') ?? [];
  return said ? { held, since: Math.min(...held.map(sinceOf)), file, failure } : undefined;
}

/** What waits for the owner comes first, the one that has waited longest before the others. A long wait on GitHub comes last. */
export function ranked(orders: OrderRow[]): OrderRow[] {
  const rank = (order: OrderRow) => (isMine(order) ? sinceOf(order) : Number.MAX_SAFE_INTEGER - (isSlow(order) ? 0 : 1));
  return [...orders].sort((a, b) => rank(a) - rank(b));
}

/** An improvement that goes on outside of any order: its agent is at it, or its PR is open. */
export interface Improving {
  one: Improvement;
  member: Member;
}

/** A board and a study can be refreshed separately, across reuse of the thread id. */
export function improvementAgent(one: Improvement, members: readonly Member[]) {
  const progress = one.learning;
  if (one.state !== 'started' || !one.work || !mayLinkWork(progress) || progress?.workKind === 'order') return;
  const member = members.find(({ id }) => id === one.work);
  if (!member || member.project !== one.target) return;
  if (progress?.workGeneration && member.generation !== progress.workGeneration) return;
  if (progress?.stage === 'unknown' && progress.workKind === 'thread'
    && (member.pr?.number !== progress.pr || member.pr?.state !== 'OPEN')) return;
  return member;
}

/**
 * The rules of the orders change through one agent and not through an order, which could not touch them. An agent that
 * left the board says nothing of its PR any more: the study still tells where the improvement was started.
 */
export function improvingOf(page: OrderPage | undefined, board: Reading): Improving[] {
  const members = board.desktop.missions.flatMap((mission) => mission.members);
  /** The daemon no longer reads the PR of an agent that is over. The list of the open ones, once read whole, tells. */
  const whole = !!board.prs?.groups && board.prs.read >= board.prs.total;
  const left = (member: Member) => member.pr?.state === 'OPEN' && (!whole || !!listedPull(memberPull(member), board));
  return (page?.study?.improvements ?? []).flatMap((one) => {
    if (one.learning?.workKind && !['working', 'blocked', 'unknown'].includes(one.learning.stage)) return [];
    const member = improvementAgent(one, members);
    const goes = member && member.pr?.state !== 'MERGED' && (!isFinished(member) || left(member));
    return goes ? [{ one, member }] : [];
  });
}

/** What its agent is at, and whether the owner has the next move. */
export function standing({ member }: Improving, board: Reading) {
  const { kind, text } = memberState(member, board);
  const over = isFinished(member);
  // While its work goes on, the only thing done is a PR that is ready. Once it is over, nobody but the owner sees to
  // the PR, and nothing says that it can be merged.
  return { text, over, ready: kind === 'done' && !over, mine: over || kind === 'done' || kind === 'waiting' };
}

export function dueReviews(study: Study | undefined, now: string) {
  const at = Date.parse(now);
  return study?.improvements.filter((one) => one.state === 'started' && awaitsReview(one.learning, at)) ?? [];
}

/** An ended agent can both have an open PR and need a merge check. */
export function waitingIn(page: OrderPage | undefined, board: Reading) {
  const mine = new Set(dueReviews(page?.study, board.at).map((one) => one.id));
  for (const active of improvingOf(page, board)) {
    if (standing(active, board).mine) mine.add(active.one.id);
  }
  const open = page?.open ?? [];
  return open.filter(isMine).length + (open.some(isHalted) ? 1 : 0) + mine.size;
}

/** An order that the Chief wrote, for the owner to start. */
export interface OrderDraft {
  project: string;
  slug: string;
  task: string;
  /** The folder of the repo, as the project names it. */
  repo?: string;
}

/**
 * The order of a block of a reply: its project, its repo when the project has several, its name, an empty line, then
 * the whole request. Nothing when the block is not closed: a reply that is still being written, or was cut, holds only a part of the request.
 */
export function draftOf(raw: string, text: string): OrderDraft | undefined {
  const opens = /^\s*(`{3,}|~{3,})/.exec(raw)?.[1];
  const closes = /\n[ \t]*(`{3,}|~{3,})\s*$/.exec(raw)?.[1];
  if (!opens || !closes || closes[0] !== opens[0] || closes.length < opens.length) return;
  const found = /^\s*projet[ \t]*:[ \t]*(\S+)[ \t]*\r?\n(?:dépôt[ \t]*:[ \t]*(\/[^\r\n]*\S)[ \t]*\r?\n)?nom[ \t]*:[ \t]*([a-z0-9][a-z0-9-]{0,29})[ \t]*\r?\n\s*\n([^]+)$/.exec(text);
  const task = found?.[4].trim();
  return found && task ? { project: found[1], slug: found[3], task, ...(found[2] && { repo: found[2] }) } : undefined;
}

/** The first line of a request names its order, as in the daemon. */
export const titleOf = (task: string) => [...(task.split('\n').map((line) => line.trim()).find(Boolean) ?? '').replace(/^[# ]+/, '')].slice(0, 200).join('');

/** Whether a draft became this order. One that was given up can be started again. */
export const sameAs = ({ project, repo, slug, asked, title, phase }: OrderRow, draft: OrderDraft) =>
  phase !== 'abandoned' && project === draft.project && (!repo || !draft.repo || repo === draft.repo) && (asked ?? slug) === draft.slug && title === titleOf(draft.task);
