/** The one question of a text, between what stands before and after it. The three give the text back. */
export interface Alone {
  before: string;
  question: string;
  after: string;
}

const longest = 200;
/** From this length, a line without a sign at its end was cut to wrap: its sentence goes on. */
const wrapped = 60;

/** The first line of an item, a quote, a heading or a row. */
const item = /^\s*(?:[-*+•–—>|#]+|[*_]*(?:\(?(?:\d{1,3}|[a-z])[.)]|option\s+\w+\s*[:.)])[*_]*)\s/i;
const indented = /^(?: {2}|\t)/;
const lowercase = /^\s*\p{Ll}/u;
const shortForm = /(?:^|[^\p{L}])(?:\p{L}|[Cc]f|ex|vs|art|fig|Dr|Mrs?|Ms|MM|St)\.$/u;
/** The end of a sentence, with the quotes and the marks it closes, or the end of a line. */
const ends = /[.!?…]{1,3}(?:[^\S\n]?»|["”’)\]*_])*(?=\s|$)|\n/g;

/** The same text, at the same length, where code and links no longer read as sentences. */
function prose(text: string) {
  let fence = '';
  return text
    .split('\n')
    .map((line) => {
      const mark = /^\s*(`{3,}(?!.*`)|~{3,})/.exec(line)?.[1];
      const code = fence || mark;
      if (mark) fence = !fence ? mark : mark.startsWith(fence) ? '' : fence;
      if (code) return ' '.repeat(line.length);
      return line.replace(/`[^`]+`|\[[^\]]*\]\([^)\s]*\)/g, (part) => part[0] + 'x'.repeat(part.length - 1));
    })
    .join('\n');
}

/** Whether a sentence goes on in the next line, given what it has on its own line. */
function wraps(sentence: string, own: number, next: string) {
  if (!sentence || !next.trim() || item.test(next + ' ')) return false;
  return lowercase.test(next) || (own >= wrapped && !/[:;]$/.test(sentence));
}

/** Whether a sentence goes on after a sign: « On garde ? » in the middle of it, or `cf. Annexe B`. */
function continues(sentence: string, sign: string, next: string) {
  if (!next.trim() || /^[.!…]*\?[.!?…]*$/.test(sign)) return false;
  return lowercase.test(next) || (sign === '.' && shortForm.test(sentence));
}

/**
 * The question a text can be told by: its only sentence that ends with « ? », 200 characters at
 * most and not an item of a list. A longer one is told by what follows its last colon. Null when
 * nobody could say which sentence is the question.
 */
export function questionAlone(text: string): Alone | null {
  const plain = prose(text);
  const asked: { from: number; to: number }[] = [];
  let start = 0;
  let line = 0;
  for (const { 0: sign, index } of plain.matchAll(ends)) {
    const end = index + sign.length;
    const [next] = plain.slice(end).split('\n', 1);
    const newline = sign === '\n';
    const goesOn = newline
      ? wraps(plain.slice(start, index).trim(), index - line, next)
      : continues(plain.slice(start, end), sign, next);
    if (newline) line = end;
    if (goesOn) continue;
    if (sign.includes('?')) asked.push({ from: start + plain.slice(start).search(/\S/), to: end });
    start = end;
  }
  if (asked.length !== 1) return null;
  const [{ from: first, to }] = asked;
  const from = to - first > longest ? first + (/^.*:\s+/s.exec(plain.slice(first, to))?.[0].length ?? 0) : first;
  const top = text.lastIndexOf('\n', from) + 1;
  const own = text.slice(top);
  if (to - from > longest || item.test(own) || (top > 0 && indented.test(own))) return null;
  return { before: text.slice(0, from), question: text.slice(from, to), after: text.slice(to) };
}

/** A text told inside a sentence: on one line, and cut after a word past `most` characters, those of a question alone. */
export function inOneLine(text: string, most = longest) {
  const line = text.trim().replace(/\s+/g, ' ');
  const signs = Array.from(line);
  if (signs.length <= most) return line;
  const cut = signs.slice(0, most - 1).join('');
  const end = signs[most - 1] === ' ' ? cut.length : cut.lastIndexOf(' ');
  return (end > 0 ? cut.slice(0, end) : cut) + '…';
}

interface Span {
  from: number;
  to: number;
}

const wordsOf = (text: string) => Array.from(text.matchAll(/\S+/g), ({ 0: word, index }) => ({ word, from: index, to: index + word.length }));

/**
 * What one version of a text says differently from another, in whole words: the ones that it had, then the ones that it
 * has. When words only came or went, one that both have goes with them. Null when they say the same.
 */
export function changed(before: string, now: string): { was: Span; is: Span } | null {
  const [had, has] = [wordsOf(before), wordsOf(now)];
  const shared = Math.min(had.length, has.length);
  let first = 0;
  while (first < shared && had[first].word === has[first].word) first++;
  if (first === had.length && first === has.length) return null;
  let last = 0;
  while (last < shared - first && had.at(-1 - last)!.word === has.at(-1 - last)!.word) last++;
  if (first + last === shared && first) first--;
  else if (first + last === shared && last) last--;
  const span = (words: typeof had): Span => {
    const said = words.slice(first, words.length - last);
    return { from: said[0]?.from ?? 0, to: said.at(-1)?.to ?? 0 };
  };
  return { was: span(had), is: span(has) };
}

/** What surrounds the question, to read under it. */
export const restOf = ({ before, after }: Alone) =>
  [before, after].map((part) => part.trim()).filter(Boolean).join('\n\n');

/**
 * An alert of the daemon about an agent: its exact envelope, not any mention of the watchdog. Its reason is free
 * text: only the whole known observation is summarized.
 */
export function watchdog(text: string) {
  const report =
    /^Watchdog: ([^()\n]+) \(([^()\n]+)\) needs attention\. (.*) Inspect its task and current session before deciding how to continue\.$/s.exec(
      text,
    );
  if (!report) return;
  const reason = report[3];
  const review =
    /^(?:Both observations are identical(?: \(same fingerprint, same updatedAt, same screen\))?\. )?The agent reports it is done and waiting on an external re-review from @?([\w-]+)(?:, with no code left to write(?: and the pane idle, so there is no further progress and no running tool to justify a wait)?)?\.$/i.exec(
      reason,
    );
  return review
    ? {
        slug: report[1],
        thread: report[2],
        title: 'Relecture externe en attente',
        body: `L’agent indique avoir terminé et attend une nouvelle relecture de la part de ${review[1]}.`,
      }
    : { slug: report[1], thread: report[2], title: 'Activité de l’agent à vérifier', body: reason };
}
