import { ArrowUpRight } from 'lucide-react';
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { Dot } from '#components/dot';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated, lateHour } from './board';
import { label, memberPull, type AgentPull, type Member, type Reading, type Scope } from './desktop';
import { statusText } from './facts';
import { filesRead } from './filesRead';
import { capital, pullHeading } from './names';
import { usePoll } from './pollClock';
import { presses } from './presses';
import { checksLine, madeByTool, rowsOf, versionOf } from './pull';
import { FileChanges, NextFiles, type Came, type Holder } from './PullFiles';
import { identity } from './requests';
import { usePull } from './usePull';
import { useWebLink, WebLink } from './WebLink';

type SeenPull = AgentPull & {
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
  /** Merged or closed, its state is enough, even while « Mes PR » still lists it. */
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

/** The way to its files where Fleet does not read them. */
export const ToFiles = ({ pull: { number, url } }: { pull: { number: number; url: string } }) => (
  <p className="m-0">
    <WebLink href={`${url}/files`} text="Lire ses fichiers sur GitHub" label={`Lire les fichiers de la PR ${number} sur GitHub`} />
  </p>
);

/** Its key holds the commit, so another PR or another commit starts from nothing. */
function KnownPull({
  scope,
  pull,
  known,
  opens,
  active,
  past,
  holder,
  held,
  came,
}: {
  scope: Scope;
  pull: SeenPull;
  known: NonNullable<SeenPull['known']>;
  opens: number;
  active: boolean;
  past?: boolean;
  holder?: Holder;
  held: RefObject<HTMLElement | null>;
  came: RefObject<Came>;
}) {
  const { page, files, busy, stale, problem, valid, unread, load } = usePull(scope, { ...pull, head: known.head }, past);

  const asked = useRef<string>(undefined);
  const askedAt = useRef(0);
  /** How many files the owner asked for. They are read 20 at a time, and all of them again when the base moved. */
  const [wanted, want] = useState(20);
  const short = !page?.detail || files.length < Math.min(wanted, page.detail.changed);
  const [tries, setTries] = useState(0);
  const reads = active && !stale;
  /** A snapshot that brings nothing new moves this clock alone. */
  const { at: now } = usePoll(reads);
  const due = reads && !!page?.detail && short && !problem && (files.length > 0 || tries < 2);
  useEffect(() => {
    if (!active) asked.current = undefined;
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

  /** What was read stays in its place until all that replaces it has come. Another commit takes it away at once. */
  const [{ page: before, files: shown }, show] = useState({ page, files });
  const told = page ?? before;
  const detail = told?.detail;
  /** The files that show go with the reading that counted them. */
  const counted = shown.length ? before?.detail : detail;
  /** The base moved twice while they were read: the ones of before would hide the way to the new ones. */
  const lost = !!page?.detail && !busy && !files.length && tries > 1 && !!counted && shown.length >= counted.changed;
  if ((!short || problem === 'changed' || lost) && (page !== before || files !== shown)) {
    show({ page, files });
    if (!lost) setTries(0);
  }

  const id = identity(pull);
  const compared = `${known.head} ${counted?.baseBranch}`;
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
  const [first, widen] = useState(opens);
  if (opens > first) widen(opens);

  const change = useRef<HTMLElement>(null);
  const next = useRef<HTMLButtonElement>(null);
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

  const reading = busy || unread || due;
  const blocked = reading || stale || !!problem;
  /** The press on the next files: the ones that are read again by themselves are nobody's press. */
  const [more] = useState(presses);
  useLayoutEffect(() => {
    if (!short || !reading) more.end();
  });
  const when = told?.at && Date.parse(now) - Date.parse(told.at) > fresh ? dated('à', told.at, now) : '';
  return (
    <>
      <div className={cn('px-(--inset) text-base wrap-anywhere text-muted-foreground *:max-w-(--line) empty:hidden', holder ? 'pb-3' : 'pt-1 pb-4')}>
        {!holder && (
          <p title={known.title} className="m-0 text-base font-medium text-foreground first-letter:uppercase">
            {pullHeading(known.title).subject}
          </p>
        )}
        {problem ? (
          <p role="status" className="m-0 text-base">
            {problem === 'changed' ? (
              'Un nouveau commit vient d’arriver. Il sera lu au prochain relevé.'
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
        ) : detail ? (
          !holder && (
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
          )
        ) : reading ? (
          <p role="status" className="m-0 text-base">
            Lecture en cours…
          </p>
        ) : (
          holder && <ToFiles pull={pull} />
        )}
      </div>
      {shown.length > 0 && (
        <FileChanges
          ref={change}
          id={id}
          compared={compared}
          url={pull.url}
          files={shown}
          total={Math.max(shown.length, counted?.changed ?? 0)}
          first={first}
          chosen={folds.get(id)}
          fold={fold}
          active={active}
          came={came}
          next={next}
          holder={holder}
        />
      )}
      {counted && shown.length < counted.changed && (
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
  past,
  title,
  holder,
}: {
  scope: Scope;
  pull: SeenPull;
  opens: number;
  active: boolean;
  past?: boolean;
  title: RefObject<HTMLElement | null>;
  holder?: Holder;
}) {
  const heading = useId();
  const { item, activate, failure } = useWebLink(pull.url);
  const { known } = pull;
  /** What has the focus in here. React tells no blur of what it takes off the page: it is still named then. */
  const held = useRef<HTMLElement>(null);
  const came = useRef<Came>({});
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
      {known && scope.board.desktop.personalDetail && (
        <KnownPull
          key={identity(pull) + '@' + known.head}
          scope={scope}
          pull={pull}
          known={known}
          opens={opens}
          active={active}
          past={past}
          holder={holder}
          held={held}
          came={came}
        />
      )}
    </section>
  );
}
