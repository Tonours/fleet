import type { Desktop, Personal } from './desktop';
import { point, shortName } from './names.ts';
import { host } from './phone.ts';

export type Target = 'local' | 'macbook-work';
export type Failure =
  | 'refused' | 'incompatible' | 'invalid' | 'offline' | 'timeout' | 'unavailable' | 'tooLarge'
  /** Only on a phone: its keys did not sign. */
  | 'locked' | 'canceled' | 'invalidated';

interface Page<T> {
  items: T[];
  more: number;
}

interface Proposal {
  id?: string;
  agent: string;
  summary: string;
}

export function compareQuestions(a: Question, b: Question) {
  return (
    (a.priority ?? 2) - (b.priority ?? 2) ||
    (a.createdAt ?? '~').localeCompare(b.createdAt ?? '~') ||
    (a.id ?? '').localeCompare(b.id ?? '')
  );
}

export interface Question {
  actionable?: boolean; members?: string[]; priority?: number | null;
  priorityReason?: 'deadline' | 'blocked' | 'escalated' | null;
  deadline?: number | null;
  asker: string; text: string; project?: string | null; id?: string;
  createdAt?: string; options?: {key: string; label: string}[];
  recommended?: string | null; recommendedText?: string | null;
}

export interface Snapshot {
  desktop?: Desktop | null;
  /** The process behind this reading. A restart on the same database changes it. */
  daemon?: { pid: number; startedAt?: string | null } | null;
  at: string;
  paused: boolean;
  sources: { name: string; stale: boolean; readAt?: string | null }[];
  needsYou: {
    questions: Page<Question>;
    proposals: Page<Proposal>;
    unknown: Page<Proposal>;
    blocked: Page<{ name: string; session?: string }>;
    trust: Page<{ project: string; id?: string }>;
  };
  threads: Page<{
    id: string;
    project: string;
    slug: string;
    state: string;
    note: string | null;
    noteAt: string | null;
    createdAt: string;
    progress?: { sample: number; estimate: { percent: number; late: boolean } | null } | null;
  }>;
  prs: {
    total: number;
    read: number;
    readAt?: string | null;
    groups?: { key: string; items: Personal[] }[];
    requests: { repo: string; number: number; title?: string; author?: string }[] | null;
  } | null;
}

export const failures: Record<Failure, string> = {
  offline: 'Hors connexion',
  unavailable: 'Relevé indisponible',
  tooLarge: 'Relevé trop volumineux',
  timeout: 'Fleet ne répond pas',
  incompatible: 'Version de Fleet incompatible',
  invalid: 'Réponse de Fleet illisible',
  refused: 'Accès refusé par Fleet',
  locked: 'Téléphone verrouillé',
  canceled: 'Empreinte annulée',
  invalidated: 'Appairage à refaire',
};

const unsigned = new Map<unknown, string>([
  ['locked', 'Téléphone verrouillé, rien n’est parti. Déverrouille-le, puis recommence.'],
  ['canceled', 'Empreinte annulée, rien n’est parti.'],
  ['invalidated', 'Les empreintes de ce téléphone ont changé, rien n’est parti. Pour l’appairer à nouveau, choisis « Oublier cet ordinateur » dans le menu.'],
]);

/** Why nothing left the phone, when its keys did not sign. The owner is given back what they were sending. */
export const unsent = (error: unknown) => unsigned.get(error);

/** After a comma: « Ce poste, hors connexion ». */
export const inSentence = (text: string) => (text.startsWith('Fleet') ? text : text[0].toLowerCase() + text.slice(1));

export function failureOf(error: unknown): Failure {
  return typeof error === 'string' && Object.hasOwn(failures, error)
    ? error as Failure : 'offline';
}

const states: Record<string, string> = {
  working: 'En cours',
  sleeping: 'En veille',
  failed: 'En échec',
  resolved: 'Terminé',
  starting: 'Démarrage',
  blocked: 'Bloqué',
};

export type NeedKind = 'question' | 'unknown' | 'proposal' | 'blocked' | 'trust';
export type VerificationKind = Exclude<NeedKind, 'question'>;

interface QuestionEntry {
  /** Stable by reliable ID when present; local occurrence key for anonymous homonyms. */
  key: string;
  question: Question;
}

export interface VerificationItem {
  /** Local list key for rendering/search only; never a protocol identity or deep link. */
  key: string;
  /** What the daemon calls it: the id of an action, the session of an agent, the digest of a repository. */
  id?: string;
  kind: VerificationKind;
  kindLabel: string;
  title: string;
  /** The agent it speaks of, as the daemon writes it. */
  agent?: string;
  detail?: string;
  note: string;
}

export interface OmittedCounts {
  questions: number;
  unknown: number;
  proposals: number;
  blocked: number;
  trust: number;
  total: number;
}

interface OmittedSummary {
  total: number;
  counts: OmittedCounts;
  breakdown: string[];
}

export interface PresentOptions {
  committed?: readonly string[];
}

export function questionKey(q: Question) {
  return q.id ? `id:${q.id}` : JSON.stringify([q.project, q.asker, q.createdAt, q.text]);
}

/** The machines whose Fleet this window can read, one at a time, as it calls them. */
export const machines: Record<Target, string> = {
  get local() {
    return host ?? 'Ce poste';
  },
  'macbook-work': 'macbook-work',
};

/** A machine inside a sentence. */
export const hostOf = (target: Target) => (target === 'local' ? (host ?? 'ce poste') : target);

/** It gives no sign any more. After another failure it answers, and its reading is what lacks. */
export const isSilent = (error: Failure | null) => error === 'offline' || error === 'timeout';

/** How a machine is, in two words, after its name in the menu. */
export function healthOf(board: Snapshot | null, error: Failure | null): string {
  if (error) return !isSilent(error) ? 'à vérifier' : board ? 'ne répond plus' : 'ne répond pas';
  if (!board) return 'connexion…';
  if (board.paused) return 'en pause';
  return board.desktop?.dialogue || board.desktop?.decisions ? 'répond' : 'lecture seule';
}

/** What the owner can do of a reading that failed. */
export function guidance(error: Failure, target: Target): string {
  switch (error) {
    case 'refused':
      return host
        ? `${host} n’accepte plus ce téléphone. S’il y a été révoqué, choisis « Oublier cet ordinateur » dans le menu, puis appaire-le à nouveau.`
        : 'Fleet n’autorise pas cette lecture. Vérifie les droits du client.';
    case 'invalidated':
      return 'Les empreintes de ce téléphone ont changé. Oublie cet ordinateur, puis appaire-le à nouveau.';
    case 'locked':
      return 'Déverrouille-le. Nouvelle tentative automatique.';
    case 'incompatible':
      return 'Le daemon doit prendre en charge le protocole 1 et la lecture du tableau.';
    case 'unavailable':
      return 'Fleet répond mais le relevé n’est pas disponible. Nouvelle tentative automatique.';
    case 'tooLarge':
      return 'La réponse dépasse la limite de 16 Mio. Consulte le tableau avec le CLI Fleet.';
    case 'invalid':
      return 'Le relevé reçu est incomplet ou illisible. Vérifie la version du daemon.';
    default:
      if (host)
        return `${host} doit être allumé${target === 'local' ? '' : ` et joindre ${target}`}, et Tailscale actif sur ce téléphone.`;
      return target === 'local'
        ? 'Vérifie que le daemon Fleet est lancé sur ce poste ou choisis le Mac dans le menu.'
        : 'Vérifie la connexion SSH à macbook-work et le daemon sur le Mac.';
  }
}

/** Where the detail of one check is, when no window here has it. */
export const checkRecourse = (target: Target) => `Le détail est dans fleet control, sur ${hostOf(target)}.`;

/** The same for a list that was cut. */
export function verificationRecourse(target: Target): string {
  return `Consulte le détail sur ${hostOf(target)} avec fleet control ou fleet topo (limite de 100 par liste, sans pagination).`;
}

function nonNegativeInt(value: number | undefined): number {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? Math.trunc(value) : 0;
}

export function present(board: Snapshot, options: PresentOptions = {}) {
  // Project ONLY the five explicit needsYou pages; exclude kept, desktop.hidden, watches and PRs.
  const { questions, proposals, unknown, blocked, trust } = board.needsYou;
  const committed = new Set(options.committed ?? []);
  const seenIds = new Set<string>();
  const anonSeen = new Map<string, number>();
  const questionEntries: QuestionEntry[] = [];

  for (const q of [...questions.items].sort(compareQuestions)) {
    const id = typeof q.id === 'string' && q.id.length > 0 ? q.id : undefined;
    if (id) {
      if (committed.has(id) || seenIds.has(id)) continue;
      seenIds.add(id);
      questionEntries.push({ key: `id:${id}`, question: q });
    } else {
      const base = questionKey(q);
      const count = (anonSeen.get(base) ?? 0) + 1;
      anonSeen.set(base, count);
      questionEntries.push({ key: count === 1 ? base : `${base}#${count}`, question: q });
    }
  }
  const projectedQuestions = questionEntries.map((entry) => entry.question);

  // Two of them can read the same: never deduplicate homonyms.
  const verifications: VerificationItem[] = [];
  const pushVerification = (item: Omit<VerificationItem, 'key'>) => {
    verifications.push({ key: `v:${verifications.length}`, ...item });
  };
  for (const item of unknown.items) {
    pushVerification({
      id: item.id,
      kind: 'unknown',
      kindLabel: 'Résultat à vérifier',
      title: item.summary,
      agent: item.agent || undefined,
      detail: item.agent ? shortName(item.agent, board) : undefined,
      note: 'Résumé seul · statut de livraison incertain.',
    });
  }
  for (const item of proposals.items) {
    pushVerification({
      id: item.id,
      kind: 'proposal',
      kindLabel: 'Proposition à vérifier',
      title: item.summary,
      agent: item.agent || undefined,
      detail: item.agent ? shortName(item.agent, board) : undefined,
      note: 'Résumé seul · aucune approbation depuis cet écran.',
    });
  }
  for (const item of blocked.items) {
    pushVerification({
      id: item.session,
      kind: 'blocked',
      kindLabel: 'Agent bloqué',
      title: shortName(item.name, board),
      agent: item.name,
      note: 'Résumé seul · inspection requise.',
    });
  }
  for (const item of trust.items) {
    pushVerification({
      id: item.id,
      kind: 'trust',
      kindLabel: 'Accès à vérifier',
      title: item.project,
      note: 'Résumé seul · vérification d’accès requise.',
    });
  }

  const counts: OmittedCounts = {
    questions: nonNegativeInt(questions.more),
    unknown: nonNegativeInt(unknown.more),
    proposals: nonNegativeInt(proposals.more),
    blocked: nonNegativeInt(blocked.more),
    trust: nonNegativeInt(trust.more),
    total: 0,
  };
  counts.total = counts.questions + counts.unknown + counts.proposals + counts.blocked + counts.trust;

  const breakdown: string[] = [];
  if (counts.questions > 0) breakdown.push(`${counts.questions} décision${counts.questions > 1 ? 's' : ''}`);
  if (counts.unknown > 0)
    breakdown.push(`${counts.unknown} résultat${counts.unknown > 1 ? 's' : ''} à vérifier`);
  if (counts.proposals > 0) breakdown.push(`${counts.proposals} proposition${counts.proposals > 1 ? 's' : ''}`);
  if (counts.blocked > 0)
    breakdown.push(`${counts.blocked} session${counts.blocked > 1 ? 's' : ''} bloquée${counts.blocked > 1 ? 's' : ''}`);
  if (counts.trust > 0) breakdown.push(`${counts.trust} accès à vérifier`);

  const omitted: OmittedSummary = { total: counts.total, counts, breakdown };
  const attention = projectedQuestions.length + verifications.length + omitted.total;
  const staleSources = board.sources.filter((source) => source.stale);
  const partial =
    omitted.total > 0 ||
    staleSources.length > 0 ||
    board.prs === null ||
    board.prs.read < board.prs.total ||
    board.threads.more > 0;

  function priority() {
    const question = projectedQuestions[0];
    if (question) return { label: shortName(question.asker, board), text: question.text };
    const first = verifications[0];
    if (first) {
      if (first.kind === 'proposal') return { label: first.detail ?? 'Proposition', text: first.title };
      return { label: first.kindLabel, text: first.title };
    }
    if (omitted.total > 0) return { label: 'Détail incomplet', text: 'Consulte Fleet pour voir la suite.' };
    return null;
  }

  const threads = board.threads.items.map(t => ({
    ...t, date: t.noteAt ?? t.createdAt, state: Object.hasOwn(states, t.state) ? states[t.state] : t.state,
  })).sort((a, b) => b.date.localeCompare(a.date));

  return {
    priority: priority(),
    attention,
    questions: projectedQuestions,
    questionEntries,
    verifications,
    omitted,
    staleSources,
    partial,
    threads,
  };
}

export type PresentedBoard = ReturnType<typeof present>;

export interface SourceFreshness {
  kind: 'stale' | 'partial' | 'paused' | 'disconnected' | 'idle' | 'fresh';
  /** A dot beside the name of the machine. */
  tone?: 'warning';
  /** Read after the name of the machine: « Ce poste, tout est à jour ». */
  label: string;
  /** Beside « Lire à nouveau », in the menu. */
  detail: string;
  staleSources: Snapshot['sources'];
  /** What the reading lacks besides its stale sources. */
  partialReasons: string[];
  confirmedIdle: boolean;
}

// During startup, a source may still be within its poll interval without a first success.
export function observed(source: Snapshot['sources'][number]) {
  return !!source.readAt && Number.isFinite(Date.parse(source.readAt));
}

/** How the owner calls a source, in a sentence then in the menu, and what it makes doubtful once late. */
const known: Record<string, [name: string, short: string, doubt: string]> = {
  github: ['GitHub', 'GitHub', 'L’état des PR peut dater.'],
  linear: ['Linear', 'Linear', 'Les tickets peuvent dater.'],
  watcher: ['Le suivi des reviews', 'Reviews', 'Les reviews peuvent dater.'],
};

/** The short name of a source, in the menu and on the page of its machine. */
export const sourceName = ({ name }: Snapshot['sources'][number]) => known[name.toLowerCase()]?.[1] ?? name;

function late(source: Snapshot['sources'][number], reference: string) {
  const [name, short, doubt] = known[source.name.toLowerCase()] ?? [source.name, source.name];
  if (!observed(source)) return { text: `${name} n’a pas encore répondu`, short: `${short} : aucune lecture` };
  return {
    text: `${name} ne répond plus ${dated('depuis', source.readAt!, reference)}`,
    short: `${short} : ${dateLabel(source.readAt!, reference)}`,
    doubt,
  };
}

/** The line under the bar: each late source, since when, and what it makes doubtful. */
export function lateLine(board: Snapshot): string {
  return board.sources
    .filter((source) => source.stale)
    .map((source) => late(source, board.at))
    .map(({ text, doubt }) => [text + point(text), doubt].filter(Boolean).join(' '))
    .join(' ');
}

/** The hour of what GitHub last said, for a state that depends on it. Only when GitHub is late. */
export function lateHour(board: Snapshot): string {
  const github = board.sources.find((source) => source.stale && source.name.toLowerCase() === 'github');
  return github && observed(github) ? ' ' + dated('à', github.readAt!, board.at, true) : '';
}

/** What stops the owner from sending, whoever answers: the cause, and since when. */
export function obstacle(board: Snapshot, target: Target, error: Failure | null, at: string): string {
  if (error) {
    const since = dated('depuis', at, new Date().toISOString());
    return `${failures[error]} ${since}${point(since)}`;
  }
  if (board.paused) return 'Fleet est en pause, rien ne part.';
  if (!board.desktop) return 'Aperçu limité. Mets Fleet à jour pour répondre et lui écrire d’ici.';
  if (board.desktop.dialogue) return '';
  return board.desktop.decisions
    ? `La conversation n’est pas activée sur ${hostOf(target)}.`
    : `Lecture seule sur ${hostOf(target)}.`;
}

export function sourceFreshness(
  board: Snapshot,
  options: { error?: Failure | null; at?: string; committed?: readonly string[]; pending?: boolean } = {},
): SourceFreshness {
  const view = present(board, { committed: options.committed });
  const { staleSources, omitted, partial, attention } = view;
  const partialReasons: string[] = [];
  if (!board.sources.length) partialReasons.push('Aucune source déclarée.');
  const unread = board.sources.filter((s) => !s.stale && !observed(s));
  if (unread.length) {
    partialReasons.push(`Première lecture non confirmée · ${unread.map(sourceName).join(', ')}.`);
  }
  if (omitted.total > 0) {
    partialReasons.push(`Hors de ce relevé : ${omitted.breakdown.join(' · ')}.`);
  }
  if (board.prs === null) {
    partialReasons.push('PR GitHub indisponibles dans ce relevé.');
  } else if (board.prs.read < board.prs.total) {
    partialReasons.push(`${board.prs.read} PR lues sur ${board.prs.total}.`);
  }
  if (board.threads.more > 0) {
    partialReasons.push(
      `${board.threads.more} autre${board.threads.more > 1 ? 's' : ''} sujet${board.threads.more > 1 ? 's' : ''} hors du relevé.`,
    );
  }
  if (board.desktop?.watchError) {
    partialReasons.push('Surveillance des reviews en erreur.');
  }
  if (board.desktop && (board.desktop.moreLive > 0 || board.desktop.moreWork > 0)) {
    partialReasons.push('Liste des agents actifs partielle.');
  }

  if (board.desktop && (board.desktop.watchMore > 0 || board.desktop.requestsMore > 0)) {
    partialReasons.push('Liste des reviews partielle.');
  }
  if ((board.prs?.requests?.length ?? 0) >= 50) {
    partialReasons.push('Demandes de relecture limitées aux 50 plus anciennes.');
  }
  const told = { staleSources, partialReasons, confirmedIdle: false };
  // What the reading itself lacks. It is still said after a failure or a pause.
  const lines = staleSources.map((source) => late(source, board.at));
  const lack = lines.length > 0
    ? {
        label: lines.map((line) => line.text).join(', '),
        detail: lines.length === 1 ? lines[0].short : `${lines.length} sources en retard`,
      }
    : partial || partialReasons.length > 0
      ? { label: 'relevé partiel', detail: 'relevé partiel' }
      : undefined;
  const then = (first: string, more?: string) => (more ? `${first}, ${more}` : first);
  if (options.error) {
    const at = options.at ?? board.at;
    const now = new Date().toISOString();
    return {
      ...told,
      kind: 'disconnected',
      tone: 'warning',
      label: then(`${inSentence(failures[options.error])} ${dated('depuis', at, now)}`, lack?.label),
      detail: then(`relevé ${dated('de', at, now)}`, lack?.detail),
    };
  }
  if (board.paused) {
    return {
      ...told,
      kind: 'paused',
      tone: lack && 'warning',
      label: then('en pause', lack?.label),
      detail: then('en pause', lack?.detail),
    };
  }
  if (lack) return { ...told, kind: lines.length > 0 ? 'stale' : 'partial', tone: 'warning', ...lack };
  const hasAttention = attention > 0 || !!options.pending;
  const busy = board.threads.items.some((t) => t.state !== 'resolved') ||
    board.desktop?.agents?.length || board.desktop?.others?.length ||
    board.desktop?.missions?.some((mission) => mission.members.some((m) => m.stage !== 'done')) ||
    board.desktop?.watch?.some((w) => w.state === 'running') || board.prs?.requests?.length ||
    board.prs?.groups?.some(({ items }) => items.some(({ forYou }) => forYou));
  const idle = !hasAttention && !busy;
  return {
    ...told,
    kind: idle ? 'idle' : 'fresh',
    label: 'tout est à jour',
    detail: 'à jour',
    confirmedIdle: idle,
  };
}

const pad = (n: number) => String(n).padStart(2, '0');
const clock = (date: Date) => `${pad(date.getHours())}:${pad(date.getMinutes())}`;

// Index by the live local weekday and month, even if the system timezone changes.
const weekday = new Intl.DateTimeFormat('fr-FR', { weekday: 'long', timeZone: 'UTC' });
const weekdays = Array.from({ length: 7 }, (_, day) => weekday.format(Date.UTC(2023, 0, 1 + day)));
const monthName = new Intl.DateTimeFormat('fr-FR', { month: 'long', timeZone: 'UTC' });
const monthNames = Array.from({ length: 12 }, (_, month) => monthName.format(Date.UTC(2023, month)));
export const months = ['janv.', 'févr.', 'mars', 'avr.', 'mai', 'juin', 'juil.', 'août', 'sept.', 'oct.', 'nov.', 'déc.'];

/** `12 déc.`, with its year when the reading is from another one. */
function dayOf(date: Date, reference?: Date): string {
  const day = `${date.getDate() === 1 ? '1er' : date.getDate()} ${months[date.getMonth()]}`;
  return date.getFullYear() === reference?.getFullYear() ? day : `${day} ${date.getFullYear()}`;
}

/** Midnights from one day to the other. Rounded, because a clock change makes a day of 23 or 25 hours. */
const daysBetween = (date: Date, reference: Date) =>
  Math.round((new Date(reference).setHours(0, 0, 0, 0) - new Date(date).setHours(0, 0, 0, 0)) / 86_400_000);

/**
 * Every date of the app, as a person says it on the day of the snapshot, in local time.
 * The snapshot of another day than `now` is an old one: its « hier » is not the reader's, so the date is written.
 * From the seventh day a date stands alone, unless what it dates needs its hour: `timed`.
 */
export function dateLabel(value: string | number, reference: string, now = new Date(), timed = false): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return 'Date inconnue';
  const today = new Date(reference);
  if (daysBetween(today, now) !== 0) return `${dayOf(date, now)}, ${clock(date)}`;
  const days = daysBetween(date, today);
  if (days === 0) return clock(date);
  if (days === 1) return `hier, ${clock(date)}`;
  if (days > 1 && days < 7) return `${weekdays[date.getDay()]}, ${clock(date)}`;
  // What is to come keeps its hour, and its date: « mardi » names a past day.
  return days < 0 || timed ? `${dayOf(date, today)}, ${clock(date)}` : dayOf(date, today);
}

const articles = { 'à': 'le', de: 'du', avant: 'avant le', depuis: 'depuis le', Depuis: 'Depuis le', 'jusqu’à': 'jusqu’au' };

/** A date after the word that introduces it: « à 08:20 », « d’hier, 19:12 », « jusqu’au 12 déc. ». */
export function dated(word: keyof typeof articles, value: string | number, reference: string, timed = false): string {
  const label = dateLabel(value, reference, undefined, timed);
  if (/^\d\d:/.test(label)) return `${word} ${label}`;
  if (/^\d/.test(label)) return `${articles[word]} ${label}`;
  if (word === 'de' && label.startsWith('hier')) return `d’${label}`;
  return word === 'à' ? label : `${word} ${label}`;
}

/** What a reading took, after « relevé »: « de 10:00 à 10:05 ». Its end gives its day only when it is another one. */
export function lasted(since: number, until: number, reference: string): string {
  const [first, last] = [since, until].map((at) => new Date(at));
  const start = dated('de', since, reference, true);
  if (daysBetween(first, last) !== 0) return `${start} ${dated('jusqu’à', until, reference, true)}`;
  return clock(first) === clock(last) ? start : `${start} à ${clock(last)}`;
}

/** A chosen moment read back with its timezone, so a clock change shows before it matters. */
export function momentLabel(value: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return '';
  const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
  const offset = -date.getTimezoneOffset();
  const gap = `UTC${offset < 0 ? '-' : '+'}${pad(Math.trunc(Math.abs(offset) / 60))}:${pad(Math.abs(offset) % 60)}`;
  return `${dayOf(date)}, ${clock(date)} · ${timeZone} (${gap})`;
}

/** « Jeudi 14 janvier, 09:00 »: the day and the hour of a reading, at the head of the page. */
export function dayAndHour(value: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return 'Date inconnue';
  const day = weekdays[date.getDay()];
  return `${day[0].toUpperCase()}${day.slice(1)} ${date.getDate() === 1 ? '1er' : date.getDate()} ${monthNames[date.getMonth()]}, ${clock(date)}`;
}

/** The heading of one day in a list. */
export function dayLabel(value: string, reference: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return 'Date inconnue';
  const today = new Date(reference);
  const days = daysBetween(date, today);
  if (days === 0) return 'Aujourd’hui';
  if (days === 1) return 'Hier';
  return `${weekdays[date.getDay()]} ${dayOf(date, today)}`;
}
