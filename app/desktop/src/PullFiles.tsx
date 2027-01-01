import { Check, ChevronRight, Undo2 } from 'lucide-react';
import {
  Fragment,
  memo,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type KeyboardEvent as Pressed,
  type ReactNode,
  type Ref,
  type RefObject,
} from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Button, firstClick } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { codeParts } from './code';
import { became, foundAt, isLine, isPoint, numberOf, pointLabel, type Correction, type LineCorrection, type PointCorrection } from './correction';
import type { Desk } from './corrections';
import { composing } from './dialogue';
import { filesRead, markRead, useFilesRead } from './filesRead';
import { inView, lineOf, showLine } from './inView';
import { behindModal } from './modal';
import {
  byFolder,
  figure,
  filesSay,
  folderRow,
  isWhole,
  lineCount,
  lineless,
  patchLines,
  showBidi,
  sizeOf,
  unfolded,
  versionOf,
  type ChangedFile,
  type Group,
  type Line,
  type Same,
} from './pull';
import { host } from './phone';
import { Figure, Remark, setLevels, writeIn } from './Remark';
import { singleKeys, useSingleKeys } from './singleKeys';
import { named } from './useWalk';
import { WebLink } from './WebLink';

/** Whether a letter has another meaning there: in a field, in a list, and in the answers of a question, but for its title and the names in it. */
export const taken = (at: Element) =>
  !!at.closest('input, textarea, select, [role=combobox], [role=listbox], [role=menu], [contenteditable=true]') ||
  (!!at.closest('[data-part=ask-decision]') && !at.matches('h2, h3') && !at.closest(named));

type DiffPosition = (view: DOMRectReadOnly) => (() => void) | undefined;
const diffPanes = new WeakMap<Element, { positions: Set<DiffPosition>; scroll: () => void }>();

/** Read the positions of all diffs in a pane before changing any of them. */
function followsDiffs(pane: Element, position: DiffPosition) {
  let watching = diffPanes.get(pane);
  if (!watching) {
    const positions = new Set<DiffPosition>();
    const scroll = () => {
      const view = pane.getBoundingClientRect();
      const writes = [...positions].map((read) => read(view));
      for (const apply of writes) apply?.();
    };
    watching = { positions, scroll };
    diffPanes.set(pane, watching);
    pane.addEventListener('scroll', scroll, { passive: true });
  }
  const { positions, scroll } = watching;
  positions.add(position);
  return () => {
    positions.delete(position);
    if (positions.size) return;
    pane.removeEventListener('scroll', scroll);
    diffPanes.delete(pane);
  };
}

let diffText: { measures: Set<() => void>; remove: () => void } | undefined;

/** A rem can change with the width fixed. Re-read the code and its scrollbar at that size. */
function followsDiffText(measure: () => void) {
  if (!diffText) {
    const measures = new Set<() => void>();
    const again = () => { for (const read of measures) read(); };
    const probe = document.createElement('span');
    probe.ariaHidden = 'true';
    probe.style.cssText = 'position:fixed;width:0;height:1rem;visibility:hidden';
    document.body.append(probe);
    let height = 0;
    const sizes = new ResizeObserver(([{ contentRect }]) => {
      if (height && contentRect.height !== height) again();
      height = contentRect.height;
    });
    sizes.observe(probe);
    document.fonts.addEventListener('loadingdone', again);
    diffText = { measures, remove: () => {
      document.fonts.removeEventListener('loadingdone', again);
      sizes.disconnect();
      probe.remove();
    } };
  }
  const { measures, remove } = diffText;
  measures.add(measure);
  return () => {
    measures.delete(measure);
    if (measures.size) return;
    remove();
    diffText = undefined;
  };
}

/** Keeps the horizontal fade and the measured height of each unfolded diff. */
function watchDiff(lines: HTMLPreElement) {
  const block = lines.parentElement!;
  const pane = lines.closest('.scroller');
  const skips = CSS.supports('content-visibility', 'auto') && CSS.supports('contain-intrinsic-block-size', '1px');
  let measured: DOMRectReadOnly | undefined;
  let keep = 0;
  let visibility = '';
  const read = () => lines.toggleAttribute('data-after', lines.scrollWidth - lines.clientWidth - lines.scrollLeft > 1);
  const sizes = new ResizeObserver((changed) => {
    const box = changed.find(({ target }) => target === block)?.contentRect;
    if (box?.height && measured && box.width !== measured.width) return measure();
    read();
    if (!box?.height || box.height === measured?.height) return;
    measured = box;
    cancelAnimationFrame(keep);
    /** Let every block's observer read before any block starts skipping. */
    keep = requestAnimationFrame(() => {
      keep = 0;
      block.style.containIntrinsicBlockSize = `${box.height}px`;
      block.style.contentVisibility = visibility;
    });
    if (pane) show(pane.getBoundingClientRect());
  });
  const measure = () => {
    cancelAnimationFrame(keep);
    keep = 0;
    measured = undefined;
    block.style.contentVisibility = '';
    sizes.unobserve(block);
    sizes.observe(block);
  };
  /** Keep visible lines drawn for the next paint and for a key that reads their position before then. */
  const show: DiffPosition = (view) => {
    if (!measured) return;
    const { top, bottom } = block.getBoundingClientRect();
    visibility = bottom <= view.top || top >= view.bottom ? 'auto' : '';
    if (!keep && block.style.contentVisibility !== visibility) return () => { block.style.contentVisibility = visibility; };
  };
  const stopText = skips ? followsDiffText(measure) : undefined;
  const stopScroll = skips && pane ? followsDiffs(pane, show) : undefined;
  sizes.observe(skips ? block : lines);
  sizes.observe(lines.firstElementChild!);
  lines.addEventListener('scroll', read, { passive: true });
  return () => {
    sizes.disconnect();
    lines.removeEventListener('scroll', read);
    if (skips) {
      cancelAnimationFrame(keep);
      stopText?.();
      stopScroll?.();
      block.style.contentVisibility = '';
      block.style.containIntrinsicBlockSize = '';
    }
  };
}

/** Says where the lines go on past the right edge, so that they fade there. */
function goesOn(lines: HTMLElement | null) {
  if (!lines) return;
  const read = () => lines.toggleAttribute('data-after', lines.scrollWidth - lines.clientWidth - lines.scrollLeft > 1);
  const sizes = new ResizeObserver(read);
  /** Other lines can take their place in the same box. */
  for (const box of [lines, lines.firstElementChild!]) sizes.observe(box);
  lines.addEventListener('scroll', read, { passive: true });
  return () => {
    sizes.disconnect();
    lines.removeEventListener('scroll', read);
  };
}

/** The lines of a file that is unfolded, or what is said in their place. */
const linesOf = (file: HTMLElement | null) => file?.querySelector<HTMLElement>('pre, p');

/** Whether one of these lines can be read: nothing covers its middle. The count of those that did not change is not one. */
function shows(file: HTMLElement | null) {
  const all = linesOf(file);
  if (!all) return false;
  const { left, width } = all.getBoundingClientRect();
  const lines = all.querySelectorAll('[data-part=code-line]');
  return [...(lines.length ? lines : [all])].some((line) => {
    const { top, height } = line.getBoundingClientRect();
    return line.contains(document.elementFromPoint(left + width / 2, top + height / 2));
  });
}

/** What the owner writes on the lines of a pull request. */
interface Corrects {
  /** The commit that is read. */
  head: string;
  desk: Desk;
  /** Whether what they write can leave: without that, no line is a way to it. */
  corrects: boolean;
  /** In linear since-read mode, removed lines belong to an earlier commit and cannot open corrections. */
  noRemoved?: boolean;
  /** The margin where it stands, level with its line. Without one it is under it. */
  margin?: HTMLElement | null;
}

type Version = { file: string; version: string };
/**
 * The file that the hand is on, by its button, and the one that the keyboard is in, each in the version that was there
 * when it came. `led` is the one that an act of the owner has just led to, until the hand moves.
 */
export type Came = { hand?: Version; keys?: Version; led?: Version };

/** What holds the place of these corrections on the page, when it is their line. */
const targetOf = (here: readonly Correction[]) => (here.length ? 'remark:' + (here.find((one) => !one.sent) ?? here[0]).id : undefined);

const canCorrect = (line: Line | Same, noRemoved = false) => isLine(line) && (!noRemoved || line.sign !== '-');

/** One line, with the numbers of what is asked there. One that can be corrected takes the focus. */
const drawn = (path: string, corrects: boolean, line: Line | Same, i: number, here: readonly Correction[] = [], target?: string, noRemoved = false) =>
  'same' in line ? (
    <span key={i} data-part="same">
      <span>
        {figure(line.same)} {line.same > 1 ? 'lignes inchangées' : 'ligne inchangée'}
      </span>
    </span>
  ) : (
    <span
      key={i}
      data-part="code-line"
      data-sign={line.sign?.trim() || undefined}
      data-line={canCorrect(line, noRemoved) ? i : undefined}
      data-target={target}
      data-corrected={here.length ? '' : undefined}
      tabIndex={corrects && canCorrect(line, noRemoved) ? -1 : undefined}
    >
      <span data-part="number">
        <span>{line.was}</span>
        <span>{line.now}</span>
        <span>{line.sign === '-' ? '−' : line.sign}</span>
        {here.length > 0 && (
          <span data-part="figures">
            {here.map(({ id, n }) => (
              <Figure key={id} n={n} />
            ))}
          </span>
        )}
      </span>
      {line.sign
        ? codeParts(showBidi(line.text), path).map(({ kind, text }, i) => (kind ? <span key={i} data-code={kind}>{text}</span> : <Fragment key={i}>{text}</Fragment>))
        : showBidi(line.text)}
    </span>
  );

/**
 * A snapshot draws the page again every few seconds, and the changes of a commit stay the same. A correction draws its line
 * alone, and its box under it.
 */
const Lines = memo(function Lines({ path, patch, head, desk, corrects, noRemoved = false, margin }: { path: string; patch: string } & Corrects) {
  const lines = useMemo(() => patchLines(patch), [patch]);
  const all = useMemo(() => lines.map((line, i) => drawn(path, corrects, line, i, [], undefined, noRemoved)), [path, lines, corrects, noRemoved]);
  const rawOwn = desk.useFile(path, head);
  const own = useMemo(() => (noRemoved ? rawOwn.filter((one) => one.line.now !== undefined) : rawOwn), [rawOwn, noRemoved]);
  const under = useMemo(() => {
    const found = new Map<number, Correction[]>();
    for (const one of own) {
      const at = foundAt(lines, one);
      if (at !== undefined) found.set(at, [...(found.get(at) ?? []), one]);
    }
    return found;
  }, [lines, own]);
  return all.flatMap((line, i) => {
    const here = under.get(i);
    if (!here) return line;
    return margin
      ? drawn(path, corrects, lines[i], i, here, targetOf(here), noRemoved)
      : [drawn(path, corrects, lines[i], i, here, undefined, noRemoved), ...here.map((one) => <Remark key={one.id} desk={desk} one={one} />)];
  });
});

/** The changes of a file that is unfolded, with what is asked on its lines. */
function Diff({ path, patch, ...corrects }: { path: string; patch: string } & Corrects) {
  const ref = useRef<HTMLPreElement>(null);
  useLayoutEffect(() => watchDiff(ref.current!), [patch]);
  return (
    <div className="lines">
      <pre ref={ref} role="group" tabIndex={0} aria-label={'Changements de ' + showBidi(path)}>
        <code>
          <Lines path={path} patch={patch} {...corrects} />
        </code>
      </pre>
    </div>
  );
}

/** Read-only diff lines rendered with the shared file-change viewer, without remarks or read marks. */
export const ReadOnlyDiff = memo(function ReadOnlyDiff({ path, patch }: { path: string; patch: string }) {
  const ref = useRef<HTMLPreElement>(null);
  const lines = useMemo(() => patchLines(patch), [patch]);
  useLayoutEffect(() => watchDiff(ref.current!), [patch]);
  return (
    <div className="lines">
      <pre ref={ref} role="group" tabIndex={0} aria-label={'Changements de ' + showBidi(path)}>
        <code>{lines.map((line, i) => drawn(path, false, line, i))}</code>
      </pre>
    </div>
  );
});

/** The corrections of these files, in the margin of the page: the files are unfolded, and their lines are there. */
function Levels({ files, head, desk, margin, noRemoved = false }: { files: ChangedFile[]; margin: HTMLElement; noRemoved?: boolean } & Pick<Corrects, 'head' | 'desk'>) {
  const own = desk.useAll(head).filter((one): one is LineCorrection => !isPoint(one) && (!noRemoved || one.line.now !== undefined));
  const all = files.flatMap(({ path, patch }) => {
    const lines = patchLines(patch ?? '');
    const here = own.filter(({ file }) => file === path).map((one) => ({ one, at: foundAt(lines, one) ?? -1 }));
    return here.filter(({ at }) => at >= 0).sort((a, b) => a.at - b.at).map(({ one, at }) => ({ one, target: targetOf(here.filter((other) => other.at === at).map(({ one }) => one)) }));
  });
  useLayoutEffect(() => {
    setLevels(margin);
  });
  return createPortal(
    all.map(({ one, target }) => (
      <span key={one.id}>
        <Remark desk={desk} one={one} level={target} />
      </span>
    )),
    margin,
  );
}

/** The corrections of these files, while they are folded. */
function Asked({ files, head, desk }: { files: ChangedFile[] } & Pick<Corrects, 'head' | 'desk'>) {
  const all = desk.useAll(head).filter((one): one is LineCorrection => !isPoint(one) && files.some(({ path }) => path === one.file));
  return (
    all.length > 0 && (
      <span data-part="figures">
        <span className="sr-only">
          {all.length} correction{all.length > 1 && 's'}
        </span>
        {all.map(({ id, n }) => (
          <Figure key={id} n={n} />
        ))}
      </span>
    )
  );
}

/** Lines added, then removed. A total says when lines are missing, or files (`all`). Images have none. */
function Size({ files, all = true, className }: { files: ChangedFile[]; all?: boolean; className?: string }) {
  const { added, removed, whole } = sizeOf(files);
  if (!files.some(({ patch }) => patch)) return null;
  return (
    <span className={cn('shrink-0 whitespace-nowrap tabular-nums', className)}>
      {!(whole && all) && 'au moins '}
      <span className="text-success">+{figure(added)}</span> <span className="text-destructive">−{figure(removed)}</span>
    </span>
  );
}

/** What a file has in place of its size. */
const partly = (file: ChangedFile) =>
  file.patch
    ? 'extrait'
    : { absent: 'plus dans le changement', image: 'image', renamed: 'renommé', none: 'sans aperçu' }[lineless(file) ?? 'none'];

/** What is left to read has a dot and is in ink. */
function State({ left, children }: { left: boolean; children: ReactNode }) {
  return (
    <span className={cn('ml-auto flex shrink-0 items-center gap-2', left && 'text-foreground')}>
      {left && <span aria-hidden className="size-1.5 rounded-full bg-current" />}
      {children}
    </span>
  );
}

/** A row that unfolds, from one edge of its column to the other. */
export function Fold({ row, open, fold, head, state, inside, targetPrefix = 'file:', children }: {
  /** Its path, or the one of its folder. */
  row: string;
  open: boolean;
  fold: (rows: [string, boolean][]) => void;
  head: ReactNode;
  state: ReactNode;
  /** It is in a folder. */
  inside?: boolean;
  /** Prefix for `data-target` on file rows so two viewers on the same sheet stay distinct. */
  targetPrefix?: string;
  children: ReactNode;
}) {
  return (
    /** A file holds the page at its place. The row of a folder holds those of its files: it says nothing of theirs. */
    <li data-row={row} data-target={row.endsWith('/') ? undefined : targetPrefix + row} className={cn('border-t', !inside && 'appear')}>
      <details
        open={open}
        /** The keyboard folds it in the page itself. */
        onToggle={({ currentTarget }) => currentTarget.open !== open && fold([[row, currentTarget.open]])}
      >
        <summary
          /** The browser tells `toggle` later: too late for a page that has closed. */
          onClick={(event) => {
            event.preventDefault();
            fold([[row, !open]]);
          }}
          className={cn(
            'cursor-pointer list-none -outline-offset-2 hover:bg-accent phone:py-0! [&::-webkit-details-marker]:hidden',
            !inside && 'bg-(--band)',
          )}
        >
          <span className={cn('flex min-h-9 items-center gap-2.5 px-(--inset) py-1.5 text-sm text-muted-foreground phone:min-h-12', inside && 'pl-[calc(var(--inset)+1.5rem)]')}>
            <ChevronRight aria-hidden className={cn('-ml-0.5 size-4 shrink-0', open && 'rotate-90')} />
            <span className="flex min-w-0 flex-wrap items-baseline gap-x-2.5 wrap-anywhere">{head}</span>
            {state}
          </span>
        </summary>
        {open && children}
      </details>
    </li>
  );
}

export const Name = ({ folder, title, children }: { folder?: string; title?: string; children: string }) => (
  <span title={title}>
    {folder}
    <span className="font-medium text-foreground">{children}</span>
  </span>
);

/** The place of a file in the changes of a pull request on GitHub, which names it by the print of its path. */
async function placeOf(url: string, path: string) {
  const print = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(path)));
  return `${url}/files#diff-${Array.from(print, (byte) => byte.toString(16).padStart(2, '0')).join('')}`;
}

/** What Fleet does not have of a file, and where it is. */
function Rest({ file, url }: { file: ChangedFile; url?: string }) {
  const [there, setThere] = useState(url && url + '/files');
  useEffect(() => {
    let left = false;
    if (!url || file.status === 'absent') {
      setThere(url && url + '/files');
      return;
    }
    void placeOf(url, file.path).then((place) => left || setThere(place));
    return () => {
      left = true;
    };
  }, [url, file.path, file.status]);
  const [said, link] = file.patch
    ? ['Fleet n’a lu que le début de ce fichier.', 'Lire la suite sur GitHub']
    : {
        absent: ['Ce fichier ne figure plus dans le changement de cette PR.', 'Voir la PR sur GitHub'],
        image: ['Une image, sans ligne à montrer.', 'La comparer sur GitHub'],
        renamed: ['Un fichier renommé, sans ligne à montrer.', 'Le voir sur GitHub'],
        none: ['Fleet n’a pas reçu les lignes de ce fichier.', 'Le lire sur GitHub'],
      }[lineless(file) ?? 'none'];
  return (
    <>
      {said} <WebLink href={there} text={link} label={`${link}, ${showBidi(file.path)}`} />
    </>
  );
}

/** A page that says itself what a pull request is, and only holds its files. */
export interface Holder {
  /** Where what is said of all of them stands, beside the title that it has for them. */
  said: HTMLElement | null;
  /** How many are left to read, once some are there. */
  left: (files?: number) => void;
  /** Where the corrections of their lines stand, level with them, when it has the room beside. */
  margin: HTMLElement | null;
  /** Where what became of those of a version before is told, under the words of their agent. */
  handled: HTMLElement | null;
}

/**
 * « Changement »: the files of a pull request, read one by one, in any page that holds them. A file is to read until the
 * owner marks it, on this device and for the version that shows. While this is the page being read (`active`), `L` marks
 * the file under the eyes and goes on to the next one.
 */
export function FileChanges({
  id,
  compared,
  url,
  files,
  total,
  incomplete = false,
  versionKey,
  leftChange,
  first,
  chosen,
  fold,
  active,
  came,
  next,
  holder,
  ref,
  head,
  desk,
  corrects,
  noRemoved = false,
  margin,
}: {
  /** The pull request: a file of another one with the same changes is another file to read. */
  id: string;
  /** Its commit, and the branch it goes to: what the lines past a cut can change with. */
  compared: string;
  url?: string;
  files: ChangedFile[];
  /** How many files it has, received or not. */
  total: number;
  /** Whether the list itself is incomplete (for example, a truncated since-read comparison). */
  incomplete?: boolean;
  /** Optional version key resolver (used by the since-read view to share whole-change mark keys). */
  versionKey?: (file: ChangedFile) => string | undefined;
  /** Optional predicate identifying files known to have left the whole PR change (neutral label, no mark). */
  leftChange?: (file: ChangedFile) => boolean;
  /** How many files are unfolded at first. */
  first: number;
  /** What the owner folded and unfolded, by row. */
  chosen?: ReadonlyMap<string, boolean>;
  /** Without a value, a row is again as it would be at first. */
  fold: (rows: [string, boolean | undefined][]) => void;
  active: boolean;
  /** It outlives the list: another commit draws it again under the hand and the keyboard. */
  came: RefObject<Came>;
  /** The way to the files that are not received yet. */
  next?: RefObject<HTMLElement | null>;
  holder?: Holder;
  ref?: Ref<HTMLElement>;
} & Corrects) {
  const heading = useId();
  const letters = useSingleKeys();
  const read = useFilesRead();
  const versions = useMemo(
    () =>
      new Map(
        files.map((file) => [
          file,
          file.status === 'absent' ? undefined : versionKey ? versionKey(file) : versionOf(file, id, compared),
        ]),
      ),
    [files, id, compared, versionKey],
  );
  const groups = useMemo(() => byFolder(files, total), [files, total]);
  const nonTool = groups.filter(({ made }) => !made).flatMap(({ files }) => files);
  const own = nonTool.filter((file) => versions.get(file) !== undefined);
  const isRead = (file: ChangedFile) => {
    const key = versions.get(file);
    return key !== undefined && read.has(key);
  };
  const open = unfolded(groups, first, (file) => file.status === 'absent' || isRead(file), chosen);
  const left = own.filter((file) => !isRead(file)).length;
  const all = files.length === total && !incomplete;
  const hasUnkeyed = nonTool.some((file) => file.status !== 'absent' && versions.get(file) === undefined);
  const onlyAbsent = nonTool.length > 0 && own.length === 0 && !hasUnkeyed;
  const [before, unread, after] =
    onlyAbsent || (hasUnkeyed && left === 0)
      ? [`${figure(total)} fichier${total > 1 ? 's' : ''}`, '', '']
      : filesSay({ total, received: files.length, made: files.length - nonTool.length, left });

  const list = useRef<HTMLUListElement>(null);
  const at = (row: string) => list.current!.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"]`);
  const groupOf = (file: ChangedFile) => groups.find(({ files }) => files.includes(file))!;
  /** From what this device keeps: a second press can come before the page has drawn the first one. */
  const toRead = (among = own) => among.filter((file) => versions.get(file) !== undefined && !filesRead().has(versions.get(file)!));
  const now = (file: ChangedFile): Version => ({ file: `${id} ${file.path}`, version: versions.get(file) ?? '' });

  /**
   * Unfolds a file by its row and gives the keyboard to its lines. Unless it already shows whole, the page starts at the
   * row over it: the file before, folded, or else its folder, or else the title.
   */
  function lead(file: ChangedFile, rows: [string, boolean | undefined][] = []) {
    const group = groupOf(file);
    if (group.folder !== undefined) rows.push([folderRow(group), true]);
    flushSync(() => fold(rows));
    const shown = at(file.path)!;
    const row = shown.querySelector('summary')!;
    if (!shown.querySelector('details')!.open) flushSync(() => row.click());
    (shown.querySelector('pre') ?? row).focus({ preventScroll: true });
    came.current.keys = came.current.led = now(file);
    if (inView(row) && inView(shown.querySelector<HTMLElement>('[data-part=mark]')!)) return;
    const previous = shown.previousElementSibling;
    const over = previous?.matches('[data-row]') ? previous : shown.parentElement!.closest('[data-row], section[aria-labelledby]')!;
    /** A long name can be higher than the page, over this file or its own: in the end its lines show. */
    for (const start of [over === previous && over.querySelector('[open]') ? shown : over, shown, linesOf(shown)!]) {
      start.scrollIntoView({ block: 'start' });
      if (shows(shown)) return;
    }
  }

  /** What was read folds, with its folder once nothing is left in it. The next one to read unfolds: the first one below, or else the first one. */
  function goOn(marked: ChangedFile[]) {
    const keys = marked.flatMap((file) => {
      const key = versions.get(file);
      return key ? [key] : [];
    });
    if (!keys.length) return;
    const last = marked.at(-1)!;
    const group = groupOf(last);
    markRead(keys, true);
    const rows = marked.map(({ path }): [string, undefined] => [path, undefined]);
    if (!toRead(group.files).length) rows.push([folderRow(group), undefined]);
    const rest = toRead();
    const below = rest.find((file) => own.indexOf(file) > own.indexOf(last));
    if (rest.length) return lead(below ?? rest[0], rows);
    flushSync(() => fold(rows));
    (next?.current ?? (at(last.path) ?? at(folderRow(group)))!.querySelector('summary')!).focus();
  }

  /**
   * A press counts for the version that was there when the hand or the keyboard came. What took its place since shows
   * first. `L` also marks a file that the keyboard is not in.
   */
  function press(file: ChangedFile, by: 'hand' | 'keys') {
    const [was, is] = [came.current[by], now(file)];
    came.current[by] = is;
    if (was?.version !== is.version && (by === 'hand' || was?.file === is.file)) return lead(file);
    if (isRead(file)) markRead([is.version], false);
    else goOn([file]);
  }

  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!active || e.key.toLowerCase() !== 'l' || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    if (!singleKeys() || composing(e) || behindModal(e) || !(e.target instanceof Element) || taken(e.target)) return;
    if (e.target.closest('[data-part=draft-change][data-open]')) return;
    const rest = toRead();
    if (!rest.length) return;
    e.preventDefault();
    if (e.repeat) return;
    const row = e.target.closest<HTMLElement>('[data-row]')?.dataset.row;
    if (
      row &&
      (nonTool.some((file) => file.path === row && versions.get(file) === undefined) ||
        groups.some((group) => !group.made && folderRow(group) === row && group.files.every((file) => versions.get(file) === undefined)))
    )
      return;
    /** The one that has the keyboard, by any part of it or by its folder, or that had it when the page was drawn again. */
    const held =
      own.find(({ path }) => path === row) ??
      rest.find((file) => folderRow(groupOf(file)) === row) ??
      own.find((file) => now(file).file === came.current.keys?.file);
    /** Or else the first. Without its lines on the page, or in the place of one that is gone, it is not read. */
    const one = rest.find((file) => (held ? file === held : !came.current.keys) && shows(at(file.path)));
    if (!one) return lead(rest.find((file) => held && own.indexOf(file) >= own.indexOf(held)) ?? rest[0]);
    /** The key presses the button of the file, as a hand does: a page that follows its end stops there too. */
    at(one.path)!.querySelector<HTMLElement>('[data-part=mark]')!.click();
  });
  /** With the list: a key pressed at its first frame counts. */
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);

  /**
   * Opens the box of this line, to write there at once. The line stays under the hand, whatever leaves over it. The press
   * that lets go of a text, or that takes a word, does only that.
   */
  const pressed = useRef(false);
  function correct(line: HTMLElement) {
    const { path, patch } = files.find((file) => at(file.path)?.contains(line))!;
    const one = desk.on(path, patchLines(patch!), Number(line.dataset.line), head);
    const was = desk.open.get();
    const { top } = line.getBoundingClientRect();
    flushSync(() => {
      if (was && was.id !== one.id) desk.leave(was);
      desk.open.set(one);
    });
    const page = line.closest('.scroller')!;
    page.scrollTop += line.getBoundingClientRect().top - top;
    writeIn(page.querySelector<HTMLElement>(`[data-remark="${one.id}"]`)!);
  }

  /** From one line that changed to the next, in the files that are unfolded. */
  function step(from: Element, back: boolean) {
    const way = back ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
    const all = [...list.current!.querySelectorAll<HTMLElement>('[data-line][data-sign]')].filter((line) => from.compareDocumentPosition(line) & way);
    const line = all.at(back ? -1 : 0);
    if (!line) return;
    line.focus({ preventScroll: true });
    showLine(line);
  }

  const letter = (e: Pressed) => {
    const { target, key, altKey, ctrlKey, metaKey, nativeEvent } = e;
    const letter = key.toLowerCase();
    if (!corrects || !/^[jkc]$/.test(letter) || altKey || ctrlKey || metaKey || !singleKeys()) return;
    if (composing(nativeEvent) || behindModal(nativeEvent) || !(target instanceof Element) || taken(target)) return;
    e.preventDefault();
    const line = target.closest<HTMLElement>('[data-line]') ?? lineOf(target.closest('[data-part=remark]') ?? target);
    /** As a hand does: a page that follows its end stops there too. */
    if (letter === 'c') line?.click();
    else step((target.closest('[data-level]') && line) || target, letter === 'k');
  };

  const mark = (file: ChangedFile) => {
    const done = isRead(file);
    const words = done ? 'Remettre à lire' : 'Marquer lu';
    return (
      <Button
        variant="ghost"
        data-part="mark"
        aria-label={`${words}, ${showBidi(file.path)}`}
        aria-keyshortcuts={letters && !done ? 'L' : undefined}
        className="-ml-3 phone:min-h-11"
        /** React tells of no `pointerenter` when what was under the pointer has left the page. */
        onPointerOver={({ pointerType, currentTarget, relatedTarget }) => {
          if (currentTarget.contains(relatedTarget as Node | null)) return;
          const { hand, led } = came.current;
          const is = now(file);
          /** What the page puts under a hand at rest is not where it came, unless an act led there. A finger always comes. */
          if (pointerType === 'touch' || !('still' in currentTarget.dataset)) came.current.hand = is;
          else if (hand?.file !== is.file) came.current.hand = led?.file === is.file ? led : undefined;
        }}
        /** A hand that moves on what came under it is there for it. For the same file, it came to what it was before. */
        onPointerMove={({ currentTarget }) => {
          const is = now(file);
          if (!('still' in currentTarget.dataset) && came.current.hand?.file !== is.file) came.current.hand = is;
        }}
        onClick={firstClick(({ detail }) => press(file, detail ? 'hand' : 'keys'))}
      >
        {done ? <Undo2 aria-hidden className="size-4" /> : <Check aria-hidden className="size-4" />}
        {words}
        {letters && !done && <Kbd aria-hidden className="phone:hidden">L</Kbd>}
      </Button>
    );
  };

  const row = (group: Group) => (file: ChangedFile) => {
    const { path, patch } = file;
    const base = path.lastIndexOf('/') + 1;
    const inside = group.folder !== undefined;
    const key = versions.get(file);
    const done = isRead(file);
    return (
      <Fold
        key={path}
        row={path}
        open={open.has(path)}
        fold={fold}
        inside={inside}
        head={
          <>
            <Name folder={inside && !group.made ? undefined : showBidi(path.slice(0, base))} title={showBidi(path)}>
              {showBidi(path.slice(base))}
            </Name>
            {lineCount(file) ? <Size files={[file]} /> : <span>{partly(file)}</span>}
            {!open.has(path) && <Asked files={[file]} head={head} desk={desk} />}
          </>
        }
        state={
          group.made ? (
            !inside && <State left={false}>écrit par un outil</State>
          ) : key !== undefined ? (
            <State left={!done}>{done ? 'lu' : 'à lire'}</State>
          ) : file.status !== 'absent' && leftChange?.(file) ? (
            <State left={false}>plus dans le changement</State>
          ) : null
        }
      >
        {patch && <Diff path={path} patch={patch} head={head} desk={desk} corrects={corrects} noRemoved={noRemoved} margin={margin} />}
        {!isWhole(file) && (
          <p className={cn('m-0 px-(--inset) py-2', !patch && 'border-t')}>
            <Rest file={file} url={url} />
          </p>
        )}
        {!group.made && key !== undefined && <div className="px-(--inset) pb-2">{mark(file)}</div>}
      </Fold>
    );
  };

  const said = (
    <>
      <p aria-live="polite" className="m-0 @max-lg:order-last">
        {before}
        <span className="text-foreground">{unread}</span>
        {after}
      </p>
      <Size files={files} all={all} className="ml-auto text-sm text-muted-foreground" />
    </>
  );
  return (
    <section ref={ref} aria-labelledby={holder ? undefined : heading} className="@container">
      {holder ? (
        holder.said && createPortal(said, holder.said)
      ) : (
        <div className="flex flex-wrap items-baseline gap-x-3 px-(--inset) pb-2">
          <h4 id={heading} className="m-0 text-base font-semibold">
            Changement
          </h4>
          {said}
        </div>
      )}
      <ul
        ref={list}
        aria-label="Fichiers changés"
        onFocus={({ target }) => {
          const row = target.closest<HTMLElement>('[data-row]')?.dataset.row;
          const file = own.find(({ path }) => path === row);
          came.current.keys = file && now(file);
        }}
        onPointerMove={() => {
          came.current.led = undefined;
        }}
        onMouseDown={(e) => {
          const { isCollapsed, anchorNode } = getSelection()!;
          pressed.current = isCollapsed || !list.current!.contains(anchorNode);
          /** The keyboard of a phone would go, then come back for another box. */
          if (host && (e.target as Element).closest('[data-line]')) e.preventDefault();
        }}
        onClick={({ target, detail }) => {
          const line = (target as Element).closest<HTMLElement>('[data-line]');
          if (corrects && line && (!detail || ((host || detail === 1) && pressed.current && getSelection()!.isCollapsed))) correct(line);
        }}
        onKeyDown={letter}
        className="m-0 list-none border-b p-0"
      >
        {groups.map((group) => {
          if (group.folder === undefined) return group.files.map(row(group));
          const name = folderRow(group);
          const keyed = group.made ? [] : group.files.filter((file) => versions.get(file) !== undefined);
          const rest = keyed.filter((file) => !isRead(file));
          const { length } = group.files;
          return (
            <Fold
              key={name}
              row={name}
              open={open.has(name)}
              fold={fold}
              head={
                <>
                  <Name>{group.made ? 'Écrits par un outil' : showBidi(group.folder) || 'À la racine'}</Name>
                  <span>
                    {figure(length)} fichier{length > 1 && 's'}
                  </span>
                  <Size files={group.files} all={all} />
                  {!open.has(name) && <Asked files={group.files} head={head} desk={desk} />}
                </>
              }
              state={
                group.made ? (
                  <State left={false}>ne se relisent pas</State>
                ) : keyed.length > 0 ? (
                  <State left={rest.length > 0}>{rest.length ? figure(rest.length) + ' à lire' : 'lu'}</State>
                ) : null
              }
            >
              <ul className="m-0 list-none p-0">
                {rest.length > 5 && (
                  <li className="border-t px-(--inset) py-1">
                    <Button variant="ghost" className="-ml-3 phone:min-h-11" onClick={firstClick(() => goOn(rest))}>
                      <Check aria-hidden className="size-4" />
                      Marquer lus ces {figure(rest.length)} fichiers
                    </Button>
                  </li>
                )}
                {group.files.map(row(group))}
              </ul>
            </Fold>
          );
        })}
        {margin && (
          <Levels
            files={groups.filter((group) => group.folder === undefined || open.has(folderRow(group))).flatMap(({ files }) => files).filter(({ path }) => open.has(path))}
            head={head}
            desk={desk}
            noRemoved={noRemoved}
            margin={margin}
          />
        )}
      </ul>
    </section>
  );
}

/** Why a line is not there. */
const lost = { same: 'pas affichée ici', unknown: 'pas affichée ici', changed: 'changée depuis', gone: 'disparue depuis' };

/**
 * The corrections whose line does not show, over the files. Each one has the code that it is about, and is written and sent
 * as under its line.
 */
export function Adrift({ items, files, all, delta = false, head, desk }: {
  items: readonly LineCorrection[];
  files: readonly ChangedFile[];
  /** Every file is there. */
  all: boolean;
  /** In the since-read view, off-delta lines stay « pas affichée ici » and never claim « disparue depuis ». */
  delta?: boolean;
  /** Current commit head: a correction written on this same commit is never said « disparue depuis ». */
  head?: string;
  desk: Desk;
}) {
  const heading = useId();
  const list = useRef<HTMLUListElement>(null);
  const pressed = useRef(true);
  if (!items.length) return null;
  const many = items.length > 1;
  return (
    <section aria-labelledby={heading} className="@container pb-6">
      <div className="flex flex-wrap items-baseline gap-x-3 px-(--inset) pb-2">
        <h4 id={heading} className="m-0 text-base font-semibold">
          {many ? `${items.length} corrections sans leur ligne` : 'Une correction sans sa ligne'}
        </h4>
        {items.some(({ sent }) => !sent) && <p className="m-0">{many ? 'Elles partent quand même, avec leur code.' : 'Elle part quand même, avec son code.'}</p>}
      </div>
      <ul
        ref={list}
        className="m-0 list-none border-b p-0"
        onMouseDown={() => {
          const { isCollapsed, anchorNode } = getSelection()!;
          pressed.current = isCollapsed || !list.current!.contains(anchorNode);
        }}
      >
        {items.map((one) => {
          const { id, file, line } = one;
          const base = file.lastIndexOf('/') + 1;
          const { state } = delta || (head !== undefined && one.head === head) ? { state: 'unknown' as const } : became(one, files.find(({ path }) => path === file), all);
          return (
            <li key={id} className="border-t">
              <p className="m-0 flex flex-wrap items-baseline gap-x-2.5 bg-(--band) px-(--inset) py-1.5 text-sm wrap-anywhere text-muted-foreground">
                <Name folder={showBidi(file.slice(0, base))}>{showBidi(file.slice(base))}</Name>
                <span>
                  ligne {numberOf(line)}
                  {line.now === undefined && ' retirée'}, {lost[state]}
                </span>
              </p>
              <div className="lines">
                <pre
                  ref={goesOn}
                  role="group"
                  tabIndex={0}
                  aria-label={'Ligne corrigée de ' + showBidi(file)}
                  onClick={({ target, currentTarget, detail }) => {
                    if (detail && !((host || detail === 1) && pressed.current && getSelection()!.isCollapsed)) return;
                    const card = (target as Element).closest('[data-line]') && currentTarget.querySelector<HTMLElement>('[data-part=remark]:not([data-sent])');
                    if (card) writeIn(card);
                  }}
                >
                  <code>
                    {drawn(file, true, line, 0, [one])}
                    <Remark desk={desk} one={one} />
                  </code>
                </pre>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

/**
 * Point corrections whose picture does not show here (missing on this version, replaced by another scenario, or on the
 * agent's page). Each stays visible with its words, withdrawal, and optional re-anchor when a live picture allows it.
 */
export function AdriftPoints({
  items,
  desk,
  reason,
  moved,
  confirm,
  className,
}: {
  items: readonly PointCorrection[];
  desk: Desk;
  /** Explains why each point has no picture here. */
  reason: (one: PointCorrection) => string;
  /** Optional warning shown inside the remark box when the point moved on a later version. */
  moved?: (one: PointCorrection) => string | undefined;
  /** Optional action to re-anchor a point onto the live After picture when possible. */
  confirm?: (one: PointCorrection) => (() => void) | undefined;
  className?: string;
}) {
  const heading = useId();
  if (!items.length) return null;
  const many = items.length > 1;
  return (
    <section aria-labelledby={heading} data-part="adrift-points" className={cn('@container', className)}>
      <div className="flex flex-wrap items-baseline gap-x-3 pb-2">
        <h4 id={heading} className="m-0 text-base font-semibold">
          {many ? `${items.length} corrections sans leur image` : 'Une correction sans son image'}
        </h4>
      </div>
      <ul className="m-0 grid list-none gap-3 p-0">
        {items.map((one) => (
          <li key={one.id} className="grid gap-1.5">
            <p className="m-0 flex flex-wrap items-baseline gap-x-2 text-sm wrap-anywhere text-muted-foreground">
              <span className="font-medium text-foreground">{pointLabel(one.point)}</span>
              <span>{reason(one)}</span>
            </p>
            <Remark desk={desk} one={one} moved={!one.sent ? moved?.(one) : undefined} onConfirm={confirm?.(one)} />
          </li>
        ))}
      </ul>
    </section>
  );
}

/** The way to the files that are not read yet, 20 at a time. The daemon goes no further than 3,000. */
export function NextFiles({ read, ...props }: { read: number } & Omit<ComponentProps<typeof Button>, 'variant'>) {
  if (read >= 3000) return <p>Limite de 3 000 fichiers atteinte.</p>;
  return (
    <Button variant="outline" {...props}>
      {read ? 'Fichiers suivants' : 'Lire les fichiers'}
    </Button>
  );
}
