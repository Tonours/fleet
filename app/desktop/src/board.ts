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

export function present(board: Snapshot) {
  const { questions, proposals, unknown, blocked, trust } = board.needsYou;
  const question = questions.items[0];
  const proposal = proposals.items[0];
  const effect = unknown.items[0];
  const attention = Object.values(board.needsYou)
    .reduce((n, page) => n + page.items.length + page.more, 0);

  function priority() {
    if (question) return { label: question.asker, text: question.text };
    if (effect) return { label: 'Résultat à vérifier', text: effect.summary };
    if (proposal) return { label: proposal.agent, text: proposal.summary };
    if (blocked.items.length) return { label: 'Agent bloqué', text: blocked.items[0].name };
    if (trust.items.length) return { label: 'Accès à vérifier', text: trust.items[0].project };
    if (attention) return { label: 'Détail incomplet', text: 'Consulte Fleet pour voir la suite.' };
    return null;
  }

  const threads = board.threads.items.map(t => ({
    ...t, date: t.noteAt ?? t.createdAt, state: Object.hasOwn(states, t.state) ? states[t.state] : t.state,
  })).sort((a, b) => b.date.localeCompare(a.date));
  return { priority: priority(), attention, threads };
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
