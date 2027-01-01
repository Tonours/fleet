import { usePoll } from './pollClock';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated, dateLabel } from './board';
import { DecidedLine } from './Decided';
import { isSheet, type Cursor, type Desktop, type Scope, type Space } from './desktop';
import {
  decidedOf,
  exchange,
  movedOf,
  type Decided,
  type Return,
  type ReturnCategory,
  type ReturnPage,
  type WireSpace,
} from './dialogue';
import { point, shortName, wholeName } from './names';
import type { Asked, Listed } from './opening';
import { presses } from './presses';

type Saved = Return & { cursor: Cursor; read?: boolean; lists?: Listed };

const wireSpace = (space: Space): WireSpace => (space === 'personal' || space === 'reviews' ? space : 'feed');

const categories: Record<ReturnCategory, string> = {
  relaunch: 'Relance acceptée, résultat non vérifié',
  approved: 'Proposition approuvée',
  rejected: 'Proposition refusée',
  settled: 'Proposition traitée, effet non vérifié',
  answered: 'Question répondue',
  resolved: 'Marqué résolu, résultat non vérifié',
  decision: 'Décision modifiée',
  progress: 'Progrès enregistré',
  failure: 'Échec enregistré',
  update: 'Nouvelle de mission',
  unclassified: 'Action non classée',
};

/** Older daemons called every Fleet action a repair. Nothing they recorded proves one. */
function prudent(text: string) {
  if (text.length > 300 || !text.startsWith('Depuis ta dernière lecture, ') || !text.endsWith('.'))
    return 'Activité passée, résultat non vérifié.';
  return text.replace(/(\d+) (souci réglé|soucis réglés) par Fleet/g, (_, n: string) =>
    `${n} ${n === '1' ? 'action' : 'actions'} de Fleet, résultat non vérifié`,
  );
}

/** A page must stay inside the interval this read asked for. */
function fits(page: ReturnPage, from: number, cursor: Cursor) {
  const { through } = page;
  const facts = page.groups.flatMap((group) => group.facts);
  const sequences = new Set(facts.map((fact) => fact.seq));
  return (
    page.version === 1 &&
    page.from === from &&
    page.shown === facts.length &&
    page.shown === sequences.size &&
    page.shown <= page.total &&
    page.shown <= 20 &&
    (page.shown === 0 || !!page.summary?.trim()) &&
    page.hasMore === (page.shown < page.total) &&
    (!page.hasMore || (page.shown === 20 && sequences.has(through.seq))) &&
    through.epoch === cursor.epoch &&
    through.seq >= from &&
    through.seq <= cursor.seq &&
    (page.hasMore ? through.seq < cursor.seq : through.seq === cursor.seq && through.witness === cursor.witness) &&
    facts.every((f) => f.seq > from && f.seq <= through.seq && Object.hasOwn(categories, f.category))
  );
}

/**
 * What happened since the last mark (ADR-0047). A daemon that sends what moved and what was decided gives
 * `lists`: undefined while they are read for the first time, null when they cannot be. Then `summary` is the
 * card of an older daemon, which only its « Lu » marks: typing or scrolling never dismisses it. When a later
 * reading fails the last lists stay, `late` says where they end, and `summary` that they could not be read.
 */
export function useReturn(
  scope: Scope & { retry: () => void },
  space: Space,
  asked: Asked,
  openDecided: (decided: Decided) => void,
  watching = isSheet(space),
) {
  const poll = usePoll(watching);
  const [visit, setVisit] = useState(0);
  const [retries, again] = useState(0);
  const [pressed] = useState(presses);
  const [returning, setReturning] = useState<Desktop>();
  const [preview, setPreview] = useState<Saved>();
  const [problem, setProblem] = useState(false);
  const [opened, setOpened] = useState<number>();
  // It changes column with the width of the window, and stays as it was.
  const [unfolded, unfold] = useState(false);
  const recapRoot = useRef<HTMLDivElement>(null);
  const readButton = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);
  const details = useRef<HTMLDetailsElement>(null);
  const positions = useRef(new Map<WireSpace, Saved>());
  const pending = useRef(new Set<WireSpace>());
  const reading = useRef(false);
  const alive = useRef(true);
  const here = useRef<WireSpace>(wireSpace(space));
  const current = useRef(scope);
  current.current = scope;
  const mapped = wireSpace(space);
  const waiting = returning === scope.board.desktop;
  const enabled = scope.board.desktop.dialogue && !scope.disabled;

  useEffect(() => {
    alive.current = true;
    function enter() {
      if (document.visibilityState === 'visible') {
        setVisit((v) => v + 1);
        setReturning(current.current.board.desktop);
        current.current.retry();
      }
    }
    window.addEventListener('focus', enter);
    document.addEventListener('visibilitychange', enter);
    return () => {
      alive.current = false;
      window.removeEventListener('focus', enter);
      document.removeEventListener('visibilitychange', enter);
    };
  }, []);

  useLayoutEffect(() => {
    here.current = mapped;
    if (mapped !== 'feed')
      setPreview((p) => (p?.read ? { ...p, summary: null, decided: undefined, read: false } : p));
  }, [mapped]);

  useEffect(() => {
    if (!enabled) {
      if (!current.current.board.desktop.dialogue) {
        positions.current.clear();
        setPreview(undefined);
      }
      return pressed.end();
    }
    if (waiting) return;
    const { board } = current.current;
    const { cursor } = board.desktop.feed;
    const saved = positions.current.get(mapped);
    if (mapped === 'feed' && saved?.summary && !saved.lists) return pressed.end();
    let active = true;
    reading.current = true;
    exchange(current.current, 'read', { cursor, space: mapped, mark: false })
      .then((result) => {
        if (!active || pending.current.has(mapped)) return;
        if (result.page && !fits(result.page, result.from, cursor)) throw 'invalid';
        const { from } = result;
        const decided = decidedOf(result.decided);
        const moved = movedOf(result.moved, from, cursor);
        const lists = moved && decided && { board, moved, decided, from, cursor, ...asked };
        const read = { ...result, decided, cursor, lists };
        positions.current.set(mapped, read);
        if (mapped === 'feed') {
          setProblem(false);
          setPreview((p) =>
            p?.read && !read.summary ? { ...read, summary: p.summary, decided: p.decided, read: true } : read,
          );
        }
      })
      .catch((error) => {
        if (active && error !== 'refused' && mapped === 'feed') setProblem(true);
      })
      .finally(() => {
        if (!active) return;
        reading.current = false;
        pressed.end();
      });
    return () => {
      active = false;
      reading.current = false;
    };
  }, [enabled, mapped, visit, waiting, retries, asked.raised, asked.visit]);

  const lists = preview?.lists ?? (enabled && !preview && !problem ? undefined : null);
  const { epoch, seq, witness } = scope.board.desktop.feed.cursor;
  const behind =
    !!lists && (lists.cursor.epoch !== epoch || lists.cursor.seq !== seq || lists.cursor.witness !== witness);
  /** The lists follow the journal. A slow reading ends before the next one starts. */
  useEffect(() => {
    if (!lists || reading.current) return;
    if (behind || problem || lists.raised !== asked.raised || lists.visit !== asked.visit) again((n) => n + 1);
  }, [poll]);

  function reread() {
    // An explicit read can use the current cursor even during a window refresh.
    setReturning(undefined);
    again((n) => n + 1);
  }

  /** Marks what a reading showed. If it fails, the next opening covers the same interval. */
  function mark({ cursor, from, moved: { through } }: Listed) {
    pending.current.add('feed');
    exchange(scope, 'read', { cursor, space: 'feed', mark: true, from, through })
      .then(reread, () => {})
      .finally(() => {
        pending.current.delete('feed');
      });
  }

  function acknowledge() {
    const saved = positions.current.get(mapped);
    if (!enabled || scope.board.paused || !saved || (saved.from === saved.cursor.seq && !saved.summary))
      return;
    if (pending.current.has(mapped)) return;
    const page = saved.page;
    if (page?.hasMore && opened !== page.through.seq) return;
    pending.current.add(mapped);
    const through = page ? { through: page.through } : {};
    return exchange(scope, 'read', { cursor: saved.cursor, space: mapped, mark: true, from: saved.from, ...through })
      .then((result) => {
        if (!alive.current) return;
        if (page && (
          result.from !== saved.from ||
          !result.page ||
          !fits(result.page, saved.from, saved.cursor) ||
          result.page.through.seq !== page.through.seq ||
          result.page.through.witness !== page.through.witness
        )) throw 'invalid';
        const until = page ? page.through.seq : saved.cursor.seq;
        const done = { ...saved, from: until, summary: null, page: undefined, archive: result.archive };
        positions.current.set(mapped, done);
        if (mapped === 'feed') {
          restoreFocus.current = document.activeElement === readButton.current;
          setPreview({ ...done, summary: page ? page.summary : saved.summary, read: true });
          setProblem(false);
        }
        if (page?.hasMore) reread();
      })
      .catch((error) => {
        if (!alive.current || error === 'refused') return;
        positions.current.delete(mapped);
        if (mapped === 'feed') setProblem(true);
      })
      .finally(() => {
        pending.current.delete(mapped);
      });
  }

  /** The lists take the place of the card. */
  const card = lists ? undefined : preview;
  const read = !!card?.read;
  const archive = card?.archive ?? [];
  const page = read ? undefined : card?.page;
  // Prioritize affected subjects without changing the order or boundary of their facts.
  const groups = [...(page?.groups ?? [])];
  const failed = (group: (typeof groups)[number]) => group.facts.some((fact) => fact.category === 'failure');
  groups.sort((a, b) => Number(failed(b)) - Number(failed(a)));
  useLayoutEffect(() => {
    if (!restoreFocus.current) return;
    restoreFocus.current = false;
    if (read && (document.activeElement === readButton.current || document.activeElement === document.body)) {
      (details.current?.querySelector('summary') ?? recapRoot.current)?.focus({ preventScroll: true });
    }
  }, [read]);
  const headline = page ? page.summary : (card?.summary ?? null);
  const partial = page?.hasMore ? page : undefined;
  const last = partial && groups.flatMap((g) => g.facts).find((f) => f.seq === partial.through.seq);
  const until = last ? dated('jusqu’à', last.at, poll.at) : '';
  const blocked = !!partial && opened !== partial.through.seq;
  const detailed = problem || groups.length > 0 || archive.length > 0;
  const bound = partial?.through.seq;
  useEffect(() => {
    if (bound !== undefined && details.current?.open) setOpened(bound);
  }, [bound]);
  const hasContent = problem || !!headline || archive.length > 0;
  const title = problem
    ? 'Depuis ton retour · Reprise à vérifier'
    : headline
      ? `Depuis ton retour · ${prudent(headline).replace(/^Depuis ta dernière lecture,\s*/i, '')}`
      : `Reprises précédentes (${archive.length})`;
  const decided = card?.decided;
  const recap = hasContent ? (
    <div
      ref={recapRoot}
      tabIndex={-1}
      data-part={problem ? 'return-error' : headline ? 'return' : 'recaps-bar'}
      className="mb-3 rounded-xl px-2.5 py-1 short:mb-1 short:py-0.5"
    >
      <div className="flex flex-wrap items-center gap-2 has-[details[open]]:items-start">
        <div className="min-w-0 flex-1 basis-[min(10rem,100%)]">
          {detailed ? (
            <Disclosure
              ref={details}
              item
              className="border-0 py-0"
              summary={title}
              open={unfolded}
              onToggle={(event) => {
                unfold(event.currentTarget.open);
                if (event.currentTarget.open && partial) setOpened(partial.through.seq);
              }}
            >
              <div className="space-y-1.5 pt-2 text-sm text-muted-foreground">
                {problem && (
                  <StatusLabel as="p" tone="warning" role="status">
                    Reprise à vérifier.
                  </StatusLabel>
                )}
                {partial && (
                  <p data-part="return-range" className="m-0 text-sm/5 text-foreground">
                    {partial.shown} premiers faits sur {partial.total}
                    {last && (
                      <>
                        {' '}· <time dateTime={last.at}>{until}</time>
                      </>
                    )}
                    {point(until)} Lu ne couvre que ces faits.
                  </p>
                )}
                {page?.gap && <p className="m-0 text-sm/5">Une partie de l’historique manque à ce relevé.</p>}
                {groups.map((group) => (
                  <div key={group.key} data-part="return-subject" className="space-y-0.5">
                    <p className="m-0 font-medium text-foreground" title={wholeName(group.label, scope.board)}>
                      {shortName(group.label, scope.board)}
                    </p>
                    <ul className="m-0 list-none space-y-0.5 p-0">
                      {group.facts.map((fact) => (
                        <li key={fact.seq} data-category={fact.category} className="text-sm">
                          <time dateTime={fact.at}>{dateLabel(fact.at, poll.at)}</time> ·{' '}
                          {fact.category === 'failure' ? (
                            <StatusLabel tone="destructive">{categories[fact.category]}</StatusLabel>
                          ) : (
                            (categories[fact.category] ?? categories.unclassified)
                          )}
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
                {groups.length > 0 && (
                  <p className="m-0 pt-1 text-sm/5">Ce relevé ne précise ni qui reprend la main ni quand vérifier la suite.</p>
                )}
                {archive.length > 0 && (
                  <div data-part="recaps" className="space-y-1 border-t border-border pt-2">
                    <p className="m-0 text-xs font-medium text-muted-foreground">Reprises précédentes</p>
                    {archive.map((item, i) => (
                      <p key={i} className="m-0 text-xs/5">
                        <time>{dateLabel(item.at, poll.at)}</time> · {prudent(item.text)}
                      </p>
                    ))}
                  </div>
                )}
              </div>
            </Disclosure>
          ) : (
            <p className="m-0 py-2 text-sm/5 text-foreground">{title}</p>
          )}
        </div>
        {problem ? (
          <Button
            variant="ghost"
            className="h-7 px-2.5 text-xs"
            during="Lecture…"
            onClick={() => {
              reread();
              return pressed.wait();
            }}
          >
            Recharger
          </Button>
        ) : headline ? (
          <>
            {blocked && (
              <span id="return-hint" className="text-xs text-muted-foreground">
                Ouvre le détail pour valider ces {partial.shown} faits.
              </span>
            )}
            <div className="ml-auto grid shrink-0 items-center justify-items-end *:[grid-area:1/1]">
              <Button
                ref={readButton}
                data-action="read"
                data-item={detailed || read ? undefined : ''}
                variant="ghost"
                className={cn('h-7 px-2.5 text-xs', read && 'invisible')}
                disabled={!enabled || scope.board.paused || blocked}
                aria-describedby={blocked ? 'return-hint' : undefined}
                onClick={acknowledge}
              >
                Lu
              </Button>
              <span aria-live="polite" className={cn('text-xs text-muted-foreground', !read && 'invisible')}>
                Marqué comme lu
              </span>
            </div>
          </>
        ) : null}
      </div>
      {decided && <DecidedLine decided={decided} open={() => openDecided(decided)} />}
    </div>
  ) : null;

  // Only mark the shown lists as late once the journal cursor advances past them (`behind`):
  // while the cursor matches, the shown lists are still the present (covered by moved.spec.ts),
  // and `problem` still triggers automatic retries on subsequent polls above.
  return {
    summary: recap,
    lists,
    late: problem && behind ? lists?.board.at : undefined,
    decided: preview ? (preview.decided ?? null) : undefined,
    decidedBoard: preview?.lists?.board,
    decidedProblem: problem,
    reread,
    mark,
  };
}
