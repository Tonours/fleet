import { usePoll } from './pollClock';
import { memberState } from './facts';
import { decisionTitle, missionDisplay, missionTitle, QuestionHeading, watchdog } from './Titles';
import { MissionDesk } from './MissionDesk';
import { activeMissions, kinds } from './activity';
import { Fragment, useMemo, useEffectEvent, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { compareQuestions, dateLabel, dayLabel, failureOf, failures, type Question } from './board';
import { Decision, type DeskReturn } from './Decision';
import type { Draft } from './decisions';
import { DecisionDesk } from './DecisionDesk';
import { sentence } from './Work';
import {
  bySeq,
  groupEntries,
  label,
  type Cursor,
  type Discuss,
  type Entry,
  type FeedPage,
  type Reading,
  type Scope,
} from './desktop';

function memberIds(q: Question) {
  return q.members?.length ? q.members : q.id ? [q.id] : [];
}

type Decide = (id: string) => void;
type Choice = {
  writeAgent?: import('./AgentDialogue').WriteAgent;
  committed: string[];
  summary?: ReactNode;
  archive?: ReactNode;
  editor?: {
    returned?: DeskReturn;
    cleaned: number;
    idle: boolean;
    scope: Scope;
    memory: Map<string, Draft>;
  };
  /** The decision shown first, kept through refreshes. */
  picked?: Question;
  pick: (q?: Question) => void;
};

function Priority({
  measureDesk,
  board,
  disabled,
  discuss,
  decide,
  picked,
  summary,
  below,
  editor,
  writeAgent,
  committed,
  pick,
}: {
  measureDesk: () => void;
  board: Reading;
  disabled: boolean;
  discuss: Discuss;
  decide: Decide;
  below: ReactNode;
} & Choice) {
  const { at } = usePoll();
  // A clock tick can wrap a counter without rendering the parent Feed.
  useLayoutEffect(measureDesk);
  const { questions, blocked, trust, proposals, unknown } = board.needsYou;
  const items = useMemo(() => [...questions.items].sort(compareQuestions), [questions.items]);
  const first =
    items.find((q) => q.id && q.id === picked?.id) ??
    items.find((q) => picked && memberIds(q).some((id) => memberIds(picked).includes(id))) ??
    items[0];
  useLayoutEffect(() => {
    pick(first);
  }, [first, pick]);
  const mission = board.desktop.missions.find(
    (m) => first?.id && memberIds(first).some((id) => m.decisions.includes(id)),
  );
  const recorded = !!first?.id && committed.includes(first.id);
  const answerable = !!(!recorded && first?.actionable && first.id && board.desktop.decisions);
  const advice = first?.options?.find((o) => o.key === first.recommended)?.label || first?.recommendedText;
  const missions = board.desktop.missionActivity
    ? activeMissions(board.desktop.missions, Date.parse(at))
    : [];
  const remaining = [
    ...missions.flatMap(({ mission, active }) => active.flatMap((agent) =>
      (agent.work?.dependencies ?? []).filter((dep) => dep.kind === 'owner' && !items.some((q) => memberIds(q).includes(dep.target)))
        .map((dep) => missionTitle(mission.name) + ' · ' + (agent.pane?.agent || missionTitle(agent.slug)) + ' · ' + dep.reason),
    )),
    ...unknown.items.map((item) => 'Résultat à vérifier · ' + item.summary),
    ...proposals.items.map((item) => item.agent + ' · ' + item.summary),
    ...blocked.items.map((item) => item.name + ' attend ton aide'),
    ...trust.items.map((item) => item.project + ' · Accès à vérifier'),
  ];
  const incomplete = disabled || questions.more > 0 || board.sources.some((s) => s.stale) ||
    (board.desktop.missionActivity && board.desktop.moreLive > 0);
  const attention = remaining.length > 0 || board.desktop.hidden > 0 ||
    [unknown, proposals, blocked, trust].some(page => page.more > 0);
  const rows = !first && !incomplete && !attention ? missions : [];
  const notices = (
    <>
      {questions.more > 0 && <p data-anchor>{questions.more} autres décisions dans Fleet.</p>}
      {remaining.length > 0 && (
        <Disclosure
          data-anchor
          item
          className="mt-5 rounded-lg border border-border bg-surface-subtle/60 px-3.5 py-0.5 open:pb-2.5"
          summary={
            <>
              {remaining.length} point{remaining.length > 1 ? 's' : ''} à vérifier dans Fleet
            </>
          }
        >
          {remaining.map((v, i) => (
            <p key={i} className="text-sm text-foreground">
              {v}
            </p>
          ))}
        </Disclosure>
      )}
      {board.desktop.hidden > questions.more && (
        <p data-anchor>{board.desktop.hidden - questions.more} signalements hors du relevé.</p>
      )}
    </>
  );
  const trailing = (
    <>
      {notices}
      {below}
    </>
  );
  return (
    <>
      {/* Keep MissionDesk mounted across temporary partial readings so selection, collapse and scroll return. */}
      <MissionDesk
        board={board}
        writeAgent={writeAgent}
        scope={editor?.scope}
        at={at}
        rows={rows}
        discuss={discuss}
        summary={summary}
        below={trailing}
      />
      {!first && !rows.length && (
        <>
          {summary}
          <h1 data-anchor>
            {incomplete ? 'Dernier état connu' : attention ? 'À vérifier' : 'Aucune décision en attente'}
          </h1>
          {trailing}
        </>
      )}
      {first && (
        <DecisionDesk
          board={board}
          summary={summary}
          interactive={!!board.desktop.decisions}
          editing={recorded || !!(answerable && editor)}
          items={items}
          more={questions.more}
          selected={first}
          select={pick}
          mission={mission}
          at={at}
          below={trailing}
        >
          {recorded ? (
            <>
              <h1 className={decisionTitle}>Réponses enregistrées pour la version envoyée</h1>
              <p>Le relevé n’est pas encore à jour. D’autres questions peuvent rester ouvertes.</p>
            </>
          ) : answerable && editor ? (
            <Decision
              key={editor.cleaned + ':' + first.id}
              {...editor}
              id={first.id!}
              open={decide}
              inline={first.text}
            />
          ) : (
            <>
              <StatusLabel as="p" tone="attention" className="m-0 font-semibold">
                {watchdog(first.text) ? 'À vérifier' : 'À décider'}
              </StatusLabel>
              <QuestionHeading text={first.text} />
              {advice && <p className="max-w-[62ch] text-sm text-foreground">Je recommande « {advice} ».</p>}
            </>
          )}
          <div className="mt-3 flex flex-wrap items-center gap-2">
            {answerable && (
              <Button
                data-action="decide"
                variant={editor ? 'ghost' : 'default'}
                onClick={() => decide(first.id!)}
              >
                Répondre{(first.members?.length ?? 0) > 1 ? ' · ' + first.members!.length + ' questions' : ''}
              </Button>
            )}
            {mission && (
              <Button
                data-action="discuss"
                variant={answerable ? 'ghost' : 'default'}
                onClick={() => discuss(mission.id, mission.name)}
              >
                En parler
              </Button>
            )}
          </div>
        </DecisionDesk>
      )}
    </>
  );
}

const events: Record<string, string> = {
  approved: 'PR approuvée',
  ready: 'PR prête',
  feedback: 'Retour de review',
  red: 'Vérifications en échec',
  conflict: 'Conflit',
  ended: 'PR clôturée',
};

function eventText(entry: Entry) {
  if (entry.kind !== 'event') return entry.text || entry.subject;
  if (entry.text === 'thread') return entry.subject.startsWith('order:') ? 'Un ordre t’attend' : 'Mission en échec';
  const detail = events[entry.text] ?? entry.text;
  return [detail, entry.subject.slice(0, 200)].filter(Boolean).join(' · ');
}

function News({
  entries,
  mission,
  board,
  id,
  discuss,
}: {
  entries: Entry[];
  mission?: Reading['desktop']['missions'][number];
  board: Reading;
  id: string | null;
  discuss: Discuss;
}) {
  const row = entries[0];
  const incomplete = entries.some(
    (e) => (e.thread ? board.desktop.feed.links[e.thread]?.incomplete : undefined) ?? e.incomplete,
  );
  const title = mission?.name || row.slug || row.project || kinds[row.kind] || 'Activité';
  const displayTitle = mission ? missionDisplay(mission, board).title : missionTitle(title);
  const sessionFailed = row.kind === 'session' && /failed|error/i.test(row.text);
  const rawSubject = sessionFailed
    ? 'Session en échec · ' + row.text
    : row.kind === 'session' || row.kind === 'ci'
      ? kinds[row.kind]
      : eventText(row) || kinds[row.kind] || row.kind;
  const subject =
    rawSubject.trim().toLowerCase() === displayTitle.trim().toLowerCase() ? '' : rawSubject;
  return (
    <article data-anchor data-seq={row.seq}>
      <Disclosure
        className="border-0"
        item
        summary={
          <>
            <span className="flex flex-wrap items-baseline justify-between gap-x-5 gap-y-1">
              <strong>{displayTitle}</strong>
              <span className="flex items-baseline gap-3 text-xs tabular-nums">
                {entries.length > 1 && <small>{entries.length} événements</small>}
                <time dateTime={row.at}>{dateLabel(row.at, board.at)}</time>
              </span>
            </span>
            {(subject || incomplete) && (
              <span className={sentence}>
                {sessionFailed ? (
                  <StatusLabel badge tone="destructive">
                    {subject}
                  </StatusLabel>
                ) : (
                  subject
                )}
                {incomplete && (
                  <small>{subject ? ' · ' : ''}Contexte de mission incomplet</small>
                )}
              </span>
            )}
          </>
        }
      >
        {entries.map((e) => (
          <p key={e.seq} data-event={e.seq}>
            <time>{dateLabel(e.at, board.at)}</time> · {kinds[e.kind] || e.kind} · {eventText(e)}
          </p>
        ))}
        {mission?.members.map((m) => (
          <p key={m.id}>
            {m.pane?.agent || missionTitle(m.slug)} · {memberState(m, board).text}
            {m.pr && (
              <>
                {' '}
                · PR #{m.pr.number} · {label(m.pr.state)}
              </>
            )}
          </p>
        ))}
        {id && (
          <Button
            data-action="discuss"
            variant="outline"
            onClick={() => discuss(id, title, row.thread ?? undefined, row.root ?? undefined)}
          >
            En parler
          </Button>
        )}
      </Disclosure>
    </article>
  );
}

type ReadContext = RefObject<{ cursor?: Cursor; threads?: string[] }>;
type FeedProps = Scope &
  Choice & {
    decide: Decide;
    discuss: Discuss;
    /** Open the general conversation. */
    talk: () => void;
    context: ReadContext;
    retry: () => void;
    active: boolean;
  };
const windowSize = 200;

export function Feed({
  board,
  decide,
  target,
  disabled,
  stop,
  discuss,
  talk,
  context,
  retry,
  active,
  picked,
  summary,
  archive,
  editor,
  writeAgent,
  committed,
  pick,
}: FeedProps) {
  const journal = useRef<HTMLHeadingElement>(null);
  const deskHeight = useRef(0);
  // A snapshot anchors the journal during its commit. The private question and
  // its previews can still grow independently after that commit, including on return.
  useLayoutEffect(() => {
    const section = journal.current?.parentElement;
    const main = section?.closest('main');
    if (!active || !main || !section) return;
    let desk: Element | null;
    const resize = new ResizeObserver(() => {
      if (!desk) return;
      const box = desk.getBoundingClientRect();
      if (main.scrollTop > 0 && box.top + deskHeight.current <= main.getBoundingClientRect().top + 1)
        main.scrollTop += box.height - deskHeight.current;
      deskHeight.current = box.height;
    });
    const observe = () => {
      const current = section.querySelector('[data-part=priority]');
      if (desk === current) return;
      resize.disconnect();
      desk = current;
      if (desk) {
        deskHeight.current = desk.getBoundingClientRect().height;
        resize.observe(desk);
      }
    };
    observe();
    const changes = new MutationObserver(observe);
    changes.observe(section, { childList: true });
    return () => { changes.disconnect(); resize.disconnect(); };
  }, [active]);
  function measureDesk() {
    // Snapshot errors and acknowledgement commits also anchor the journal
    // without replacing the board. Only later, independent growth needs compensation.
    if (!active) return;
    const desk = journal.current?.parentElement?.querySelector('[data-part=priority]');
    if (desk) deskHeight.current = desk.getBoundingClientRect().height;
  }
  const head = board.desktop.feed;
  const [rows, setRows] = useState(() => bySeq(head.events));
  const [older, setOlder] = useState(head.older);
  const [truncated, setTruncated] = useState(head.truncated);
  const [message, setMessage] = useState('');
  const [pending, setPending] = useState(false);
  const alive = useRef(true);
  const visible = useRef(active);
  useLayoutEffect(() => {
    visible.current = active;
  }, [active]);
  const busy = useRef(false);
  const bottom = useRef<HTMLButtonElement>(null);
  const initial = useRef(head.cursor.seq);
  const seenHead = useRef(head.cursor.seq);
  const lastAuto = useRef<string>('');
  const pendingAnchor = useRef<{ seq: string; top: number } | null>(null);
  const highest = rows[0]?.seq ?? initial.current;
  const atTopWindow = rows.length === 0 || highest >= seenHead.current;
  const hasNewer = head.events.length > 0 && head.cursor.seq > seenHead.current && atTopWindow;
  const groups = useMemo(() => groupEntries(rows, head.links), [rows, head.links]);
  const days = useMemo(() => groups.map((group) => dayLabel(group.entries[0].at, board.at)), [groups, board]);
  const missions = useMemo(() => new Map(board.desktop.missions.map((m) => [m.id, m])), [board.desktop.missions]);
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  useLayoutEffect(() => {
    const held = pendingAnchor.current;
    pendingAnchor.current = null;
    const main = visible.current ? document.querySelector('main') : null;
    const el = held && main ? main.querySelector<HTMLElement>(`[data-seq="${held.seq}"]`) : null;
    if (main && held && el) {
      main.scrollTop += el.getBoundingClientRect().top - held.top;
    }
  }, [rows]);
  useLayoutEffect(() => {
    context.current = {
      cursor: head.cursor,
      threads: [...new Set(rows.flatMap((r) => (r.thread ? [r.thread] : [])))],
    };
    if (head.truncated) setTruncated(true);
  }, [head, rows, context]);

  // Pop incoming events live without interrupting a reader scrolled further down.
  useLayoutEffect(() => {
    if (!hasNewer) return;
    const minHead = head.events.reduce((min, e) => Math.min(min, e.seq), Infinity);
    const bridges = !head.truncated && (rows.length === 0 || minHead <= highest + 1);
    if (bridges) {
      const main = visible.current ? document.querySelector('main') : null;
      const inJournal =
        !!main &&
        main.scrollTop > 0 &&
        (journal.current?.getBoundingClientRect().top ?? Infinity) < main.getBoundingClientRect().top;
      const anchor = inJournal
        ? [...main.querySelectorAll<HTMLElement>('[data-seq]')].find(
            (node) => node.getBoundingClientRect().bottom > main.getBoundingClientRect().top,
          )
        : null;
      if (anchor?.dataset.seq) {
        pendingAnchor.current = { seq: anchor.dataset.seq, top: anchor.getBoundingClientRect().top };
      }
      const merged = bySeq([...head.events, ...rows]);
      const next = merged.slice(0, windowSize);
      seenHead.current = Math.max(seenHead.current, next[0]?.seq ?? head.cursor.seq);
      setRows(next);
      if (merged.length > windowSize) setOlder(true);
    }
  }, [hasNewer, head, rows, highest]);

  useEffect(() => {
    if (!hasNewer) return;
    const minHead = head.events.reduce((min, e) => Math.min(min, e.seq), Infinity);
    const bridges = !head.truncated && (rows.length === 0 || minHead <= highest + 1);
    if (bridges) return;
    const token = head.cursor.epoch + ':' + head.cursor.seq + ':' + highest;
    if (busy.current || disabled || !active || lastAuto.current === token) return;
    lastAuto.current = token;
    void load('after', true);
  }, [hasNewer, head, rows, highest, disabled, active]);

  async function load(direction: 'before' | 'after', auto = false) {
    if (busy.current || disabled || !active) return;
    busy.current = true;
    setPending(true);
    if (!auto) setMessage('');
    const before = direction === 'before';
    const edge = before ? rows.at(-1)?.seq : highest;
    try {
      const page = await invoke<FeedPage>('feed', { target, cursor: head.cursor, [direction]: edge });
      if (!alive.current) return;
      if (page.reset || page.cursor.epoch !== head.cursor.epoch) {
        setMessage('Le journal a changé. Je relis le dernier état.');
        retry();
        return;
      }
      // A retained page cannot bridge a pruned interval. Start at its new floor.
      const gap = !before && page.first !== null && page.first > highest + 1;
      const merged = bySeq(gap ? page.events : [...rows, ...page.events]);
      const next = before ? merged.slice(-windowSize) : merged.slice(0, windowSize);
      if (!before) seenHead.current = Math.max(seenHead.current, next[0]?.seq ?? page.cursor.seq);
      const main = visible.current ? document.querySelector('main') : null;
      const shouldAnchor = before || (auto && !!main && main.scrollTop > 0 && !gap);
      const anchor =
        shouldAnchor && main
          ? [...main.querySelectorAll<HTMLElement>('[data-seq]')].find(
              (node) => node.getBoundingClientRect().bottom > main.getBoundingClientRect().top,
            )
          : null;
      const offset = anchor?.getBoundingClientRect().top;
      flushSync(() => {
        setRows(next);
        setOlder(before || gap ? page.older : older || merged.length > windowSize);
        setTruncated(page.truncated);
        if (gap) setMessage('Une partie du journal a expiré. Affichage des événements conservés.');
      });
      if (main && anchor?.isConnected && offset !== undefined)
        main.scrollTop += anchor.getBoundingClientRect().top - offset;
      if (!before && !auto && main) main.scrollTop = 0;
    } catch (reason) {
      if (!alive.current) return;
      const failure = failureOf(reason);
      if (failure === 'refused') stop(failure);
      else if (failure === 'incompatible') retry();
      else setMessage(failures[failure]);
    } finally {
      busy.current = false;
      if (alive.current) setPending(false);
    }
  }

  const loadOlder = useEffectEvent(() => void load('before'));
  useLayoutEffect(() => {
    const button = bottom.current;
    const main = button?.closest('main');
    if (!active || disabled || !main || !button || !older || message) return;
    function nearBottom() {
      if (main && main.scrollTop > 0 && main.scrollHeight - main.clientHeight - main.scrollTop < 180)
        loadOlder();
    }
    main.addEventListener('scroll', nearBottom);
    return () => main.removeEventListener('scroll', nearBottom);
  }, [active, disabled, older, message]);

  const journalBody = (
    <>
      <h2 ref={journal} data-anchor>Activité récente</h2>
      {(!atTopWindow || hasNewer) && (
        <Button
          variant="outline"
          className="my-2"
          disabled={disabled || pending}
          onClick={() => void load('after')}
        >
          Événements plus récents
        </Button>
      )}
      {board.desktop.moreWork > 0 && (
        <p data-anchor>{board.desktop.moreWork} sujets hors du relevé actuel.</p>
      )}
      {groups.map((group, i) => {
        const day = days[i];
        // A heading stands between two days. The rows stay direct children: scroll anchoring relies on it.
        const before = i ? days[i - 1] : 'Aujourd’hui';
        return (
          <Fragment key={group.entries[0].seq}>
            {day !== before && (
              <h3
                data-part="day"
                className={`${i === 0 ? 'mt-0' : 'mt-5'} mb-1 text-xs font-medium text-muted-foreground`}
              >
                {day}
              </h3>
            )}
            <News {...group} mission={group.id ? missions.get(group.id) : undefined} board={board} discuss={discuss} />
          </Fragment>
        );
      })}
      {message && <p role="status">{message}</p>}
      {older ? (
        <Button
          variant="outline"
          className="my-2"
          ref={bottom}
          aria-disabled={disabled || pending}
          onClick={() => void load('before')}
        >
          {pending ? 'Lecture…' : 'Afficher la suite'}
        </Button>
      ) : (
        <p className="mt-4 text-xs">
          {truncated
            ? 'Début des données conservées · historique incomplet'
            : rows.length
              ? 'Début du journal'
              : 'Aucune nouvelle dans ce relevé.'}
        </p>
      )}
      {!older && !rows.length && (
        <Button variant="outline" className="mt-3" onClick={talk}>
          Confier une mission dans Avec Fleet
        </Button>
      )}
      {archive}
    </>
  );

  return (
    <Priority
      measureDesk={measureDesk}
      decide={decide}
      board={board}
      disabled={disabled}
      discuss={discuss}
      summary={summary}
      below={journalBody}
      editor={editor}
      writeAgent={writeAgent}
      committed={committed}
      picked={picked}
      pick={pick}
    />
  );
}
