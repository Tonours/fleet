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
  offline: 'Connexion interrompue',
  unavailable: 'Relevé indisponible',
  tooLarge: 'Relevé trop volumineux',
  timeout: 'Délai de connexion dépassé',
  incompatible: 'Version de Fleet incompatible',
  invalid: 'Réponse de Fleet illisible',
  refused: 'Accès refusé par Fleet',
};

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

export function verificationRecourse(target: Target): string {
  const host = target === 'local' ? 'ce poste' : target;
  return `Consulte le détail sur ${host} avec fleet control ou fleet topo (limite de 100 par liste, sans pagination).`;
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
      detail: 'Attend ton aide',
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
    breakdown.push(`${counts.blocked} agent${counts.blocked > 1 ? 's' : ''} bloqué${counts.blocked > 1 ? 's' : ''}`);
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
