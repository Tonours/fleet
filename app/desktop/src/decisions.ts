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

/** The draft kept for a decision, only to show it. An unreadable one is ignored and left in place. */
export function peek(scope: Scope, id: string, memory: Map<string, Draft>): Draft | undefined {
  const kept = memory.get(id);
  if (kept) return kept;
  try {
    const draft = JSON.parse(localStorage.getItem(slot(scope, id) + ':draft') ?? 'null') as Draft | null;
    // A malformed entry throws here rather than while rendering.
    draft?.detail.questions.forEach((q, i) => display(q, draft.answers[i]));
    return draft ?? undefined;
  } catch {
    return;
  }
}

export function resume(scope: Scope, detail: Detail, memory: Map<string, Draft>): Draft {
  const read = (id: string) =>
    memory.get(id) ??
    (JSON.parse(localStorage.getItem(slot(scope, id) + ':draft') ?? 'null') as Draft | null);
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
