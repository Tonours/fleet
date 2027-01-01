import type { ObservedAgent } from './agents';
import type { Reading } from './desktop';
import type { DecidedItem } from './dialogue';
import { isWhole, patchLines, type ChangedFile, type Line, type Same } from './pull.ts';
import { inOneLine, questionAlone } from './question.ts';
import { fullField, letter, limited, toSend, type ChatReference, type Writing } from './writing.ts';

/** Why the Chief has a message about an agent that works no more. */
export const agentFinished = 'Son agent a fini.';

/** What the owner reads of a question: what it asks, else its start. */
const asked = (question: string) => `« ${inOneLine(questionAlone(question)?.question ?? question)} »`;
const answered = (answer: string) => `, répondu pour moi : « ${answer} »`;

/**
 * The owner takes back a decision that was made for them. The agent that asked hears it while it can be written
 * to, else the Chief does: they get the question and its answer whole. The first words are written, the owner
 * goes on.
 */
export function takeBack(
  { id, thread, asker, question, answer }: DecidedItem,
  agents: readonly ObservedAgent[],
  { agentDialogue, agentSend }: Reading['desktop'],
  origin?: Reading,
): { agent?: ObservedAgent; reference: ChatReference } {
  const reference = {
    label: asked(question),
    /** One word for the id, whatever characters a question id holds. */
    canonical: `question:${encodeURI(id)} « ${inOneLine(question, Infinity)} »${answered(inOneLine(answer, Infinity))}`,
    text: 'Finalement, ',
    unfinished: true,
  };
  let matching = thread ? agents.filter((one) => one.thread?.member === thread) : [];
  if (thread && origin) {
    const originMembers = origin.desktop.missions.flatMap((mission) =>
      mission.members
        .filter((member) => member.id === thread)
        .map((member) => ({
          missionId: mission.id,
          memberId: member.id,
          generation: member.generation,
          project: member.project,
          slug: member.slug,
        })),
    );
    const narrowed =
      originMembers.length > 1 && asker
        ? originMembers.filter((m) => m.slug === asker || `${m.project}/${m.slug}` === asker)
        : originMembers;
    if (narrowed.length > 1) return { reference: { ...reference, note: 'Son agent n’est pas joignable d’ici.' } };
    if (narrowed.length === 0) return { reference: { ...reference, note: 'Son agent n’est plus joignable.' } };
    const [orig] = narrowed;
    matching = matching.filter((one) =>
      one.exactRef
        ? one.exactRef.missionId === orig.missionId &&
          one.exactRef.memberId === orig.memberId &&
          one.exactRef.generation === orig.generation
        : one.thread?.mission === orig.missionId && one.thread.member === orig.memberId,
    );
  }
  if (matching.length > 1) return { reference: { ...reference, note: 'Son agent n’est pas joignable d’ici.' } };
  const agent = matching[0];
  if (agent?.finished) return { reference: { ...reference, note: agentFinished } };
  if (agent?.hears && agent.exactRef?.privateRoot && agentDialogue && agentSend) return { agent, reference };
  return { reference: { ...reference, note: agent ? 'Son agent n’est pas joignable d’ici.' : 'Son agent n’est plus joignable.' } };
}

/**
 * The same for the owner, once it has left: the question is told as over the field, and its answer is cut too. The end
 * of either can have given way to the words of the owner.
 */
export const inShort = (subject: string) =>
  subject.replace(
    /^« (?:(.*?) », répondu pour moi : « (.*?)(?: »)?|(.*…))$/,
    (_, question: string, answer: string, cut?: string) => (cut ? asked(cut) : asked(question) + answered(inOneLine(answer))),
  );

/** The first words of a reference are for who gets the message: what the owner reads comes after them. */
export const sentSubject = (reference: string) =>
  inShort(reference.replace(/^(?:question|check|thread|order):\S+ /, '').replace(/^(?:pr|review):/, 'la PR '));

/** The width of the picture where a correction point was put. */
export type PictureWidth = 'desk' | 'phone';

/** A point on a picture of the result, kept as shares (0..1) of the full picture width and height. */
export interface Point {
  /** Picture form when known (`'desk'` or `'phone'`), omitted when ambiguous. */
  width?: PictureWidth;
  /** Stable key of the proof scenario. */
  scenario: string;
  /** Title of the scenario, when known. */
  title?: string;
  /** Share of full picture width and height, each in [0, 1]. */
  at: readonly [number, number];
  /** SHA-256 digest of the picture when the point was placed. */
  digest?: string;
}

interface BaseCorrection {
  id: string;
  /** Given once: it stays while the others leave. */
  n: number;
  /** The commit where it was seen last. */
  head: string;
  /** The same, once it has left. */
  sent?: string;
}

/** What the owner asks to change on a line of a pull request. */
export interface LineCorrection extends BaseCorrection {
  file: string;
  line: Line;
  /** The code over it and under it. */
  near: readonly [string | null, string | null];
}

/** What the owner asks to change at a point of a result picture. */
export interface PointCorrection extends BaseCorrection {
  point: Point;
}

/** What the owner asks to change on a line or on a picture of a pull request. */
export type Correction = LineCorrection | PointCorrection;

/** Whether a correction sits on a picture rather than on a line of code. */
export const isPoint = (one: Correction): one is PointCorrection => 'point' in one;

/** Where a point is on its picture, in plain French. */
export function pointLabel({ width, title, at: [x, y] }: Point) {
  const form = width === 'phone' ? ' téléphone' : width === 'desk' ? ' ordinateur' : '';
  const where = `${Math.round(x * 100)} %, ${Math.round(y * 100)} %`;
  return `image${form}${title ? `, ${title}` : ''} (${where})`;
}

/** The corrections of a pull request that this device keeps. The words are apart: a letter changes no line. */
export interface Corrections {
  items: readonly Correction[];
  words: Readonly<Record<string, string>>;
  leaving?: Leaving;
}

/** The corrections that a message has on its way. */
export interface Leaving {
  operation: string;
  /** The agent that it goes to. */
  to: string;
  ids: readonly string[];
  /** The words that left for each id, when recorded. */
  words?: Readonly<Record<string, string>>;
  /** What it says of them, over the word of the owner. */
  told: string;
  /** The commit that was read when it left. */
  head: string;
}

/** The most that one of them holds. */
export const mostCharacters = 1024;

/** A line has one number in the file after the change, or the one that it had before when it left. */
const side = ({ now }: Line) => (now === undefined ? 'was' : 'now');
export const numberOf = (line: Line) => line[side(line)] ?? 0;

/** Whether a correction can be on it: what git says around the lines is no line of the file. */
export const isLine = (line: Line | Same): line is Line => 'text' in line && (line.now ?? line.was) !== undefined;

/** The code over a line and under it, in the same version of the file, as far as the change shows it. */
export function nearOf(lines: readonly (Line | Same)[], index: number): LineCorrection['near'] {
  const line = lines[index];
  const next = (step: 1 | -1) => {
    for (let at = index + step; isLine(line) && lines[at]; at += step) {
      const one = lines[at];
      if ('same' in one) return null;
      if (one[side(line)] !== undefined) return one.text;
    }
    return null;
  };
  return [next(-1), next(1)];
}

const alike = (one: string | null, other: string | null) => one?.trim() === other?.trim();
/** Whether some code says enough to be known alone: a brace is everywhere. */
const says = (code: string) => code.replace(/[^\p{L}\p{N}]/gu, '').length > 5;

/** Where the code of a corrected line is in other changes, and how much of what was around it is still there. */
const likely = (lines: readonly (Line | Same)[], { line, near }: LineCorrection) =>
  lines.flatMap((one, index) => {
    if (!isLine(one) || side(one) !== side(line) || !alike(one.text, line.text)) return [];
    const now = nearOf(lines, index);
    const away = Math.abs(numberOf(one) - numberOf(line));
    const still = !away && near.every((code, i) => alike(code, now[i]));
    return [{ index, near: near.filter((code, i) => code !== null && alike(code, now[i])).length, away, still }];
  });

/**
 * Where a corrected line is in other changes of its file: by its code, then by what is around it, then by its number.
 * What is everywhere, as a brace, is only known by what is around it.
 */
export function foundAt(lines: readonly (Line | Same)[], one: LineCorrection) {
  const [first, second] = likely(lines, one).sort((a, b) => b.near - a.near || a.away - b.away);
  if (!first) return;
  return first.near || first.still || (says(one.line.text) && !second) ? first.index : undefined;
}

/** Those whose line is in these files, with that line as it is there. */
export function placed(items: readonly Correction[], files: readonly ChangedFile[]) {
  const found = new Map<string, Pick<LineCorrection, 'line' | 'near'>>();
  for (const one of items) {
    if (isPoint(one)) continue;
    const lines = patchLines(files.find(({ path }) => path === one.file)?.patch ?? '');
    const at = foundAt(lines, one);
    if (at !== undefined) found.set(one.id, { line: lines[at] as Line, near: nearOf(lines, at) });
  }
  return found;
}

/** Those that wait follow their lines to this commit. One that has left stays as its agent has it. */
export function followed(state: Corrections, found: ReturnType<typeof placed>, head: string): Corrections {
  const goes = (one: Correction) => !isPoint(one) && !one.sent && one.head !== head && found.has(one.id);
  return state.items.some(goes)
    ? { ...state, items: state.items.map((one) => (goes(one) ? { ...one, ...found.get(one.id), head } : one)) }
    : state;
}

/** What stands now where a line was: beside one of its neighbours, when that one says enough to be known. */
function instead(lines: readonly (Line | Same)[], { line, near }: LineCorrection) {
  if (side(line) === 'was') return;
  const file = lines.flatMap((one, index) => (isLine(one) && side(one) === 'was' ? [] : [{ one, index }]));
  for (const [i, step] of [[0, 1], [1, -1]] as const) {
    const beside = near[i];
    if (!beside || !says(beside)) continue;
    const [there] = file
      .flatMap(({ one }, at) => (isLine(one) && alike(one.text, beside) ? [{ at: at + step, away: Math.abs(numberOf(one) + step - numberOf(line)) }] : []))
      .sort((one, other) => one.away - other.away);
    const now = there && file[there.at];
    if (now && isLine(now.one)) return alike(now.one.text, near[1 - i]) ? undefined : now.index;
  }
}

/**
 * What a commit made of a line that was corrected: it is as it was, something stands in its place, or it is gone. What
 * nothing proves is not known.
 */
export function became(one: LineCorrection, file: ChangedFile | undefined, whole: boolean): { state: 'same' | 'changed'; number: number; index: number } | { state: 'gone' | 'unknown' } {
  const lines = patchLines(file?.patch ?? '');
  const is = (state: 'same' | 'changed', index: number) => ({ state, number: numberOf(lines[index] as Line), index });
  const found = foundAt(lines, one);
  if (found !== undefined) return is('same', found);
  /** A line that the change left alone shows no more once nothing changes around it. */
  const deleted =
    one.line.sign === ' ' &&
    lines.some((line, index) => {
      if (!isLine(line) || line.sign !== '-' || !alike(line.text, one.line.text)) return false;
      const now = nearOf(lines, index);
      const matched = one.near.some(
        (code, i) => code !== null && alike(code, now[i]) && (says(code) || one.near.every((c, j) => c !== null && alike(c, now[j]))),
      );
      return matched || (one.line.was !== undefined && line.was === one.line.was);
    });
  const alone = one.line.sign === ' ' && !deleted;
  const read = file ? isWhole(file) : whole;
  if (!read || alone || likely(lines, one).length) return { state: 'unknown' };
  const now = instead(lines, one);
  return now === undefined ? { state: 'gone' } : is('changed', now);
}

/**
 * Whether a correction shows on this version: it waits, or it has left since. One can leave from a version that is still
 * read once another commit is there.
 */
export const shows = ({ sent, head: seen }: Correction, head: string) => !sent || sent === head || seen === head;

/** The number of the next one: over all those that show on the version that is read. */
export const nextNumber = (items: readonly Correction[], head: string) =>
  Math.max(0, ...items.filter((one) => shows(one, head)).map(({ n }) => n)) + 1;

/**
 * The words of a correction, and its line with them when this device had let it go: it takes its number again, unless
 * another one has it since.
 */
export function written(state: Corrections, one: Correction, words: string): Corrections {
  const { items, leaving } = state;
  const existing = items.find(({ id }) => id === one.id);
  const others = items.filter((other) => shows(other, one.head));
  const back = others.some(({ n }) => n === one.n) ? { ...one, n: nextNumber(items, one.head) } : one;
  const changed = words.trim() !== (state.words[one.id] ?? '').trim();
  const nextItems = !existing
    ? [...items, back].sort((a, b) => a.n - b.n)
    : existing.sent && changed
      ? items.map((item) => {
          if (item.id !== one.id) return item;
          const { sent: _, ...unsent } = item;
          return unsent;
        })
      : items;
  const nextLeaving =
    leaving?.ids.includes(one.id) && leaving.words?.[one.id] === undefined
      ? { ...leaving, words: { ...leaving.words, [one.id]: state.words[one.id] ?? '' } }
      : leaving;
  return {
    ...state,
    ...(nextLeaving && { leaving: nextLeaving }),
    items: nextItems,
    words: { ...state.words, [one.id]: words },
  };
}

const wordsOf = (items: readonly Correction[], words: Corrections['words']) =>
  Object.fromEntries(items.flatMap(({ id }) => (words[id] === undefined ? [] : [[id, words[id]]])));

/** One correction goes, and the others keep their numbers. */
export function withdrawn(state: Corrections, id: string): Corrections {
  const items = state.items.filter((one) => one.id !== id);
  return { ...state, items, words: wordsOf(items, state.words) };
}

const waiting = ({ items, words }: Corrections) => items.filter(({ id, sent }) => !sent && words[id]?.trim());
/** Those that wait for the owner to send them. */
export const unsentOf = (state: Corrections) => waiting(state).filter(({ id }) => !state.leaving?.ids.includes(id));
/** How many their agent has not got yet: the ones on their way are among them. */
export const leftToSend = (state: Corrections) => waiting(state).length;

/** They have left. Those of a version before go: what became of them was told. */
export function handed(state: Corrections): Corrections {
  const { items, words, leaving } = state;
  if (!leaving) return state;
  const { ids, head, words: left } = leaving;
  const sent = (id: string) => ids.includes(id) && (left?.[id] === undefined || left[id].trim() === (words[id] ?? '').trim());
  const stay = items.map((one) => (sent(one.id) ? { ...one, sent: head } : one)).filter(({ sent }) => !sent || sent === head);
  return { items: stay, words: wordsOf(stay, words) };
}

const holds = (one: unknown, kinds: Record<string, string>) =>
  !!one && typeof one === 'object' && Object.entries(kinds).every(([key, kind]) => typeof Reflect.get(one, key) === kind);
const isShare = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value) && value >= 0 && value <= 1;
const isLineCorrection = (one: unknown): one is LineCorrection =>
  holds(one, { id: 'string', n: 'number', file: 'string', line: 'object', near: 'object', head: 'string' }) &&
  holds(Reflect.get(one as object, 'line'), { text: 'string' }) &&
  Array.isArray(Reflect.get(one as object, 'near'));
const isPointCorrection = (one: unknown): one is PointCorrection => {
  if (!holds(one, { id: 'string', n: 'number', point: 'object', head: 'string' })) return false;
  const point = Reflect.get(one as object, 'point') as Record<string, unknown> | null;
  if (!point || typeof point.scenario !== 'string') return false;
  if (point.width !== undefined && point.width !== 'desk' && point.width !== 'phone') return false;
  if (point.title !== undefined && typeof point.title !== 'string') return false;
  if (point.digest !== undefined && typeof point.digest !== 'string') return false;
  return Array.isArray(point.at) && point.at.length === 2 && isShare(point.at[0]) && isShare(point.at[1]);
};
const isCorrection = (one: unknown): one is Correction => isLineCorrection(one) || isPointCorrection(one);

/** What this device kept, without the boxes where nothing was written. */
export function readCorrections(text: string | null): Corrections {
  let state: unknown;
  try {
    state = JSON.parse(text ?? 'null');
  } catch {
    state = null;
  }
  if (!holds(state, { items: 'object', words: 'object' })) return { items: [], words: {} };
  const { items: all, words, leaving } = state as { items: unknown; words: Record<string, unknown>; leaving?: Corrections['leaving'] };
  const items = (Array.isArray(all) ? all : []).filter(isCorrection).filter(({ id }) => {
    const said = words?.[id];
    return typeof said === 'string' && said.trim();
  });
  const leftWords =
    leaving?.words && typeof leaving.words === 'object'
      ? Object.fromEntries(Object.entries(leaving.words).filter((entry): entry is [string, string] => typeof entry[1] === 'string'))
      : undefined;
  return {
    items,
    words: wordsOf(items, words as Corrections['words']),
    ...(holds(leaving, { operation: 'string', to: 'string', told: 'string', head: 'string' }) &&
      Array.isArray(leaving?.ids) && {
        leaving: leftWords ? { ...leaving, words: leftWords } : { operation: leaving.operation, to: leaving.to, ids: leaving.ids, told: leaving.told, head: leaving.head },
      }),
  };
}

/** Code in the text of a message: what it holds never closes it. */
function quoted(code: string) {
  const all = Array.from(code.trim());
  const text = all.length > 200 ? all.slice(0, 200).join('') + '…' : all.join('');
  if (!text) return '';
  const fence = '`'.repeat(Math.max(0, ...(text.match(/`+/g) ?? []).map(({ length }) => length)) + 1);
  return fence.length > 1 ? `${fence} ${text} ${fence}` : fence + text + fence;
}

const commit = (head: string) => 'au commit ' + head.slice(0, 7);

/** What a message says of these corrections, on the version that is read. `whole` is with the code of their lines. */
export function told(items: readonly Correction[], words: Corrections['words'], pull: number, head: string, whole = true) {
  const says = items.map((one) => {
    const { id, n, head: seen } = one;
    const text = (words[id] ?? '').trim().split(/\r?\n/).map((said) => said && '   ' + said);
    if (isPoint(one)) {
      const start = [`${n}. ${pointLabel(one.point)}`, seen !== head && `(${commit(seen)})`].filter(Boolean).join(' ');
      return [start, ...text].join('\n');
    }
    const { file, line } = one;
    const where = [line.now === undefined && 'ligne retirée', seen !== head && commit(seen)].filter(Boolean).join(', ');
    const start = [`${n}. ${file}:${numberOf(line)}`, where && `(${where})`, whole && quoted(line.text)].filter(Boolean).join(' ');
    return [start, ...text].join('\n');
  });
  return [`Correction${items.length > 1 ? 's' : ''} sur la PR ${pull}, ${commit(head)} :`, ...says].join('\n\n');
}

/**
 * The message that takes all those that wait, with the word of the owner under them. When there is no room for the code of
 * their lines they go without it. Null when it is too long all the same.
 */
export function letterBack(state: Corrections, writing: Writing, pull: number, head: string) {
  const items = unsentOf(state);
  if (items.some(({ id }) => limited(state.words[id], { characters: mostCharacters }).past)) return null;
  const word = toSend(writing).trim() ? fullField(writing) : '';
  const about = word ? writing.proposals.at(-1) : undefined;
  for (const whole of [true, false]) {
    const says = told(items, state.words, pull, head, whole);
    const body = letter(about, says, word);
    if (body !== null) return { body, told: says, ids: items.map(({ id }) => id), word: !!word };
  }
  return null;
}
