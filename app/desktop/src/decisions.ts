import { keySelection } from './localKeys.ts';
import type { Scope } from './desktop';
import { cachePrefix } from './dialogue.ts';
import { characters, limited, type Limit } from './writing.ts';

export interface Answer {
  id: string;
  keys: string[];
  text?: string | null;
}
export interface OptionRender {
  key: string;
  digest: string;
  /** Present only on the private response, never in the stored draft. */
  png?: string;
}
export interface Prompt {
  renders?: OptionRender[] | null;
  id: string;
  seen: string;
  opened: number;
  status: string;
  canReview?: boolean;
  text: string;
  /** Null when the daemon does not say who asks. */
  asker: string | null;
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
  waiting?: string[] | null;
  deadline?: number | null;
  replaces?: string;
  ancestors?: string[];
  successor?: string;
  questions: Prompt[];
}
/** An agent has its answer, gets it when it wakes up, or cannot be reached. */
export type Delivery = 'delivered' | 'pending' | 'unreachable';
export interface Receipt {
  state: 'committed';
  operation: string;
  id: string;
  committed: string;
  /** A thread that Fleet deleted since has no label left. */
  recipients: { thread: string; label?: string | null; state: Delivery }[];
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
  checkedRevision?: string;
  step: number;
  answers: Answer[];
  previous?: { questions: Prompt[]; answers: Answer[] };
}

type DecisionScope = Pick<Scope, 'target' | 'board'>;
export const prefix = (scope: DecisionScope) => cachePrefix(scope) + 'decision:';
export const slot = (scope: Scope, id: string) => prefix(scope) + id;
const pendingKey = keySelection((names, start) => {
  const key = names.find((key) => key.startsWith(start) && key.endsWith(':pending'));
  return key?.slice(start.length, -':pending'.length);
});
export const pendingId = (scope: DecisionScope) => pendingKey(prefix(scope));
const draftKeys = keySelection((names, start) =>
  names.filter((key) => key.startsWith(start) && key.endsWith(':draft')).map((key) => key.slice(start.length, -':draft'.length)),
);

const edited = (d?: Draft) => !!d?.answers.some((a) => a.keys.length || a.text?.trim());

/** What the owner wrote or chose there, if anything is left of it. */
export function draftOf(scope: Scope, id: string, memory: Map<string, Draft>) {
  const draft = peek(scope, id, memory);
  return edited(draft) ? draft : undefined;
}

export function hasDecisionDraft(scope: Scope, memory: Map<string, Draft>) {
  return [...memory.values()].some(edited) || draftKeys(prefix(scope)).some((id) => edited(peek(scope, id, memory)));
}

type Written = { detail: Pick<Detail, 'questions'>; answers: Answer[] };
/** An answer as its agent reads it: each choice on a line of its own, then what was written. */
const told = (q: Prompt, { keys, text }: Answer) =>
  [...keys.map((k) => `[${k}] ${q.options.find((o) => o.key === k)?.label}`), ...(text?.trim() ? [text] : [])].join('\n');

/**
 * Where an answer stands to its limits. The daemon takes 4,096 characters in an answer, with its choices, and 7,800
 * units of UTF-16 in all that an agent gets at once: `add_line`, in its `decisions.rs`. The next character can take two
 * of these units, so that no number tells how many are left.
 */
export function limitOf({ detail: { questions }, answers }: Written, step: number): Limit {
  const answer = told(questions[step], answers[step]);
  if (!answer) return { past: '' };
  const { thread } = questions[step];
  const lines = answers.map((a, i) => (questions[i].thread === thread ? `${a.id}: ${told(questions[i], a)}\n` : ''));
  const sent = 'Fleet: owner answers. Read each question with fleet context --question <id>.\n' + lines.join('');
  const own = limited(answer, { characters: 4096 });
  const left = 7800 - sent.length;
  const cut = Math.max(0, left + answer.length);
  /** Two units can be one character, which then fits by half. */
  const past = answer.slice(answer.codePointAt(cut - 1)! > 0xffff ? cut - 1 : cut);
  if (past.length > own.past.length) {
    /** The others can be too long without it: what has to go is counted from its end, then from theirs. */
    const all = lines.filter((_, i) => i !== step).join('') + answer;
    return { past, says: `${characters(Array.from(all.slice(left)).length)} de trop avec tes autres réponses` };
  }
  if (own.past || (own.says ? left >= 2 * (4096 - Array.from(answer).length) : left > 0.06 * 7800)) return own;
  return { past, says: 'Bientôt trop long avec tes autres réponses' };
}
/** Whether an answer lets the owner go on: it fits after the ones before it. One that comes later is shortened there. */
export function ready({ detail, answers }: Written, step: number) {
  if (limitOf({ detail, answers: answers.slice(0, step + 1) }, step).past) return false;
  const q = detail.questions[step];
  const { keys, text } = answers[step];
  if (q.mode === 'multiple') return keys.length >= (q.min ?? 1) && keys.length <= (q.max ?? q.options.length);
  return keys.length === 1 || !!text?.trim();
}
/** The first answer that keeps them all from leaving, or -1. */
export const unready = (draft: Written) => draft.answers.findIndex((_, i) => !ready(draft, i) || !!limitOf(draft, i).past);
export function display(q: Prompt, a: Answer) {
  return [...a.keys.map((k) => q.options.find((o) => o.key === k)?.label), a.text].filter(Boolean).join('\n');
}
/** The lines of a choice as they were written, from the first one that says something. */
export const linesOf = (label: string) => label.replace(/^\s*\n/, '').trimEnd().split('\n');
/** The owner's words once sent: the title of each choice, then what was written. */
export function spoken(q: Prompt, a: Answer) {
  const titles = a.keys.map((k) => linesOf(q.options.find((o) => o.key === k)?.label ?? '')[0]);
  return [...titles, a.text?.trim()].filter(Boolean).join('\n');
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
                : shown(old) === shown(q) && compatibleImages(old, q)
                  ? 'Inchangée'
                  : 'Modifiée';
    return { id: q.id, label, before: old, now: q };
  });
  const gone = (before ?? []).filter((q) => !now.some((x) => x.id === q.id));
  return [...rows, ...gone.map((q) => ({ id: q.id, label: 'Retirée', before: q }))];
}

function renderVersion(q: Prompt) {
  return JSON.stringify(
    q.renders?.map((r) => [r.key, r.digest]).sort(([a], [b]) => a.localeCompare(b)) ?? [],
  );
}

// A conflict or a question reopened on its own may omit the pair entirely.
export function compatibleImages(a: Prompt, b: Prompt) {
  return !b.renders || renderVersion(a) === renderVersion(b);
}

function matches(a: Prompt, b: Prompt) {
  return (
    a.id === b.id &&
    compatibleImages(a, b) &&
    a.seen === b.seen &&
    a.opened === b.opened &&
    a.mode === b.mode &&
    a.min === b.min &&
    a.max === b.max
  );
}

/** Every text of a kept version is a text, every key list an array of strings, and every answer matches its question. */
function legible(part: { questions?: unknown; answers?: unknown }) {
  const { questions, answers } = part;
  if (!Array.isArray(questions) || !Array.isArray(answers) || answers.length !== questions.length)
    return false;
  return questions.every((q, i) => {
    const a = answers[i];
    if (!q || typeof q !== 'object' || !a || typeof a !== 'object') return false;
    const { keys, text, id } = a as Answer;
    const prompt = q as Prompt;
    if (!Array.isArray(keys) || !Array.isArray(prompt.options)) return false;
    return (
      id === prompt.id &&
      (prompt.renders == null ||
        (Array.isArray(prompt.renders) &&
          prompt.renders.every((r) => r && typeof r.key === 'string' && typeof r.digest === 'string'))) &&
      [prompt.id, prompt.text, prompt.recommendedText ?? '', text ?? '', ...keys].every(
        (v) => typeof v === 'string',
      ) &&
      prompt.options.every(
        (o) => !!o && typeof o === 'object' && typeof o.key === 'string' && typeof o.label === 'string',
      ) &&
      [prompt.min ?? 0, prompt.max ?? 0].every((v) => typeof v === 'number')
    );
  });
}

/** The draft in local storage. A malformed one throws here rather than while rendering. */
function stored(scope: Scope, id: string) {
  const draft = JSON.parse(localStorage.getItem(slot(scope, id) + ':draft') ?? 'null') as Draft | null;
  if (!draft) return;
  if (typeof draft !== 'object' || !draft.detail || typeof draft.detail !== 'object') throw Error('draft');
  const { detail, answers, previous, step } = draft;
  if (!legible({ questions: detail.questions, answers })) throw Error('draft');
  if (typeof step !== 'number' || !Number.isInteger(step) || step < 0 || step > detail.questions.length)
    throw Error('draft');
  if (previous && (typeof previous !== 'object' || !legible(previous))) throw Error('draft');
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

export function predecessors(detail?: Detail): string[] {
  if (Array.isArray(detail?.ancestors) && detail.ancestors.length)
    return detail.ancestors.filter(id => typeof id === 'string');
  return typeof detail?.replaces === 'string' ? [detail.replaces] : [];
}

export function resume(scope: Scope, detail: Detail, memory: Map<string, Draft>): Draft {
  const read = (id: string) => memory.get(id) ?? stored(scope, id);
  const lineage = predecessors(detail);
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
  // Waiting threads and deadlines change the send guard, not the answer being edited.
  const content = (d: Detail) => JSON.stringify([d.id, d.title, d.cost, d.questions],
    (key, value) => key === 'png' ? undefined : value);
  if (own && !imported && (own.detail.revision === detail.revision || content(own.detail) === content(detail))) {
    const checkedRevision = own.checkedRevision === own.detail.revision ? detail.revision : own.checkedRevision;
    return { ...own, detail, edits, checkedRevision };
  }
  const answers = detail.questions.map((q, i) => sources[i]?.a ?? { id: q.id, keys: [] });
  const first = unready({ detail, answers });
  const old = entries.filter((entry, i) => i === entries.findIndex((e) => e.q.id === entry.q.id));
  return {
    detail,
    edits,
    step: Math.max(0, first),
    answers,
    previous: old.length ? { questions: old.map((x) => x.q), answers: old.map((x) => x.a) } : undefined,
  };
}
