import { ArrowUpRight } from 'lucide-react';
import { useCallback, useEffect, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { Dot } from '#components/dot';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated, lateHour } from './board';
import { isPoint, placed, type LineCorrection, type PointCorrection } from './correction';
import { correctionsOf, type Desk } from './corrections';
import { label, memberPull, type AgentPull, type Member, type Reading, type Scope } from './desktop';
import { statusText } from './facts';
import { filesRead, useFilesRead } from './filesRead';
import { Handled } from './Handled';
import { lineOf } from './inView';
import { capital, pullHeading } from './names';
import { away } from './phone';
import { usePoll } from './pollClock';
import { presses } from './presses';
import { checksLine, figure, madeByTool, rowsOf, stripBidi, versionOf, type ChangedFile } from './pull';
import { Adrift, AdriftPoints, FileChanges, NextFiles, type Came, type Holder } from './PullFiles';
import { recordReadHead, useReadHead } from './readHeads';
import { identity } from './requests';
import { SinceEmpty, SinceGone, SinceLoading, SinceNotices, SinceProblem, SinceSwitch, type ChangeView } from './SinceRead';
import { usePull } from './usePull';
import { useSinceRead, useWholeLookup } from './useSinceRead';
import { useWebLink, WebLink } from './WebLink';

export type SeenPull = AgentPull & {
  state: string;
  tone?: 'success' | 'destructive';
  /** Only for an open PR of the owner: `mark` changes with its state, without its age, and with what GitHub dates: another base has the same commit. */
  known?: { title: string; head: string; mark: string };
};

/** The PR of an agent, as the snapshot tells it. */
export function seenPull(member: Member, board: Reading): SeenPull | null {
  const pull = memberPull(member);
  if (!pull) return null;
  const own = member.pr!.state;
  const seen: SeenPull = { ...pull, state: label(own), tone: own === 'MERGED' ? 'success' : undefined };
  /** Merged or closed, its state is enough, even while the GitHub PR overview still lists it. */
  if (own !== 'OPEN') return seen;
  for (const { key, items } of board.prs?.groups ?? []) {
    const row = items.find((pr) => identity(pr) === identity(pull));
    if (!row) continue;
    const [fact] = (key === 'merge' ? 'Ready to merge' : row.fact).split(' · ');
    const [words] = statusText(fact).split(' · ');
    // Beside « PR 241 », « PR prête à fusionner » would say the word twice.
    if (words !== fact) seen.state = capital(words.replace(/^PR /, ''));
    if (key === 'merge') seen.tone = 'success';
    else if (fact.startsWith('Checks failed')) seen.tone = 'destructive';
    if (row.head) seen.known = { title: row.title, head: row.head, mark: fact + ' · ' + row.updatedAt };
  }
  seen.state += lateHour(board);
  return seen;
}

/** What the owner folded and unfolded, by PR, until the app closes. */
const folds = new Map<string, ReadonlyMap<string, boolean>>();
const noFiles: ReturnType<typeof usePull>['files'] = [];
/** A reading older than this says when it was made. */
const fresh = 5 * 60_000;

/** A line may break beside a link, even at a no-break space. A long name wraps between its quotation marks. */
function Quoted({ children }: { children: ReactNode }) {
  return (
    <span className="whitespace-nowrap">
      {'«\u00a0'}
      <span className="inline-block max-w-[calc(100%-2rem)] whitespace-normal">{children}</span>
      {'\u00a0»'}
    </span>
  );
}

/** The correction that the owner has just left, and where it stood, while the commit that waited for that is read. */
interface Back {
  id: string;
  top: number;
  /** Whether they have done nothing since. */
  still: () => boolean;
}

/** Tells whether the owner has pressed, typed or scrolled since this call. */
function untouched() {
  const acts = new AbortController();
  for (const act of ['pointerdown', 'touchmove', 'wheel', 'keydown'])
    addEventListener(act, () => acts.abort(), { capture: true, passive: true, signal: acts.signal });
  return () => !acts.signal.aborted;
}

/** The way to its files where Fleet does not read them. */
export const ToFiles = ({ pull: { number, url } }: { pull: { number: number; url: string } }) => (
  <p className="m-0">
    <WebLink href={`${url}/files`} text="Lire ses fichiers sur GitHub" label={`Lire les fichiers de la PR ${number} sur GitHub`} className="phone:inline-flex phone:min-h-11 phone:items-center" />
  </p>
);

/** Its key holds the commit, so another PR or another commit starts from nothing. */
function KnownPull({
  scope,
  pull,
  known,
  opens,
  active,
  holder,
  desk,
  writes,
  behind,
  corrects,
  held,
  came,
  back,
  title,
  source,
}: {
  scope: Scope;
  pull: SeenPull;
  known: NonNullable<SeenPull['known']>;
  opens: number;
  active: boolean;
  holder?: Holder;
  desk: Desk;
  /** The correction whose box the owner is in. */
  writes?: string;
  /** Another commit waits for them to leave it: this one is read no more. */
  behind: boolean;
  corrects: boolean;
  held: RefObject<HTMLElement | null>;
  came: RefObject<Came>;
  back: RefObject<Back | undefined>;
  title: RefObject<HTMLElement | null>;
  /** Shared `usePull` state when the host already reads the PR detail. */
  source?: ReturnType<typeof usePull>;
}) {
  const ownPull = usePull(scope, { ...pull, head: known.head }, behind || !!source);
  const raw = source ?? ownPull;
  /** Never inherit a page or files read for a different commit than `known.head`. */
  const sameHead = raw.page?.head === known.head;
  const page = sameHead ? raw.page : undefined;
  const files = sameHead ? raw.files : noFiles;
  const { busy, stale, problem, valid, unread, load } = raw;

  const asked = useRef<string>(source && page?.detail ? known.mark : undefined);
  const askedAt = useRef(source && page?.at ? Date.parse(page.at) || 0 : 0);
  /** How many files the owner asked for. They are read 20 at a time, and all of them again when the base moved. */
  const [wanted, want] = useState(20);
  const short = !page?.detail || files.length < Math.min(wanted, page.detail.changed);
  const [tries, setTries] = useState(0);
  const reads = active && !stale && !away();
  /** A snapshot that brings nothing new moves this clock alone. */
  const { at: now } = usePoll(reads);
  const due = reads && !!page?.detail && short && !problem && (files.length > 0 || tries < 2);
  useEffect(() => {
    if (!active) {
      if (!source) asked.current = undefined;
      return;
    }
    if (!reads || busy) return;
    /** One check that ends among others, or commits on its base, change neither the state of the PR nor its date. */
    const old = !problem && Date.parse(now) - askedAt.current > fresh;
    if (unread || (valid && (old || asked.current !== known.mark))) {
      if (asked.current !== known.mark) setTries(0);
      asked.current = known.mark;
      askedAt.current = Date.parse(now);
      void load('detail', true);
    } else if (due) {
      if (!files.length) setTries(tries + 1);
      void load('files');
    }
  });

  /**
   * What was read stays in its place until all that replaces it has come, and as long as the owner writes there. Another
   * commit takes it away at once.
   */
  const [{ page: before, files: shown, at: shownAt }, show] = useState({ page, files, at: raw.fileTime || page?.at });
  const stays = writes && !!before;
  const told = stays ? before : (page ?? before);
  const detail = told?.detail;
  /** The files that show go with the reading that counted them. */
  const counted = shown.length ? before?.detail : detail;
  /** The base moved twice while they were read: the ones of before would hide the way to the new ones. */
  const lost = !!page?.detail && !busy && !files.length && tries > 1 && !!counted && shown.length >= counted.changed;
  if (!writes && (!short || problem === 'changed' || lost) && (page !== before || files !== shown)) {
    show({ page, files, at: raw.fileTime || page?.at });
    if (!lost) setTries(0);
  } else if (files === shown && raw.fileTime && raw.fileTime !== shownAt) {
    show({ page: before, files: shown, at: raw.fileTime });
  }

  const id = identity(pull);
  const currentHead = known.head.toLowerCase();
  const storedHead = useReadHead(id);
  const [baseline, setBaseline] = useState<string | undefined>(() =>
    storedHead && storedHead !== currentHead ? storedHead : undefined,
  );
  if (!baseline && storedHead && storedHead !== currentHead) setBaseline(storedHead);
  const canSince = !!scope.board.desktop.sinceRead && !!baseline && baseline !== currentHead;
  const [view, setView] = useState<ChangeView>('all');
  const activeView: ChangeView = canSince ? view : 'all';

  const compared = `${known.head} ${counted?.baseBranch}`;
  const total = Math.max(shown.length, counted?.changed ?? 0);
  const all = !!counted && shown.length === total;
  const reading = busy || unread || due;
  const blocked = reading || stale || !!problem;
  const staleFilesAt = shown.length > 0 && before && page && before.base !== page.base && !reading ? (shownAt || before.at) : undefined;

  const read = useFilesRead();
  const shownVersions = useMemo(
    () => new Map(shown.map((file) => [file.path, versionOf(file, id, compared)])),
    [shown, id, compared],
  );
  const wholeOwn = useMemo(() => shown.filter((file) => !madeByTool(file.path)), [shown]);
  const wholeLeft = wholeOwn.filter((file) => !read.has(shownVersions.get(file.path)!)).length;
  /** Steps, merge foot and the read-head record follow the whole change, matching « Plus aucun fichier à lire ». */
  const wholeCount = wholeLeft || (all && wholeOwn.length) ? wholeLeft : undefined;
  const tellLeft = useEffectEvent((count?: number) => holder?.left(count));
  useLayoutEffect(() => {
    tellLeft(wholeCount);
    return () => tellLeft();
  }, [wholeCount]);
  useEffect(() => {
    if (
      active &&
      wholeCount === 0 &&
      !staleFilesAt &&
      !behind &&
      !writes &&
      before?.head === known.head &&
      page?.base === before?.base
    ) {
      recordReadHead(id, known.head);
    }
  }, [active, wholeCount, staleFilesAt, behind, writes, before?.head, before?.base, page?.base, id, known.head]);

  const since = useSinceRead(scope, { ...pull, head: known.head }, canSince ? baseline : undefined, told?.base, behind);
  const [shownSince, setShownSince] = useState(since);
  const sinceStays = !!writes && shownSince.files.length > 0;
  if (!sinceStays && since !== shownSince) setShownSince(since);
  const displayedSince = sinceStays ? shownSince : since;

  useEffect(() => {
    if (
      active &&
      activeView === 'since' &&
      !sinceStays &&
      !since.busy &&
      !since.stale &&
      (since.status === 'idle' || (since.baseStale && since.status === 'ok'))
    ) {
      void since.load();
    }
  }, [active, activeView, sinceStays, since.status, since.baseStale, since.stagedFiles, since.busy, since.stale, since.load]);

  const [rechecked, setRechecked] = useState(0);
  const [changedTries, setChangedTries] = useState(0);
  const changedBase = useRef(told?.base);
  if (changedBase.current !== told?.base) {
    changedBase.current = told?.base;
    if (changedTries) setChangedTries(0);
  }
  useEffect(() => {
    if (since.status === 'ok' && changedTries) setChangedTries(0);
  }, [since.status, changedTries]);
  useEffect(() => {
    if (
      !active ||
      activeView !== 'since' ||
      since.status !== 'changed' ||
      rechecked === since.changeNonce ||
      sinceStays ||
      busy ||
      stale ||
      problem === 'changed' ||
      changedTries >= 2
    )
      return;
    setRechecked(since.changeNonce);
    setChangedTries((n) => n + 1);
    void load('detail', true);
  }, [active, activeView, since.status, since.changeNonce, rechecked, sinceStays, busy, stale, problem, changedTries, load]);

  const [, redraw] = useState(0);
  function fold(rows: [string, boolean | undefined][]) {
    const chosen = new Map(folds.get(id));
    for (const [row, open] of rows) {
      if (open === undefined) chosen.delete(row);
      else chosen.set(row, open);
    }
    folds.set(id, chosen);
    redraw((n) => n + 1);
  }
  const [sinceFolds, setSinceFolds] = useState<ReadonlyMap<string, boolean>>(() => new Map());
  function foldSince(rows: [string, boolean | undefined][]) {
    setSinceFolds((was) => {
      const next = new Map(was);
      for (const [row, open] of rows) {
        if (open === undefined) next.delete(row);
        else next.set(row, open);
      }
      return next;
    });
  }
  const [first, widen] = useState(opens);
  if (opens > first) widen(opens);

  const change = useRef<HTMLElement>(null);
  const next = useRef<HTMLButtonElement>(null);
  const sinceNext = useRef<HTMLButtonElement>(null);
  const switcherRef = useRef<HTMLDivElement>(null);
  const allButtonRef = useRef<HTMLButtonElement>(null);
  const sinceButtonRef = useRef<HTMLButtonElement>(null);
  const places = useRef<{ all?: number; since?: number }>({});

  const showingSince = activeView === 'since';
  const sinceGone = showingSince && displayedSince.status === 'gone';
  const linearSince = showingSince && !sinceGone && !displayedSince.rewritten;

  function switchView(target: ChangeView, focusSwitch = false) {
    if (target === activeView) return;
    const scroller = switcherRef.current?.closest<HTMLElement>('.scroller');
    const beforeTop = switcherRef.current?.getBoundingClientRect().top;
    if (scroller && !(activeView === 'since' && displayedSince.busy && !displayedSince.files.length)) {
      if (sinceGone && target === 'all') {
        places.current.all = scroller.scrollTop;
      } else {
        places.current[activeView] = scroller.scrollTop;
      }
    }
    flushSync(() => setView(target));
    if (focusSwitch) (target === 'all' ? allButtonRef : sinceButtonRef).current?.focus({ preventScroll: true });
    if (scroller) {
      const keptTop = places.current[target];
      if (keptTop !== undefined) {
        scroller.scrollTop = keptTop;
      } else if (switcherRef.current && beforeTop !== undefined) {
        scroller.scrollTop += switcherRef.current.getBoundingClientRect().top - beforeTop;
      }
      scroller.dispatchEvent(new Event('scroll'));
    }
  }

  const wasGone = useRef(false);
  useLayoutEffect(() => {
    const enteredGone = sinceGone && !wasGone.current;
    wasGone.current = sinceGone;
    if (!enteredGone) return;
    const keptTop = places.current.all;
    const scroller = switcherRef.current?.closest<HTMLElement>('.scroller');
    if (scroller && keptTop !== undefined) {
      scroller.scrollTop = keptTop;
      scroller.dispatchEvent(new Event('scroll'));
    }
  }, [sinceGone]);

  const retrySince = () => {
    if (document.activeElement?.closest('[data-part=since-problem]')) {
      if (displayedSince.files.length > 0 && sinceNext.current) {
        sincePressed.current = sinceNext.current;
        sincePrevCount.current = displayedSince.files.length;
        sinceNext.current.focus({ preventScroll: true });
      } else {
        sinceButtonRef.current?.focus({ preventScroll: true });
      }
    }
    setChangedTries(0);
    return since.retry();
  };

  /** Quietly look up up to four extra whole-change pages for since-view mark keys without touching `usePull.problem`. */
  const lookupActive = active && showingSince && !sinceGone && !writes && !stale && !!told?.base && shown.length > 0;
  const neededWholePaths = useMemo(
    () =>
      displayedSince.files
        .filter((file) => file.status !== 'absent' && !madeByTool(file.path) && !shownVersions.has(file.path))
        .map((file) => file.path),
    [displayedSince.files, shownVersions],
  );
  const wholeLookup = useWholeLookup(
    scope,
    { ...pull, head: known.head },
    told?.base,
    total,
    shown.length,
    neededWholePaths,
    lookupActive,
    behind,
  );
  const wholeVersions = useMemo(() => {
    if (!wholeLookup.files.length) return shownVersions;
    const map = new Map(shownVersions);
    for (const file of wholeLookup.files) {
      if (!map.has(file.path)) map.set(file.path, versionOf(file, id, compared));
    }
    return map;
  }, [shownVersions, wholeLookup.files, id, compared]);
  const wholeVersionOf = useCallback(
    (file: ChangedFile) => (file.status === 'absent' ? undefined : wholeVersions.get(file.path)),
    [wholeVersions],
  );
  const wholeComplete = all || wholeLookup.scannedAll;
  const leftSinceChange = useCallback(
    (file: ChangedFile) => wholeComplete && file.status !== 'absent' && !madeByTool(file.path) && !wholeVersions.has(file.path),
    [wholeComplete, wholeVersions],
  );
  /** The commit that waited shows with the page at the correction that they have just left, unless they went elsewhere. */
  const left = useRef<string>(undefined);
  const went = useRef(false);
  const card = (id: string) => change.current?.closest('[data-part=agent-pull]')!.querySelector<HTMLElement>(`[data-target="remark:${id}"]`);
  useLayoutEffect(() => {
    if (!behind) return;
    left.current = writes;
    went.current = false;
  });
  useEffect(() => {
    if (!behind || !writes) return;
    const selector = `[data-remark="${CSS.escape(writes)}"]`;
    const onDown = ({ target }: Event) => {
      if (target instanceof Element && !target.closest(selector)) went.current = true;
    };
    const onKey = () => {
      if (document.activeElement?.closest(selector)) went.current = false;
    };
    addEventListener('pointerdown', onDown, { capture: true, passive: true });
    addEventListener('keydown', onKey, { capture: true, passive: true });
    return () => {
      removeEventListener('pointerdown', onDown, { capture: true });
      removeEventListener('keydown', onKey, { capture: true });
    };
  }, [behind, writes]);
  useLayoutEffect(
    () => () => {
      const id = left.current;
      const last = id && !went.current && card(id);
      if (last) back.current = { id, top: last.getBoundingClientRect().top, still: untouched() };
    },
    [],
  );
  useLayoutEffect(() => {
    const was = back.current;
    if (!was || !shown.length) return;
    back.current = undefined;
    const now = card(was.id);
    if (!now || !was.still()) return;
    now.closest('.scroller')!.scrollTop += now.getBoundingClientRect().top - was.top;
    if (document.activeElement === title.current) (now.matches('[data-line]') ? now : lineOf(now))?.focus({ preventScroll: true });
  }, [shown]);
  const pressed = useRef<HTMLElement>(null);
  /** The keyboard goes on from the first file that came, one still to read if there is one, unless the owner went elsewhere meanwhile. */
  useLayoutEffect(() => {
    if (short || !pressed.current) return;
    const stayed = held.current === pressed.current;
    pressed.current = null;
    if (!stayed) return;
    const arrived = shown
      .slice(wanted - 20)
      .map((file) => ({ path: file.path, last: madeByTool(file.path) ? 2 : +filesRead().has(versionOf(file, id, compared)) }))
      .sort((one, other) => one.last - other.last);
    for (const row of arrived.flatMap(({ path }) => rowsOf(path))) {
      const shows = change.current?.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"] summary`);
      if (shows) return shows.focus({ preventScroll: true });
    }
  }, [short]);

  const sincePressed = useRef<HTMLElement>(null);
  const sincePrevCount = useRef(0);
  useLayoutEffect(() => {
    if (displayedSince.busy || !sincePressed.current || displayedSince.files.length <= sincePrevCount.current) return;
    const stayed = held.current === sincePressed.current;
    sincePressed.current = null;
    if (!stayed) return;
    const arrived = displayedSince.files
      .slice(sincePrevCount.current)
      .map((file) => {
        const key = file.status === 'absent' ? undefined : wholeVersions.get(file.path);
        return { path: file.path, last: madeByTool(file.path) || !key ? 2 : +filesRead().has(key) };
      })
      .sort((one, other) => one.last - other.last);
    for (const row of arrived.flatMap(({ path }) => rowsOf(path))) {
      const shows = change.current?.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"] summary`);
      if (shows) return shows.focus({ preventScroll: true });
    }
  }, [displayedSince.busy, displayedSince.files.length]);

  /** The press on the next files: the ones that are read again by themselves are nobody's press. */
  const [more] = useState(presses);
  useLayoutEffect(() => {
    if (!short || !reading) more.end();
  });
  const sinceHasResult = displayedSince.status === 'ok' || displayedSince.files.length > 0;
  const recheckingSince =
    displayedSince.status === 'changed' &&
    problem !== 'changed' &&
    (busy || (rechecked !== displayedSince.changeNonce && changedTries < 2));
  const sinceLoadingFirst =
    showingSince && !displayedSince.files.length && !sinceGone && (displayedSince.busy || recheckingSince);
  const sinceProblemStatus =
    displayedSince.status === 'changed' ? (problem === 'changed' ? 'changed' : 'unavailable') : displayedSince.status;
  const sinceProblem =
    showingSince &&
    !displayedSince.busy &&
    !recheckingSince &&
    !displayedSince.files.length &&
    (displayedSince.status === 'changed' ||
      displayedSince.status === 'refused' ||
      displayedSince.status === 'unavailable' ||
      displayedSince.status === 'failed' ||
      (displayedSince.status === 'idle' && displayedSince.stale));
  const sinceInlineProblem =
    !displayedSince.busy &&
    !recheckingSince &&
    (displayedSince.status === 'unavailable' ||
      displayedSince.status === 'failed' ||
      (displayedSince.status === 'changed' && problem !== 'changed'));
  const showWholeFiles = !showingSince || sinceGone;
  const activeFiles = showWholeFiles ? shown : sinceHasResult ? displayedSince.files : noFiles;

  /** Each correction goes where its line is now. The ones whose line does not show are over the files. */
  const own = desk.useAll(known.head);
  const anchorableOwn = useMemo(
    () => (linearSince ? own.filter((one) => isPoint(one) || one.line.now !== undefined) : own),
    [own, linearSince],
  );
  const found = useMemo(() => placed(anchorableOwn, activeFiles), [anchorableOwn, activeFiles]);
  const wholeFound = useMemo(() => (activeFiles === shown ? found : placed(own, shown)), [own, shown, activeFiles, found]);
  useLayoutEffect(() => {
    if (active) desk.follow(shown.length ? wholeFound : found, known.head);
  }, [active, desk, wholeFound, found, shown.length, known.head]);
  const showSwitch = canSince && (!!detail || shown.length > 0 || showingSince) && !(problem === 'refused' && !detail);
  const past = desk.useHandled(known.head);
  const handled = shown.length > 0 && past.length > 0 && <Handled items={past} desk={desk} pull={pull} head={known.head} files={shown} all={all} />;
  const adriftPoints = !holder ? own.filter(isPoint) : [];
  const when = told?.at && Date.parse(now) - Date.parse(told.at) > fresh ? dated('à', told.at, now) : '';
  const cleanTitle = stripBidi(known.title);
  return (
    <>
      <div className={cn('px-(--inset) text-base wrap-anywhere text-muted-foreground *:max-w-(--line) empty:hidden', holder ? 'pb-3' : 'pt-1 pb-4')}>
        {!holder && (
          <p title={cleanTitle} className="m-0 text-base font-medium text-foreground first-letter:uppercase">
            {pullHeading(cleanTitle).subject}
          </p>
        )}
        {problem && !stays && !source ? (
          <>
            <p role="status" className="m-0 text-base">
              {problem === 'changed' ? (
                'Un nouveau commit vient d’arriver. Il sera lu au prochain relevé.'
              ) : problem === 'refused' ? (
                'Cette PR n’est plus accessible ici.'
              ) : (
                <>
                  La lecture de cette PR a échoué.{' '}
                  <Button
                    variant="link"
                    className="border-0 p-0 text-base text-foreground"
                    aria-disabled={busy || stale}
                    during="Lecture…"
                    onClick={() => {
                      if (busy || stale) return;
                      setTries(0);
                      return load('detail', true);
                    }}
                  >
                    Réessayer
                  </Button>
                </>
              )}
            </p>
            {(problem === 'refused' || (holder && stale)) && <ToFiles pull={pull} />}
          </>
        ) : detail ? (
          !holder ? (
            <p className="appear m-0 text-base">
              {checksLine(detail.checks, when).map((part, i) =>
                typeof part === 'string' ? (
                  part
                ) : (
                  <Quoted key={i}>
                    <WebLink
                      href={part.url ?? undefined}
                      text={part.name}
                      label={`Ouvrir le contrôle ${part.name} dans le navigateur`}
                    />
                  </Quoted>
                ),
              )}
            </p>
          ) : (
            !shown.length && !reading && stale && <ToFiles pull={pull} />
          )
        ) : reading ? (
          <p role="status" className="m-0 text-base">
            Lecture en cours…
          </p>
        ) : (
          holder && <ToFiles pull={pull} />
        )}
      </div>
      {handled && (holder ? holder.handled && createPortal(handled, holder.handled) : <div className="px-(--inset) pb-6">{handled}</div>)}
      {adriftPoints.length > 0 && (
        <AdriftPoints
          items={adriftPoints}
          desk={desk}
          className="px-(--inset) pb-6"
          reason={(one) => (one.head !== known.head ? `posée sur ${one.head.slice(0, 7)}, image non affichée ici` : 'image non affichée ici')}
          moved={(one) => (one.head !== known.head ? `Posée sur ${one.head.slice(0, 7)}, l’image a changé` : undefined)}
        />
      )}
      {showSwitch && (
        <SinceSwitch
          ref={switcherRef}
          view={activeView}
          allCount={counted ? total : undefined}
          sinceCount={sinceHasResult ? displayedSince.total : undefined}
          onSwitch={switchView}
          allRef={allButtonRef}
          sinceRef={sinceButtonRef}
        />
      )}
      {sinceGone && <SinceGone />}
      {showingSince && !sinceGone && (
        <>
          {sinceLoadingFirst ? (
            <SinceLoading busy={displayedSince.busy || recheckingSince} />
          ) : sinceProblem ? (
            <SinceProblem
              status={sinceProblemStatus}
              stale={displayedSince.stale}
              busy={displayedSince.busy}
              onRetry={retrySince}
              toFiles={<ToFiles pull={pull} />}
            />
          ) : sinceHasResult ? (
            <>
              <SinceNotices rewritten={displayedSince.rewritten} truncated={displayedSince.truncated} />
              {(displayedSince.files.length > 0 || !displayedSince.busy) && (
                <Adrift
                  items={own.filter((one): one is LineCorrection => !isPoint(one) && !found.has(one.id))}
                  files={displayedSince.files}
                  all={false}
                  delta
                  desk={desk}
                />
              )}
              {displayedSince.files.length === 0 ? (
                <SinceEmpty
                  truncated={displayedSince.truncated}
                  allCount={counted ? total : undefined}
                  onShowAll={() => switchView('all', true)}
                />
              ) : (
                <>
                  <FileChanges
                    ref={change}
                    id={id}
                    compared={compared}
                    url={pull.url}
                    files={displayedSince.files}
                    total={displayedSince.total}
                    incomplete={displayedSince.truncated}
                    versionKey={wholeVersionOf}
                    leftChange={leftSinceChange}
                    first={first}
                    chosen={sinceFolds}
                    fold={foldSince}
                    active={active}
                    came={came}
                    next={sinceNext}
                    holder={holder}
                    head={known.head}
                    desk={desk}
                    corrects={corrects}
                    noRemoved={linearSince}
                    margin={holder?.margin}
                  />
                  {(displayedSince.more || sinceInlineProblem) && (
                    <div className="flex flex-wrap items-center gap-3 px-(--inset) pt-4">
                      {displayedSince.more && (
                        <>
                          <NextFiles
                            ref={sinceNext}
                            read={displayedSince.files.length}
                            className="phone:min-h-11"
                            aria-disabled={displayedSince.busy || displayedSince.stale}
                            during="Lecture…"
                            onClick={({ currentTarget }) => {
                              if (displayedSince.busy || displayedSince.stale) return;
                              sincePressed.current = currentTarget;
                              sincePrevCount.current = displayedSince.files.length;
                              return since.load();
                            }}
                          />
                          <span className="text-sm text-muted-foreground">
                            {figure(displayedSince.files.length)} fichiers sur {displayedSince.truncated ? 'au moins ' : ''}
                            {figure(displayedSince.total)}
                          </span>
                        </>
                      )}
                      {sinceInlineProblem && (
                        <SinceProblem
                          inline
                          status={sinceProblemStatus}
                          stale={displayedSince.stale}
                          busy={displayedSince.busy}
                          onRetry={retrySince}
                        />
                      )}
                    </div>
                  )}
                </>
              )}
            </>
          ) : null}
        </>
      )}
      {showWholeFiles && (
        <>
          {(shown.length > 0 || !reading) && <Adrift items={own.filter((one): one is LineCorrection => !isPoint(one) && !found.has(one.id))} files={shown} all={all} head={known.head} desk={desk} />}
          {staleFilesAt && (
            <p role="status" data-part="stale-files" className="m-0 px-(--inset) pb-2 text-xs text-muted-foreground">
              Fichiers de la base précédente, lus {dated('à', staleFilesAt, now)}.
            </p>
          )}
          {shown.length > 0 && (
            <FileChanges
              ref={change}
              id={id}
              compared={compared}
              url={pull.url}
              files={shown}
              total={total}
              first={first}
              chosen={folds.get(id)}
              fold={fold}
              active={active}
              came={came}
              next={next}
              holder={holder}
              head={known.head}
              desk={desk}
              corrects={corrects}
              margin={holder?.margin}
            />
          )}
          {counted && shown.length < counted.changed && !(holder && !shown.length && !reading && stale) && (
            <div className={cn('flex items-center gap-3 px-(--inset)', (shown.length > 0 || !holder) && 'pt-4', !shown.length && !holder && 'border-t')}>
              {!shown.length && reading && !more.some ? (
                <p role="status" className="m-0">
                  Lecture des fichiers…
                </p>
              ) : (
                <>
                  <NextFiles
                    ref={next}
                    read={shown.length}
                    className="phone:min-h-11"
                    aria-disabled={blocked}
                    during="Lecture…"
                    onClick={({ currentTarget }) => {
                      if (blocked) return;
                      pressed.current = currentTarget;
                      want(shown.length + 20);
                      setTries(0);
                      return more.wait();
                    }}
                  />
                  {shown.length > 0 && (
                    <span className="text-sm text-muted-foreground">
                      {shown.length} fichiers sur {counted.changed}
                    </span>
                  )}
                </>
              )}
            </div>
          )}
        </>
      )}
    </>
  );
}

/**
 * The PR of an agent, under its words: its state, its checks in one sentence, its files with their
 * changes. `opens` is how many files are unfolded at first, `title` is the one of the page. One line
 * and its link remain when the snapshot does not give the last commit, or when the daemon does not read a PR.
 * In a `holder` only its files show, or what keeps them from being read. Of a commit that is `past` nothing more is read.
 */
export function PullSection({
  scope,
  pull,
  opens,
  active,
  corrects,
  noCorrections,
  past,
  title,
  holder,
  source,
}: {
  scope: Scope;
  pull: SeenPull;
  opens: number;
  active: boolean;
  /** What the owner writes on its lines can leave for its agent. */
  corrects: boolean;
  /** Disconnects the sheet from the owner's corrections store (for a colleague's PR). */
  noCorrections?: boolean;
  past?: boolean;
  title: RefObject<HTMLElement | null>;
  holder?: Holder;
  source?: ReturnType<typeof usePull>;
}) {
  const heading = useId();
  const { item, activate, failure } = useWebLink(pull.url);
  const desk = correctionsOf(scope, noCorrections ? null : pull);
  const closed = desk.closed.use();
  /** While the owner writes on a line, the version that they read stays. The one that came shows once they leave the box. */
  const open = desk.open.useOf((one) => one?.id);
  const writes = active ? open : undefined;
  const [read, turn] = useState(pull.known);
  const behind = !!writes && !!read && read.head !== pull.known?.head;
  const known = behind ? read : pull.known;
  if (known !== read) turn(known);
  useEffect(() => {
    if (!behind) return;
    desk.behind.set(true);
    return () => desk.behind.set(false);
  }, [desk, behind]);
  /** The page leaves with the box in it: React tells no blur of that. */
  useEffect(() => {
    if (!active) return;
    return () => {
      const one = desk.open.get();
      if (one) desk.leave(one);
    };
  }, [desk, active]);
  const waits = desk.useWaiting();
  /** What has the focus in here. React tells no blur of what it takes off the page: it is still named then. */
  const held = useRef<HTMLElement>(null);
  const came = useRef<Came>({});
  const back = useRef<Back>(undefined);
  /** What leaves with the focus gives it to the title of the page, where the digits still answer. */
  const watch = useCallback(
    (section: HTMLElement) => {
      const give = () => {
        if (!held.current || held.current.isConnected) return;
        held.current = null;
        if (document.activeElement === document.body) title.current?.focus({ preventScroll: true });
      };
      const changes = new MutationObserver(give);
      changes.observe(section, { childList: true, subtree: true });
      return () => {
        changes.disconnect();
        queueMicrotask(give);
      };
    },
    [title],
  );
  return (
    <section
      ref={watch}
      data-part="agent-pull"
      data-pull={identity(pull)}
      aria-labelledby={holder ? undefined : heading}
      onFocus={({ target }) => {
        held.current = target;
      }}
      onBlur={({ target }) => {
        /** Behind another window it keeps the focus. */
        if (target === document.activeElement) return;
        held.current = null;
        came.current.keys = undefined;
      }}
      className={cn('-mx-(--inset)', !holder && 'border-t pb-6')}
    >
      {!holder && (
        <div className="flex items-center gap-3 px-(--inset) pt-4">
          <h3 id={heading} className="m-0 shrink-0 text-base font-semibold">
            PR {pull.number}
          </h3>
          <p className="m-0 flex min-w-0 items-center gap-2 text-sm">
            <Dot tone={pull.tone} />
            {pull.state}
          </p>
          {item && (
            <Button
              variant="ghost"
              role="link"
              aria-label={`Ouvrir la PR ${pull.number} sur GitHub`}
              className="-my-1 -mr-3 ml-auto shrink-0 phone:min-h-11"
              onClick={activate}
            >
              GitHub
              <ArrowUpRight aria-hidden className="size-4" />
            </Button>
          )}
        </div>
      )}
      {failure && <div className="px-(--inset) pt-1">{failure}</div>}
      {known && scope.board.desktop.personalDetail ? (
        <KnownPull
          key={identity(pull) + '@' + known.head}
          scope={scope}
          pull={pull}
          known={known}
          opens={opens}
          active={active}
          holder={holder}
          desk={desk}
          writes={writes}
          behind={behind || !!past}
          corrects={corrects && !closed}
          held={held}
          came={came}
          back={back}
          title={title}
          source={source}
        />
      ) : (
        <>
          {!holder && waits.some(isPoint) && (
            <AdriftPoints
              items={waits.filter((one): one is PointCorrection => isPoint(one))}
              desk={desk}
              className="px-(--inset) pt-4"
              reason={(one) => `posée sur ${one.head.slice(0, 7)}, image non affichée ici`}
            />
          )}
          {waits.some((one) => !isPoint(one)) && (
            <div className="pt-4">
              <Adrift items={waits.filter((one): one is LineCorrection => !isPoint(one))} files={[]} all={false} desk={desk} />
            </div>
          )}
        </>
      )}
    </section>
  );
}
