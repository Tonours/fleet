import type { Scope } from './desktop';
import { cachePrefix } from './dialogue';

export interface Answer {
  id: string;
  keys: string[];
  text?: string | null;
}
export interface Prompt {
  id: string;
  seen: string;
  opened: number;
  status: string;
  canReview?: boolean;
  text: string;
  asker: string;
  project?: string;
  thread: string;
  options: { key: string; label: string }[];
  recommended?: string;
  recommendedText?: string;
  mode: 'single' | 'multiple' | 'text';
  min?: number;
  max?: number;
  reason?: string;
  comparison?: string;
  answer?: { key?: string; text?: string; at: string };
  by?: string;
}
export interface Detail {
  id: string;
  state: 'open' | 'conflict';
  revision: string;
  title?: string;
  cost?: string;
  replaces?: string;
  ancestors?: string[];
  successor?: string;
  questions: Prompt[];
}
export interface Receipt {
  state: 'committed';
  operation: string;
  id: string;
  committed: string;
  recipients: { thread: string; label?: string; state: 'pending' | 'delivered' | 'unreachable' }[];
}

export type DecisionAPI = {
  decision:
    | [{ epoch: string; id: string }, Detail]
    | [{ epoch: string; operation: string }, Receipt | { state: 'absent' }];
  answer: [
    { epoch: string; id: string; revision: string; operation: string; answers: Answer[] },
    Detail | Receipt,
  ];
};

export interface Draft {
  detail: Detail;
  edits?: number[];
  step: number;
  answers: Answer[];
  previous?: { questions: Prompt[]; answers: Answer[] };
}

export const prefix = (scope: Scope) => cachePrefix(scope) + 'decision:';
export const slot = (scope: Scope, id: string) => prefix(scope) + id;
export function pendingId(scope: Scope) {
  const start = prefix(scope);
  const key = Object.keys(localStorage).find((key) => key.startsWith(start) && key.endsWith(':pending'));
  return key?.slice(start.length, -':pending'.length);
}

export function ready(q: Prompt, a: Answer) {
  const n = a.keys.length;
  if (q.mode === 'multiple') return n >= (q.min ?? 1) && n <= (q.max ?? q.options.length);
  return n === 1 || !!a.text?.trim();
}
export function display(q: Prompt, a: Answer) {
  return [...a.keys.map((k) => q.options.find((o) => o.key === k)?.label), a.text].filter(Boolean).join('\n');
}
/** What the free text of an answer is, named the same way while writing and while reviewing. */
export function nature(q: Prompt, a: Answer) {
  if (q.mode === 'text' || !q.options.length) return 'Ta réponse';
  return q.mode === 'multiple' || a.keys.length ? 'Précision' : 'Autre réponse';
}

export function recommendation(q: Prompt) {
  return q.options.find((o) => o.key === q.recommended)?.label ?? q.recommendedText;
}

export type Change = {
  id: string;
  label: string;
  before?: Prompt;
  now?: Prompt;
};

/** What the person reads of a question and what bounds its answer. */
const shown = (q: Prompt) =>
  JSON.stringify([
    ...[q.text, q.mode, q.min, q.max],
    // Two options may share a label: the advice is also which one.
    ...[q.recommended, recommendation(q)],
    q.options.map((o) => [o.key, o.label]),
  ]);

/** Pair two versions of a decision by question id, never by position or wording. */
export function compare(before: Prompt[] | undefined, now: Prompt[]): Change[] {
  const rows = now.map((q): Change => {
    const old = before?.find((x) => x.id === q.id);
    const label = q.answer
      ? 'Répondue ailleurs'
      : q.status === 'withdrawn'
        ? 'Retirée'
        : q.status !== 'open'
          ? 'Indisponible'
          : q.canReview === false
            ? 'Reprise par les agents'
            : !before
              ? 'Encore ouverte'
              : !old
                ? 'Ajoutée'
                : shown(old) === shown(q)
                  ? 'Inchangée'
                  : 'Modifiée';
    return { id: q.id, label, before: old, now: q };
  });
  const gone = (before ?? []).filter((q) => !now.some((x) => x.id === q.id));
  return [...rows, ...gone.map((q) => ({ id: q.id, label: 'Retirée', before: q }))];
}

function matches(a: Prompt, b: Prompt) {
  return (
    a.id === b.id &&
    a.seen === b.seen &&
    a.opened === b.opened &&
    a.mode === b.mode &&
    a.min === b.min &&
    a.max === b.max
  );
}

/** Every text of a kept version is a text, and every bound a number. Anything else cannot be shown. */
function legible({ questions, answers }: { questions: Prompt[]; answers: Answer[] }) {
  return questions.every((q, i) => {
    const { keys, text } = answers[i];
    return (
      [q.id, q.text, q.recommendedText ?? '', text ?? '', ...keys].every((v) => typeof v === 'string') &&
      q.options.every((o) => typeof o.key === 'string' && typeof o.label === 'string') &&
      [q.min ?? 0, q.max ?? 0].every((v) => typeof v === 'number')
    );
  });
}

/** The draft in local storage. A malformed one throws here rather than while rendering. */
function stored(scope: Scope, id: string) {
  const draft = JSON.parse(localStorage.getItem(slot(scope, id) + ':draft') ?? 'null') as Draft | null;
  if (!draft) return;
  const { detail, answers, previous } = draft;
  if (!legible({ questions: detail.questions, answers }) || (previous && !legible(previous)))
    throw Error('draft');
  return draft;
}

/** The draft kept for a decision, only to show it. An unreadable one is ignored and left in place. */
export function peek(scope: Scope, id: string, memory: Map<string, Draft>): Draft | undefined {
  try {
    return memory.get(id) ?? stored(scope, id);
  } catch {
    return;
  }
}

export function resume(scope: Scope, detail: Detail, memory: Map<string, Draft>): Draft {
  const read = (id: string) => memory.get(id) ?? stored(scope, id);
  const lineage = detail.ancestors?.length ? detail.ancestors : detail.replaces ? [detail.replaces] : [];
  const own = read(detail.id);
  const ids = new Set([...lineage, ...detail.questions.map((q) => q.id)]);
  ids.delete(detail.id);
  const drafts = [own, ...Array.from(ids, read)].filter((d): d is Draft => !!d);
  // Opening a prompt never supersedes a real edit. An explicit clear is an edit too.
  const entries = drafts.flatMap((draft) =>
    draft.detail.questions.map((q, i) => {
      const a = draft.answers[i];
      return { q, a, draft, time: draft.edits?.[i] ?? (a.keys.length || a.text ? 1 : 0) };
    }),
  );
  // Stable sort keeps the current draft first when timestamps tie.
  entries.sort((a, b) => b.time - a.time);
  const sources = detail.questions.map((q) => entries.find((entry) => matches(entry.q, q)));
  const imported = sources.some((s) => s && s.draft !== own && s.time > 0);
  const edits = sources.map((s) => s?.time ?? 0);
  if (own?.detail.revision === detail.revision && !imported) return { ...own, detail, edits };
  const answers = detail.questions.map((q, i) => sources[i]?.a ?? { id: q.id, keys: [] });
  const first = detail.questions.findIndex((q, i) => !ready(q, answers[i]));
  const old = entries.filter((entry, i) => i === entries.findIndex((e) => e.q.id === entry.q.id));
  return {
    detail,
    edits,
    step: Math.max(0, first),
    answers,
    previous: old.length ? { questions: old.map((x) => x.q), answers: old.map((x) => x.a) } : undefined,
  };
}
