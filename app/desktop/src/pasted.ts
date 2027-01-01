import { characters, type Limit } from './writing.ts';

/** A long text pasted into a field, attached as a chip above the words until sent or unfolded. */
export interface Paste {
  id: string;
  text: string;
}

/** What the owner prepares while a message is in flight, kept under a single `:next:draft` key. */
export type NextDraft = string | { words: string; pastes: readonly Paste[] };

export const FOLD_LINES = 25;
export const FOLD_CHARACTERS = 1500;

const figures = new Intl.NumberFormat('fr-FR');
const encoder = new TextEncoder();

export const normalizePaste = (raw: string) => raw.replace(/\r\n?/g, '\n');

/** Counts lines without letting a single trailing newline add an empty line. */
export function lineCount(text: string) {
  if (!text) return 0;
  const trimmed = text.endsWith('\n') ? text.slice(0, -1) : text;
  return trimmed ? trimmed.split('\n').length : 1;
}

export function shouldFold(raw: string) {
  const text = normalizePaste(raw);
  return lineCount(text) >= FOLD_LINES || (text.length >= FOLD_CHARACTERS && Array.from(text).length >= FOLD_CHARACTERS);
}

/** How long a folded paste is: its lines, or its characters when it is one long line. */
export function pasteLabel(text: string) {
  const lines = lineCount(text);
  return lines >= 2 ? `${figures.format(lines)} lignes` : characters(Array.from(text).length);
}

/** Whether `caret` sits inside an unclosed fenced code block (` ``` ` or `~~~`). */
export function inOpenFence(text: string, caret: number) {
  const before = text.slice(0, caret).split('\n');
  before.pop();
  let open: { char: string; len: number } | null = null;
  for (const line of before) {
    if (!open) {
      const m = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
      if (m && (m[1][0] !== '`' || !m[2].includes('`'))) open = { char: m[1][0], len: m[1].length };
    } else {
      const close = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
      if (close && close[1][0] === open.char && close[1].length >= open.len) open = null;
    }
  }
  return open !== null;
}

export const isPaste = (one: unknown): one is Paste =>
  !!one && typeof one === 'object' && typeof Reflect.get(one, 'id') === 'string' && typeof Reflect.get(one, 'text') === 'string';

const clean = ({ id, text }: Paste): Paste => ({ id, text });

/** Reads stored pastes, ignoring any legacy `at` offset and malformed entries. */
export function parsePastes(raw: string | null): Paste[] {
  if (!raw) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(isPaste).map(clean) : [];
  } catch {
    return [];
  }
}

/** Builds the outgoing message: words first, then each chip in paste order separated by a blank line. */
export const assemble = (words: string, pastes: readonly Paste[] = []): string =>
  [words, ...pastes.map((p) => p.text)].filter(Boolean).join('\n\n');

/** Joins two drafts (words + chips) in order without adding a leading blank line. */
export const joinPastes = (a: string, ap: readonly Paste[], b: string, bp: readonly Paste[]) => ({
  words: [a, b].filter(Boolean).join('\n\n'),
  pastes: [...ap, ...bp],
});

/** Reads a `:next:draft` value (plain string from older windows or `{ words, pastes }`). */
export function readNextDraft(raw: NextDraft | null): { words: string; pastes: Paste[] } {
  if (!raw) return { words: '', pastes: [] };
  if (typeof raw === 'string') return { words: raw, pastes: [] };
  if (typeof raw !== 'object') return { words: '', pastes: [] };
  return {
    words: typeof raw.words === 'string' ? raw.words : '',
    pastes: Array.isArray(raw.pastes) ? raw.pastes.filter(isPaste).map(clean) : [],
  };
}

/** Encodes a `:next:draft` value under one key, keeping plain strings when no chip is attached. */
export const writeNextDraft = (words: string, pastes: readonly Paste[]): NextDraft | null =>
  pastes.length ? { words, pastes: pastes.map(clean) } : words || null;

/** Maps a full-message byte limit back to plain words and attached chips, keeping the exact limit sentence. */
export function pastedLimit(
  words: string,
  pastes: readonly Paste[],
  full: Limit,
  budgetBytes: number,
): { limit: Limit; over: ReadonlySet<string> } {
  const over = new Set<string>();
  if (!pastes.length || !full.past) return { limit: full, over };
  const { read, written } = encoder.encodeInto(words, new Uint8Array(Math.max(0, budgetBytes)));
  const overflow = read < words.length;
  let used = overflow ? budgetBytes + 1 : written;
  for (const paste of pastes) {
    if (used > 0) used += 2;
    used += encoder.encode(paste.text).length;
    if (used > budgetBytes) over.add(paste.id);
  }
  return { limit: { past: full.past, says: full.says, from: overflow ? read : words.length }, over };
}
