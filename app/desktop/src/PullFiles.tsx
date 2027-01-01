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
  type ReactNode,
  type Ref,
  type RefObject,
} from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Button, firstClick } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { codeParts } from './code';
import { composing } from './dialogue';
import { filesRead, markRead, useFilesRead } from './filesRead';
import { inView } from './inView';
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
  sizeOf,
  unfolded,
  versionOf,
  type ChangedFile,
  type Group,
} from './pull';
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

type Version = { file: string; version: string };
/**
 * The file that the hand is on, by its button, and the one that the keyboard is in, each in the version that was there
 * when it came.
 */
export type Came = { hand?: Version; keys?: Version };

/** A snapshot draws the page again every few seconds, and the changes of a commit stay the same. */
const Diff = memo(({ path, patch }: { path: string; patch: string }) => {
  const ref = useRef<HTMLPreElement>(null);
  useLayoutEffect(() => watchDiff(ref.current!), [patch]);
  return (
    <div className="lines">
      <pre ref={ref} role="group" tabIndex={0} aria-label={'Changements de ' + path}>
        <code>
          {patchLines(patch).map((line, i) =>
            'same' in line ? (
              <span key={i} data-part="same">
                <span>
                  {figure(line.same)} {line.same > 1 ? 'lignes inchangées' : 'ligne inchangée'}
                </span>
              </span>
            ) : (
              <span key={i} data-part="code-line" data-sign={line.sign?.trim() || undefined}>
                <span data-part="number">
                  <span>{line.was}</span>
                  <span>{line.now}</span>
                  <span>{line.sign === '-' ? '−' : line.sign}</span>
                </span>
                {line.sign
                  ? codeParts(line.text, path).map(({ kind, text }, i) => (kind ? <span key={i} data-code={kind}>{text}</span> : <Fragment key={i}>{text}</Fragment>))
                  : line.text}
              </span>
            ),
          )}
        </code>
      </pre>
    </div>
  );
});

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
const partly = (file: ChangedFile) => (file.patch ? 'extrait' : { image: 'image', renamed: 'renommé', none: 'sans aperçu' }[lineless(file) ?? 'none']);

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
function Fold({ row, open, fold, head, state, inside, children }: {
  /** Its path, or the one of its folder. */
  row: string;
  open: boolean;
  fold: (rows: [string, boolean][]) => void;
  head: ReactNode;
  state: ReactNode;
  /** It is in a folder. */
  inside?: boolean;
  children: ReactNode;
}) {
  return (
    <li data-row={row} className={cn('border-t', !inside && 'appear')}>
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

const Name = ({ folder, title, children }: { folder?: string; title?: string; children: string }) => (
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
    if (url) void placeOf(url, file.path).then((place) => left || setThere(place));
    return () => {
      left = true;
    };
  }, [url, file.path]);
  const [said, link] = file.patch
    ? ['Fleet n’a lu que le début de ce fichier.', 'Lire la suite sur GitHub']
    : {
        image: ['Une image, sans ligne à montrer.', 'La comparer sur GitHub'],
        renamed: ['Un fichier renommé, sans ligne à montrer.', 'Le voir sur GitHub'],
        none: ['Fleet n’a pas reçu les lignes de ce fichier.', 'Le lire sur GitHub'],
      }[lineless(file) ?? 'none'];
  return (
    <>
      {said} <WebLink href={there} text={link} label={`${link}, ${file.path}`} />
    </>
  );
}

/** A page that says itself what a pull request is, and only holds its files. */
export interface Holder {
  /** Where what is said of all of them stands, beside the title that it has for them. */
  said: HTMLElement | null;
  /** How many are left to read, once some are there. */
  left: (files?: number) => void;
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
  first,
  chosen,
  fold,
  active,
  came,
  next,
  holder,
  ref,
}: {
  /** The pull request: a file of another one with the same changes is another file to read. */
  id: string;
  /** Its commit, and the branch it goes to: what the lines past a cut can change with. */
  compared: string;
  url?: string;
  files: ChangedFile[];
  /** How many files it has, received or not. */
  total: number;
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
}) {
  const heading = useId();
  const letters = useSingleKeys();
  const read = useFilesRead();
  const versions = useMemo(() => new Map(files.map((file) => [file, versionOf(file, id, compared)])), [files, id, compared]);
  const groups = useMemo(() => byFolder(files, total), [files, total]);
  const own = groups.filter(({ made }) => !made).flatMap(({ files }) => files);
  const isRead = (file: ChangedFile) => read.has(versions.get(file)!);
  const open = unfolded(groups, first, isRead, chosen);
  const left = own.filter((file) => !isRead(file)).length;
  const all = files.length === total;
  const [before, unread, after] = filesSay({ total, received: files.length, made: files.length - own.length, left });

  const list = useRef<HTMLUListElement>(null);
  const at = (row: string) => list.current!.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"]`);
  const groupOf = (file: ChangedFile) => groups.find(({ files }) => files.includes(file))!;
  /** From what this device keeps: a second press can come before the page has drawn the first one. */
  const toRead = (among = own) => among.filter((file) => !filesRead().has(versions.get(file)!));
  const now = (file: ChangedFile): Version => ({ file: `${id} ${file.path}`, version: versions.get(file)! });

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
    came.current.keys = now(file);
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
    const last = marked.at(-1)!;
    const group = groupOf(last);
    markRead(marked.map((file) => versions.get(file)!), true);
    const rows = marked.map(({ path }): [string, undefined] => [path, undefined]);
    if (!toRead(group.files).length) rows.push([folderRow(group), undefined]);
    const rest = toRead();
    const below = rest.find((file) => own.indexOf(file) > own.indexOf(last));
    if (rest.length) return lead(below ?? rest[0], rows);
    flushSync(() => fold(rows));
    (next?.current ?? (at(last.path) ?? at(folderRow(group)))!.querySelector('summary')!).focus();
  }

  /** A press counts for the version that was there when the hand or the keyboard came. What took its place since shows first. */
  function press(file: ChangedFile, by: 'hand' | 'keys') {
    const [was, is] = [came.current[by], now(file)];
    came.current[by] = is;
    if (was?.file === is.file && was.version !== is.version) return lead(file);
    if (isRead(file)) markRead([is.version], false);
    else goOn([file]);
  }

  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!active || e.key.toLowerCase() !== 'l' || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    if (!singleKeys() || composing(e) || behindModal(e) || !(e.target instanceof Element) || taken(e.target)) return;
    const rest = toRead();
    if (!rest.length) return;
    e.preventDefault();
    if (e.repeat) return;
    const row = e.target.closest<HTMLElement>('[data-row]')?.dataset.row;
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

  const mark = (file: ChangedFile) => {
    const done = isRead(file);
    const words = done ? 'Remettre à lire' : 'Marquer lu';
    return (
      <Button
        variant="ghost"
        data-part="mark"
        aria-label={`${words}, ${file.path}`}
        aria-keyshortcuts={letters && !done ? 'L' : undefined}
        className="-ml-3 phone:min-h-11"
        onPointerEnter={({ pointerType, currentTarget }) => {
          /** Another commit puts the same button under a hand at rest: it did not come again. A finger always does. */
          const rests = pointerType !== 'touch' && 'still' in currentTarget.dataset && came.current.hand?.file === now(file).file;
          if (!rests) came.current.hand = now(file);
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
            <Name folder={inside && !group.made ? undefined : path.slice(0, base)} title={path}>
              {path.slice(base)}
            </Name>
            {lineCount(file) ? <Size files={[file]} /> : <span>{partly(file)}</span>}
          </>
        }
        state={group.made ? !inside && <State left={false}>écrit par un outil</State> : <State left={!done}>{done ? 'lu' : 'à lire'}</State>}
      >
        {patch && <Diff path={path} patch={patch} />}
        {!isWhole(file) && (
          <p className={cn('m-0 px-(--inset) py-2', !patch && 'border-t')}>
            <Rest file={file} url={url} />
          </p>
        )}
        {!group.made && <div className="px-(--inset) pb-2">{mark(file)}</div>}
      </Fold>
    );
  };

  /** Nothing is said of those that no one reads, nor that all are read while others are still to come. */
  const count = left || (all && own.length) ? left : undefined;
  const tell = useEffectEvent((files?: number) => holder?.left(files));
  useLayoutEffect(() => {
    tell(count);
    return () => tell();
  }, [count]);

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
          const row = target.closest<HTMLElement>('[data-row]')!.dataset.row;
          const file = own.find(({ path }) => path === row);
          came.current.keys = file && now(file);
        }}
        className="m-0 list-none border-b p-0"
      >
        {groups.map((group) => {
          if (group.folder === undefined) return group.files.map(row(group));
          const name = folderRow(group);
          const rest = group.made ? [] : group.files.filter((file) => !isRead(file));
          const { length } = group.files;
          return (
            <Fold
              key={name}
              row={name}
              open={open.has(name)}
              fold={fold}
              head={
                <>
                  <Name>{group.made ? 'Écrits par un outil' : group.folder || 'À la racine'}</Name>
                  <span>
                    {figure(length)} fichier{length > 1 && 's'}
                  </span>
                  <Size files={group.files} all={all} />
                </>
              }
              state={<State left={rest.length > 0}>{group.made ? 'ne se relisent pas' : rest.length ? figure(rest.length) + ' à lire' : 'lu'}</State>}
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
