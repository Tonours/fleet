/** What a line of code shows apart. The rest is in ink. */
export type Kind = 'word' | 'text' | 'type' | 'sign' | 'note';

const words =
  'as async await break case catch class const continue def default delete do elif else enum export extends extern false final finally fn for from func function if impl import in interface is let loop match mod move mut new not null of or package pass private protected pub public raise readonly ref return self static struct super switch this throw trait true try type typeof undefined unsafe use var void where while with yield None True False';
/** They read as a value, like a number. */
const values = new Set(['true', 'false', 'null', 'undefined', 'None', 'True', 'False']);

/**
 * The parts of a line, each a group of its own: comments, texts, words, values and types, then signs, up to a comment. A
 * text that stays open goes to the end of the line. What a backslash holds opens nothing, and is no part.
 */
const parts = (note: string, text: string) =>
  new RegExp(
    [
      `(${note})`,
      `(${text}|"(?:[^"\\\\]|\\\\.?)*(?:"|$)|\`(?:[^\`\\\\]|\\\\.?)*(?:\`|$))`,
      `\\b(${words.split(' ').join('|')})\\b(?![-\\w])`,
      '(#[\\da-fA-F]{3,8}\\b|\\b\\d[\\w.]*%?|\\b[A-Z]\\w*)',
      `((?:(?!${note})[{}()[\\];,.:=<>/|&!?+*%@^~-])+)`,
      '\\\\.',
    ].join('|'),
    'g',
  );
const quoted = "'(?:[^'\\\\]|\\\\.)*'";
const slashes = '//.*$|/\\*.*?(?:\\*/|$)|^\\s*\\*(?:[\\s/].*|$)';
const usual = parts(slashes, quoted);
/** A quotation mark there also names a lifetime. */
const rust = parts(slashes, "'(?:[^'\\\\]|\\\\.[^']*)'");
const hash = parts('(?:^|(?<=\\s))#.*$', quoted);

const languages: [RegExp, RegExp | null][] = [
  [/\.(md|mdx|txt|rst)$/i, null],
  [/\.rs$/, rust],
  [/(\.(py|rb|sh|bash|zsh|fish|ya?ml|toml|conf|ini|env)|(^|\/)(Dockerfile|Makefile|\.\w+))$/, hash],
];

/** One line of code, with what shows apart in it. It is read alone: what a line before it opened is not known. */
export function codeParts(text: string, path: string): { kind?: Kind; text: string }[] {
  const known = languages.find(([name]) => name.test(path));
  const language = known ? known[1] : usual;
  if (!language) return [{ text }];
  const found: { kind?: Kind; text: string }[] = [];
  let at = 0;
  for (const match of text.matchAll(language)) {
    const [whole, note, quote, word, value, sign] = match;
    if (match.index > at) found.push({ text: text.slice(at, match.index) });
    const kind = note ? 'note' : quote ? 'text' : value || values.has(word) ? 'type' : word ? 'word' : sign ? 'sign' : undefined;
    found.push({ kind, text: whole });
    at = match.index + whole.length;
  }
  if (at < text.length || !found.length) found.push({ text: text.slice(at) });
  return found;
}
