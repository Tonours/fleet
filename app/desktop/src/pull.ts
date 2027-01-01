import { capital, point } from './names.ts';
import { inWords } from './waiting.ts';

export type Check = { name: string; rawName?: string; status: string; url: string | null };
export type Checks = { partial: boolean; summary: string | null; items: Check[] };
export type ChangedFile = { path: string; previousPath?: string; status: string; patch: string | null; partial: boolean };

/** Unicode bidirectional control marks that can disguise hosts, paths, or code. */
export const bidi = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;
/** Removes bidirectional control marks while keeping real right-to-left scripts intact. */
export const stripBidi = (text: string) => text.replace(bidi, '');
/** Makes bidirectional control marks visible (`[U+202E]`) in paths and code for review. */
export const showBidi = (text: string) =>
  text.replace(bidi, (ch) => `[U+${ch.codePointAt(0)!.toString(16).toUpperCase().padStart(4, '0')}]`);

/** Red, still running, green, over without a result, then what had nothing to do. */
export const checkRank = (status: string) => {
  switch (status) {
    case 'FAILURE':
    case 'ERROR':
    case 'TIMED_OUT':
    case 'STARTUP_FAILURE':
    case 'ACTION_REQUIRED':
      return 0;
    case 'IN_PROGRESS':
    case 'QUEUED':
    case 'PENDING':
    case 'WAITING':
    case 'REQUESTED':
    case 'EXPECTED':
      return 1;
    case 'SUCCESS':
      return 2;
    case 'CANCELLED':
    case 'NEUTRAL':
      return 3;
    case 'SKIPPED':
      return 4;
    default:
      return 3;
  }
};

type Part = string | Check;
/** Three names at most, then how many others. */
function names(all: Part[]): Part[] {
  const rest = all.length - 3;
  const items = all.slice(0, 3);
  if (rest > 0) items.push(rest === 1 ? 'un autre' : inWords(rest) + ' autres');
  return items.flatMap((item, i) => (i ? [i === items.length - 1 ? ' et ' : ', ', item] : item));
}

/**
 * One sentence on the checks of a commit. A red check is a part of its own, still without its quotation marks:
 * it leads to its page. What still ran at a reading that is no longer fresh carries the `moment` of this reading.
 */
export function checksLine({ items, partial }: Checks, moment?: string): Part[] {
  const told = items.filter(({ status }) => status !== 'SKIPPED' && status !== 'NEUTRAL');
  if (!told.length) return [partial ? 'Les contrôles n’ont pas tous été lus.' : 'Aucun contrôle n’a tourné.'];
  const [red, running, green, blank] = [0, 1, 2, 3].map((rank) =>
    told.filter(({ status }) => checkRank(status) === rank),
  );
  if (green.length === told.length && !partial)
    return [green.length > 1 ? `Les ${inWords(green.length)} contrôles sont verts.` : 'Le contrôle est vert.'];
  const clauses: Part[][] = [];
  const subject = (checks: Check[]) => (clauses.length ? '' : checks.length > 1 ? 'les contrôles ' : 'le contrôle ');
  if (green.length && !running.length) {
    const total = partial ? '' : ' sur ' + inWords(told.length);
    clauses.push([
      green.length > 1 ? `${inWords(green.length)} contrôles${total} sont verts` : `un contrôle${total} est vert`,
    ]);
  }
  if (red.length)
    clauses.push([subject(red), ...names(red), red.length > 1 ? ' sont rouges' : ' est rouge']);
  if (blank.length)
    clauses.push([
      subject(blank),
      ...names(blank.map(({ name }) => `«\u00a0${name}\u00a0»`)),
      blank.length > 1 ? ' n’ont pas de résultat' : ' n’a pas de résultat',
    ]);
  if (running.length) {
    const what = clauses.length ? 'autre' : 'contrôle';
    const verb = moment ? ['tournait', 'tournaient'] : ['tourne', 'tournent'];
    const said = running.length > 1 ? `${inWords(running.length)} ${what}s ${verb[1]}` : `un ${what} ${verb[0]}`;
    clauses.push([[said, 'encore', moment].filter(Boolean).join(' ')]);
  }
  if (partial) clauses.push(['d’autres n’ont pas été lus']);
  const parts = clauses.flatMap((clause, i) => (i ? [', ', ...clause] : clause)).filter(Boolean);
  const last = parts.at(-1);
  return [...parts, typeof last === 'string' ? point(last) : '.'].map((part, i) =>
    i || typeof part !== 'string' ? part : capital(part),
  );
}

/** A line of a file with its number before the change and after it. What git says around the lines has no sign. */
export type Line = { was?: number; now?: number; sign?: string; text: string };
/** As many lines that the change left alone. */
export type Same = { same: number };

/**
 * The changes of a file, line by line, each sign apart from its code. The lines after the last change are not known.
 * When a hunk heading carries no line numbers, lines under it carry none either so no wrong line number is shown.
 */
export function patchLines(patch: string): (Line | Same)[] {
  const lines: (Line | Same)[] = [];
  let was: number | undefined;
  let now: number | undefined;
  let sameFrom: number | undefined = 1;
  for (const line of patch.split(/\r?\n/)) {
    const hunk = /^@@ -(\d+)(,0)?(?:,\d+)? \+(\d+)(,0)?(?:,\d+)? @@/.exec(line);
    const [sign, text] = [line[0], line.slice(1)];
    if (hunk) {
      /** A side without a line gives the number of the one before it. */
      const next = +hunk[3] + (hunk[4] ? 1 : 0);
      if (sameFrom !== undefined && next > sameFrom) lines.push({ same: next - sameFrom });
      [was, now] = [+hunk[1] + (hunk[2] ? 1 : 0), next];
      sameFrom = next;
    } else if (/^@@(?:\s|$)/.test(line) || /^@@.*@@/.test(line)) {
      was = undefined;
      now = undefined;
      sameFrom = undefined;
      const heading = line.replace(/^@@(?:\s*@@)?\s*/, '').trim();
      if (heading) lines.push({ text: heading });
    } else if (sign === '+') {
      lines.push({ ...(now !== undefined && { now: now++ }), sign, text });
      if (now !== undefined) sameFrom = now;
    } else if (sign === '-') {
      lines.push({ ...(was !== undefined && { was: was++ }), sign, text });
    } else if (sign === ' ') {
      lines.push({ ...(was !== undefined && { was: was++ }), ...(now !== undefined && { now: now++ }), sign, text });
      if (now !== undefined) sameFrom = now;
    } else lines.push({ text: sign === '\\' ? 'Sans retour à la ligne finale' : line });
  }
  return lines;
}

const image = /\.(png|jpe?g|gif|webp|avif|svg|ico|bmp)$/i;
/** What a file without its changes is, by its name or its status. */
export const lineless = ({ path, status, patch }: ChangedFile) =>
  patch ? undefined : status === 'absent' ? 'absent' : image.test(path) ? 'image' : status === 'renamed' ? 'renamed' : undefined;

/** Whether Fleet has all the lines that changed. An empty patch has none of them. */
export const isWhole = ({ patch, partial }: ChangedFile) => !!patch && !partial;

/** A page counts its files again at each reading, and their changes stay the same. */
const counts = new WeakMap<ChangedFile, { added: number; removed: number }>();
function countOf(file: ChangedFile) {
  const known = counts.get(file);
  if (known) return known;
  const signs = file.patch ? patchLines(file.patch).map((line) => 'sign' in line && line.sign) : [];
  const count = { added: signs.filter((sign) => sign === '+').length, removed: signs.filter((sign) => sign === '-').length };
  counts.set(file, count);
  return count;
}

/** The lines added and removed that show in these files, and whether they are all there. Images and absent files have none. */
export const sizeOf = (files: ChangedFile[]) => ({
  added: files.reduce((sum, file) => sum + countOf(file).added, 0),
  removed: files.reduce((sum, file) => sum + countOf(file).removed, 0),
  whole: files.every((file) => isWhole(file) || lineless(file) === 'image' || (lineless(file) === 'absent' && !file.partial)),
});

/** The lines added and removed in the changes received, and nothing when the daemon cut them. */
export const lineCount = (file: ChangedFile) => (isWhole(file) ? countOf(file) : undefined);

/** The locks of packages, what a test compares with, what a build gives: nobody writes them, nobody reads them again. */
const tools = [
  /(^|\/)([^/]*(\.lock(file|b)?|[.-]lock\.(json|ya?ml|hcl))|npm-shrinkwrap\.json|go(\.work)?\.sum|Package\.resolved)$/,
  /(^|\/)(__\w*(snapshots|screenshots|generated)__|[^/]+-snapshots)\//,
  /\.(snap|map|min\.\w+|(generated|gen|g|pb)(\.d)?\.\w+)$|_pb2(_grpc)?\.pyi?$/,
];
export const madeByTool = (path: string) => tools.some((name) => name.test(path));

/** Files that are read together: those of a folder, or all of them while they are few. */
export type Group = { folder?: string; made: boolean; files: ChangedFile[] };

const folderOf = (path: string) => path.slice(0, Math.max(0, path.lastIndexOf('/')));

/** Over twelve files, by folder, in the order they come. What a tool wrote is last, and is not to read. */
export function byFolder(files: ChangedFile[], total: number): Group[] {
  const own = files.filter(({ path }) => !madeByTool(path));
  const made = files.filter(({ path }) => madeByTool(path));
  const many = total > 12;
  const folders = new Map<string | undefined, ChangedFile[]>();
  for (const file of own) {
    const folder = many ? folderOf(file.path) : undefined;
    folders.set(folder, [...(folders.get(folder) ?? []), file]);
  }
  return [
    ...[...folders].map(([folder, files]) => ({ folder, made: false, files })),
    ...(made.length ? [{ folder: many ? '' : undefined, made: true, files: made }] : []),
  ];
}

/** The name of the row of a folder. No file has one that ends so, and no folder the one of what a tool wrote. */
export const folderRow = ({ folder, made }: Pick<Group, 'folder' | 'made'>) => (made ? '/' : folder) + '/';

/** Where a file can be: in its own row, or in the one of its folder. */
export const rowsOf = (path: string) => [path, folderRow({ folder: folderOf(path), made: madeByTool(path) })];

/**
 * The rows that are unfolded, unless the owner chose: the `first` files to read that have lines. By folder it is one at
 * most, with its folder.
 */
export function unfolded(groups: Group[], first: number, read: (file: ChangedFile) => boolean, chosen?: ReadonlyMap<string, boolean>) {
  const left = groups.flatMap((group) => (group.made ? [] : group.files.filter((file) => file.patch && !read(file)).map((file) => ({ group, file }))));
  const folders = groups.some(({ folder }) => folder !== undefined);
  const open = left.slice(0, folders ? Math.min(first, 1) : first);
  const rows = new Set(open.flatMap(({ group, file }) => (folders ? [folderRow(group), file.path] : [file.path])));
  for (const [row, unfolds] of chosen ?? []) rows[unfolds ? 'add' : 'delete'](row);
  return rows;
}

const figures = new Intl.NumberFormat('fr-FR');
export const figure = (n: number) => figures.format(n);

/** How many files a change has. What is left to read, among those that Fleet received, is a part of its own. */
export function filesSay({ total, received, made, left }: { total: number; received: number; made: number; left: number }) {
  const files = `${figure(total)} fichier${total > 1 ? 's' : ''}`;
  const unread = left ? figure(left) + ' à lire' : '';
  if (received < total) return [files + ', ', unread, `${unread ? '' : 'plus rien à lire'} sur les ${figure(received)} premiers`];
  if (left === total) return ['', files + ' à lire', ''];
  const written = made && `${figure(made)} écrit${made > 1 ? 's' : ''} par un outil`;
  if (left) return [`${files}, ${written ? `dont ${written}, ` : ''}`, unread, ''];
  if (made === total) return [`${files}, écrit${made > 1 ? 's' : ''} par un outil`, '', ''];
  return [`${files}, ${total > 1 ? 'tous lus' : 'lu'}${written ? ' sauf ' + written : ''}`, '', ''];
}

/** 53 bits of a text, in few letters: enough to tell two versions of a file. */
function fingerprint(text: string) {
  let [a, b] = [0xdeadbeef, 0x41c6ce57];
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    a = Math.imul(a ^ code, 0x9e3779b1);
    b = Math.imul(b ^ code, 0x5f356495);
  }
  const mixed = Math.imul(a ^ (a >>> 16), 0x85ebca6b) ^ Math.imul(b ^ (b >>> 13), 0xc2b2ae35);
  const other = Math.imul(b ^ (b >>> 16), 0x85ebca6b) ^ Math.imul(mixed ^ (mixed >>> 13), 0xc2b2ae35);
  return ((other & 0x1fffff) * 2 ** 32 + (mixed >>> 0)).toString(36);
}

/**
 * One version of a file in a pull request: the changes that show. Past a cut nobody sees what others there are, so what
 * the pull request compares, its commit and the branch it goes to, is part of it too.
 */
export const versionOf = (file: ChangedFile, pull: string, compared: string) =>
  fingerprint([pull, file.path, file.status, isWhole(file) ? '' : compared, file.patch ?? ''].join('\n'));
