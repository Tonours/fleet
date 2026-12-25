import type { Desktop, Personal } from './desktop';
export type Target = 'local' | 'macbook-work';
export type Failure = 'refused' | 'incompatible' | 'invalid' | 'offline' | 'timeout' | 'unavailable' | 'tooLarge';

interface Page<T> {
  items: T[];
  more: number;
}

interface Proposal {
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
    blocked: Page<{ name: string }>;
    trust: Page<{ project: string }>;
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
};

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

export interface QuestionEntry {
  /** Stable by reliable ID when present; local occurrence key for anonymous homonyms. */
  key: string;
  question: Question;
}

export interface VerificationItem {
  /** Local list key for rendering/search only; never a protocol identity or deep link. */
  key: string;
  kind: VerificationKind;
  kindLabel: string;
  title: string;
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

export interface OmittedSummary {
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

const host = (target: Target) => (target === 'local' ? 'ce poste' : target);

export function verificationRecourse(target: Target): string {
  return `Consulte le détail sur ${host(target)} avec fleet control ou fleet topo (limite de 100 par liste, sans pagination).`;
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

  // Non-question rows carry no reliable identity on protocol 1: never deduplicate homonyms.
  const verifications: VerificationItem[] = [];
  const pushVerification = (item: Omit<VerificationItem, 'key'>) => {
    verifications.push({ key: `v:${verifications.length}`, ...item });
  };
  for (const item of unknown.items) {
    pushVerification({
      kind: 'unknown',
      kindLabel: 'Résultat à vérifier',
      title: item.summary,
      detail: item.agent || undefined,
      note: 'Résumé seul · statut de livraison incertain.',
    });
  }
  for (const item of proposals.items) {
    pushVerification({
      kind: 'proposal',
      kindLabel: 'Proposition à vérifier',
      title: item.summary,
      detail: item.agent || undefined,
      note: 'Résumé seul · aucune approbation depuis cet écran.',
    });
  }
  for (const item of blocked.items) {
    pushVerification({
      kind: 'blocked',
      kindLabel: 'Agent bloqué',
      title: item.name,
      note: 'Résumé seul · inspection requise.',
    });
  }
  for (const item of trust.items) {
    pushVerification({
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
    if (question) return { label: question.asker, text: question.text };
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
  /** A dot beside the name of the source. */
  tone?: 'warning';
  /** Read after the name of the source: « Ce poste, tout est à jour ». */
  label: string;
  /** Beside « Actualiser », in the menu. */
  detail: string;
  staleSources: Snapshot['sources'];
  partialReasons: string[];
  confirmedIdle: boolean;
}

// During startup, a source may still be within its poll interval without a first success.
export function observed(source: Snapshot['sources'][number]) {
  return !!source.readAt && Number.isFinite(Date.parse(source.readAt));
}

/** How the owner calls a source, in a sentence then in the menu, and what it makes doubtful once late. */
const dated: Record<string, [name: string, short: string, doubt: string]> = {
  github: ['GitHub', 'GitHub', 'L’état des PR peut dater.'],
  linear: ['Linear', 'Linear', 'Les tickets peuvent dater.'],
  watcher: ['Le suivi des reviews', 'Reviews', 'Les reviews peuvent dater.'],
};

function late(source: Snapshot['sources'][number], reference: string) {
  const [name, short, doubt] = dated[source.name.toLowerCase()] ?? [source.name, source.name];
  if (!observed(source)) return { text: `${name} n’a pas encore répondu`, short: `${short} : aucune lecture` };
  return {
    text: `${name} ne répond plus ${since(source.readAt!, reference)}`,
    short: `${short} : ${dateLabel(source.readAt!, reference)}`,
    doubt,
  };
}

/** The line under the bar: each late source, since when, and what it makes doubtful. */
export function lateLine(board: Snapshot): string {
  return board.sources
    .filter((source) => source.stale)
    .map((source) => late(source, board.at))
    .map(({ text, doubt }) => [text + '.', doubt].filter(Boolean).join(' '))
    .join(' ');
}

/** The hour of what GitHub last said, for a state that depends on it. Only when GitHub is late. */
export function lateHour(board: Snapshot): string {
  const github = board.sources.find((source) => source.stale && source.name.toLowerCase() === 'github');
  return github && observed(github) ? ` à ${dateLabel(github.readAt!, board.at)}` : '';
}

/** What stops the owner from sending, whoever answers: the cause, and since when. */
export function obstacle(board: Snapshot, target: Target, error: Failure | null, at: string): string {
  if (error) return `${failures[error]} ${since(at, new Date().toISOString())}.`;
  if (board.paused) return 'Fleet est en pause, rien ne part.';
  if (!board.desktop) return 'Aperçu limité. Mets Fleet à jour pour répondre et lui écrire d’ici.';
  if (board.desktop.dialogue) return '';
  return board.desktop.decisions
    ? `La conversation n’est pas activée sur ${host(target)}.`
    : `Lecture seule sur ${host(target)}.`;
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
    partialReasons.push(`Première lecture non confirmée · ${unread.map((s) => s.name).join(', ')}.`);
  }
  if (staleSources.length > 0) {
    partialReasons.push(
      `Source${staleSources.length > 1 ? 's' : ''} à actualiser : ${staleSources.map((s) => s.name).join(', ')}.`,
    );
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
      label: then(`${inSentence(failures[options.error])} ${since(at, now)}`, lack?.label),
      detail: then(`relevé de ${dateLabel(at, now)}`, lack?.detail),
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
    board.desktop?.watch?.some((w) => w.state === 'running') || board.prs?.requests?.length;
  const idle = !hasAttention && !busy;
  return {
    ...told,
    kind: idle ? 'idle' : 'fresh',
    label: 'tout est à jour',
    detail: 'à jour',
    confirmedIdle: idle,
  };
}

export interface QueueCue {
  tone: 'attention' | 'warning';
  label: string;
  ariaLabel: string;
  decisions: number;
  verifications: number;
  uncertain: number;
  omitted: number;
}

export function queueCueSummary(view: PresentedBoard, pendingExtra = false): QueueCue | null {
  const decisions = view.questions.length + (pendingExtra ? 1 : 0);
  const verifications = view.verifications.length;
  const uncertain = view.verifications.filter((item) => item.kind === 'unknown').length;
  const omitted = view.omitted.total;
  if (decisions === 0 && verifications === 0 && omitted === 0) return null;

  const tone: QueueCue['tone'] = decisions > 0 ? 'attention' : 'warning';
  const parts: string[] = [];
  if (decisions > 0) {
    parts.push(decisions === 1 ? '1 décision' : `${decisions} décisions`);
  }
  if (verifications > 0) {
    if (uncertain === verifications) {
      parts.push(uncertain === 1 ? '1 effet incertain' : `${uncertain} effets incertains`);
    } else if (uncertain > 0) {
      parts.push(`${verifications} à vérifier dont ${uncertain} incertain${uncertain > 1 ? 's' : ''}`);
    } else {
      parts.push(verifications === 1 ? '1 vérification' : `${verifications} vérifications`);
    }
  }
  if (omitted > 0) {
    parts.push(`+${omitted} hors relevé`);
  }

  let label: string;
  if (parts.length === 1) {
    if (decisions > 0) label = `${parts[0]} en attente`;
    else if (verifications > 0 && uncertain === verifications) label = `${parts[0]} à vérifier`;
    else if (verifications > 0) label = `${parts[0]} en attente`;
    else label = `${omitted} besoin${omitted > 1 ? 's' : ''} hors relevé`;
  } else {
    label = parts.join(' · ');
  }

  return {
    tone,
    label,
    ariaLabel: `Aller aux priorités · ${label}`,
    decisions,
    verifications,
    uncertain,
    omitted,
  };
}

const pad = (n: number) => String(n).padStart(2, '0');

/** Every date of the app: the time on the day of the snapshot, else `dd/mm/yyyy HH:mm`. Local timezone. */
export function dateLabel(value: string | number, reference?: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return 'Date inconnue';
  const time = `${pad(date.getHours())}:${pad(date.getMinutes())}`;
  if (reference && date.toDateString() === new Date(reference).toDateString()) return time;
  const day = `${pad(date.getDate())}/${pad(date.getMonth() + 1)}/${date.getFullYear()}`;
  return `${day} ${time}${reference ? '' : ':' + pad(date.getSeconds())}`;
}

/** « depuis 08:10 », or « depuis le 16/07/2026 08:10 » when that was another day. */
function since(value: string, reference: string): string {
  const label = dateLabel(value, reference);
  return `depuis ${label.includes('/') ? 'le ' : ''}${label}`;
}

/** A chosen moment read back with its timezone, so a clock change shows before it matters. */
export function momentLabel(value: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return '';
  const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
  const offset = -date.getTimezoneOffset();
  const gap = `UTC${offset < 0 ? '-' : '+'}${pad(Math.trunc(Math.abs(offset) / 60))}:${pad(Math.abs(offset) % 60)}`;
  return `${dateLabel(value).slice(0, 16)} · ${timeZone} (${gap})`;
}

// Index by the live local weekday, even if the system timezone changes.
const weekday = new Intl.DateTimeFormat('fr-FR', { weekday: 'long', timeZone: 'UTC' });
const weekdays = Array.from({ length: 7 }, (_, day) => weekday.format(Date.UTC(2023, 0, 1 + day)));

/** The heading of one day in a list. */
export function dayLabel(value: string, reference: string): string {
  const date = new Date(value);
  if (!Number.isFinite(date.getTime())) return 'Date inconnue';
  const today = new Date(reference);
  const before = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
  if (date.toDateString() === today.toDateString()) return 'Aujourd’hui';
  if (date.toDateString() === before.toDateString()) return 'Hier';
  return `${weekdays[date.getDay()]} ${dateLabel(value, reference).slice(0, 10)}`;
}
