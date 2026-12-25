import { capital, point } from './names.ts';
import { inWords } from './waiting.ts';

export type Check = { name: string; status: string; url: string | null };
export type Checks = { partial: boolean; summary: string | null; items: Check[] };
export type ChangedFile = { path: string; status: string; patch: string | null; partial: boolean };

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

/** The changes of a file, line by line, each with its sign. What git says around them has none. */
export const patchLines = (patch: string): { sign?: string; text: string }[] =>
  patch.split('\n').map((line) => (/^[ +-]/.test(line) ? { sign: line[0], text: line.slice(1) } : { text: line }));

/** The lines added and removed in the changes received, and nothing when the daemon cut them. */
export function lineCount({ patch, partial }: ChangedFile) {
  if (!patch || partial) return;
  const lines = patchLines(patch);
  const count = (sign: string) => lines.filter((line) => line.sign === sign).length;
  return { added: count('+'), removed: count('-') };
}

/** The paths of the unfolded files: the `first` ones that have something to read, unless the owner chose. */
export function unfolded(files: ChangedFile[], first: number, chosen?: ReadonlyMap<string, boolean>) {
  const readable = files.filter((file) => file.patch);
  return new Set(readable.filter(({ path }, i) => chosen?.get(path) ?? i < first).map(({ path }) => path));
}
