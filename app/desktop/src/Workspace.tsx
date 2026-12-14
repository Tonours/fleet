import { missionDisplay, missionTitle, questionLabel, statusText } from './Titles';
import {
  ArrowUpRight,
  CircleHelp,
  Clock3,
  GitPullRequest,
  Inbox,
  ListChecks,
  MessageCircle,
  Search,
  UsersRound,
} from 'lucide-react';
import { Fragment, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { dateLabel, type Question } from './board';
import { type Cursor, type Scope, type Space, keyOf, pullKey, shortcuts, spaces } from './desktop';
import { Decision, type DeskReturn } from './Decision';
import { Help } from './Help';
import { type Draft, pendingId } from './decisions';
import { behindModal, focusTitle } from './modal';
import { Palette, type Goal, type Loaded } from './Palette';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { identity } from './requests';
import { Planning } from './MissionPanel';
import { Conversation } from './Conversation';
import { useReturn } from './Return';
import type { Subject } from './dialogue';
import {
  AgentArchive,
  AgentDialogue,
  type AgentContact,
  type AgentPosition,
  type WriteAgent,
} from './AgentDialogue';
import { MissionDirectory } from './MissionDirectory';
import { Feed } from './Feed';
import { Reviews } from './Reviews';
import { Fleet, isRecent, Personal } from './Work';

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
  /** The scroller is announced under the name of the space it shows. */
  announce: (space: string) => void;
}

type Position = { top: number; focus?: HTMLElement; anchor?: HTMLElement; offset?: number };

function remember(main: HTMLElement, focus?: HTMLElement): Position {
  const top = main.getBoundingClientRect().top;
  const bounds = focus?.getBoundingClientRect();
  // A changed line above a focused control can reflow even within one event.
  const columnAnchors = main.querySelectorAll<HTMLElement>(
    '[data-part=workspace] > :not([hidden]) [data-part=feed-column] > [data-anchor]',
  );
  const candidates = columnAnchors.length
    ? columnAnchors
    : main.querySelectorAll<HTMLElement>('[data-part=workspace] > :not([hidden]) > [data-anchor]');
  const anchor =
    bounds && bounds.bottom > top && bounds.top < main.getBoundingClientRect().bottom
      ? focus
      : [...candidates].find((el) => el.getBoundingClientRect().bottom > top);
  return { top: main.scrollTop, focus, anchor, offset: anchor && anchor.getBoundingClientRect().top - top };
}

function restore(main: HTMLElement, position?: Position) {
  main.scrollTop = position?.top ?? 0;
  if (position?.anchor?.isConnected && position.offset !== undefined && position.top > 0) {
    main.scrollTop +=
      position.anchor.getBoundingClientRect().top - main.getBoundingClientRect().top - position.offset;
  }
  const element = position?.focus;
  (element?.isConnected && element.getClientRects().length ? element : main).focus({ preventScroll: true });
}

const spaceIcons = {
  feed: Inbox,
  talk: MessageCircle,
  fleet: UsersRound,
  personal: GitPullRequest,
  reviews: ListChecks,
};

export function Workspace(props: Props) {
  const { board, main, retry, context, announce } = props;
  const d = board.desktop;
  const [space, setSpace] = useState<Space>('feed');
  const [selected, setSubject] = useState<Subject>();
  const subject = !d.dialogue && selected?.saved ? undefined : selected;
  // Where `Avec Fleet` was reached from. Its tab and the palette are no detour to come back from.
  const [origin, setOrigin] = useState<Space>();
  const [decision, decide] = useState<string>();
  const [returned, handBack] = useState<DeskReturn>();
  const [committed, setCommitted] = useState<string[]>([]);
  function markCommitted(id: string) {
    setCommitted(ids => ids.includes(id) ? ids : [...ids, id]);
  }
  // Only keep the private dialog contents for the commit that restores the desk.
  useLayoutEffect(() => {
    if (returned) handBack(undefined);
  }, [returned]);
  // `review` opens the request panel at once, without waiting for GitHub.
  const [result, openResult] = useState<Pull & { review?: boolean }>();
  const inspect = d.proofs ? (pr: Pull) => openResult(pr) : undefined;
  const consult = d.reviewRequest ? (pr: Pull) => openResult({ ...pr, review: true }) : undefined;
  const readable = d.proofs || d.reviewRequest;
  useLayoutEffect(() => {
    if (!readable) openResult(undefined);
  }, [readable]);
  const [contact, selectContact] = useState<AgentContact>();
  const agents = useRef({top:0,collapsed:false});
  const agentOffsets = useRef(new Map<string, AgentPosition>());
  const fleetList = useRef<Position | undefined>(undefined);
  function openAgent(next: AgentContact) {
    if (!contact)
      fleetList.current =
        space === 'fleet' && main.current
          ? remember(
              main.current,
              document.activeElement instanceof HTMLElement ? document.activeElement : undefined,
            )
          : positions.current.fleet;
    selectContact(next);
    go('fleet');
  }
  const writeAgent: WriteAgent | undefined = d.agentDialogue
    ? (mission, member) => {
        if (!mission.root || !member.generation) return;
        openAgent({
          target: {
            root: member.privateRoot ?? mission.root,
            thread: member.id,
            generation: member.generation,
          },
          name: member.pane?.agent || member.slug,
          mission: mission.name,
        });
      }
    : undefined;
  const [cleaned, clear] = useState(0);
  const [planning, plan] = useState(false);
  const [asked, ask] = useState<{ ticket: string }>();
  const pending = d.decisions ? pendingId(props) : undefined;
  useLayoutEffect(() => {
    if (!d.decisions) decide(undefined);
  }, [d.decisions]);
  const [dialog, setDialog] = useState<'help' | 'search'>();
  const [recent, setRecent] = useState(false);
  const [filterReset, resetFilters] = useState({ fleet: 0, personal: 0, reviews: 0 });
  const [personalJump, setPersonalJump] = useState<{ pull: string; seq: number }>();
  const [notice, setNotice] = useState(d.feed.reset);
  const positions = useRef<Partial<Record<Space, Position>>>({});
  const move = useRef(false);
  const [picked, pick] = useState<Question>();
  const loaded = useRef<Loaded[]>([]);
  // What had the focus when the palette opened: the palette owns it from then on.
  const before = useRef<Element>(null);
  const [goal, aim] = useState<Goal>();
  const [absent, setAbsent] = useState(false);
  // A general conversation reached through the palette checks no pending message by itself.
  const [deferred, defer] = useState(false);
  const { summary, archive } = useReturn(props, space, main);
  const inMission = d.missionActivity || (d.decisions && board.needsYou.questions.items.length > 0);
  const nav = document.getElementById('spaces');
  const link = subject?.thread ? d.feed.links[subject.thread] : undefined;
  const root = link?.root ?? subject?.root;
  const mission =
    d.missions.find((m) => m.id === (link && !link.incomplete ? link.id : subject?.id)) ??
    d.missions.find((m) => m.members.some((member) => member.id === subject?.thread)) ??
    d.missions.find(
      (m) => root && (m.id === 'thread:' + root || m.members.some((member) => member.id === root)),
    );
  const stale = board.sources.filter((s) => s.stale);
  const waiting = space !== 'feed' && board.needsYou.questions.items.length > 0;

  function go(to: Space, topic?: Subject, quiet = false) {
    // Coming here directly lifts the delay, even when the space is already open.
    defer(quiet);
    setAbsent(false);
    if (to === 'talk') {
      setSubject(topic);
      if (space !== 'talk') setOrigin(space);
    }
    if (to === space || !main.current) return;
    const active = dialog === 'search' ? before.current : document.activeElement;
    const focus =
      active instanceof HTMLElement && main.current.contains(active)
        ? active
        : positions.current[space]?.focus;
    positions.current[space] = remember(main.current, focus);
    move.current = true;
    setSpace(to);
  }
  function search() {
    before.current = document.activeElement;
    setDialog('search');
  }
  /** Follow the palette. It only moves the view and the focus. */
  function reach(to: Goal) {
    const open = to.space === 'talk' && space === 'talk' && !subject;
    go(to.space, undefined, open ? deferred : to.space === 'talk');
    setOrigin(undefined);
    setDialog(undefined);
    if (to.space === 'fleet') {
      if (to.target) selectContact(undefined);
      resetFilters((r) => ({ ...r, fleet: r.fleet + 1 }));
    }
    if (to.space === 'personal') resetFilters((r) => ({ ...r, personal: r.personal + 1 }));
    if (to.space === 'reviews') resetFilters((r) => ({ ...r, reviews: r.reviews + 1 }));
    if (to.question) pick(to.question);
    const pr = board.prs?.groups?.flatMap((g) => g.items).find((x) => pullKey('personal', x) === to.target);
    if (pr && !isRecent(pr, board)) setRecent(false);
    if (to.space === 'personal' && pr) {
      setPersonalJump((prev) => ({ pull: identity(pr), seq: (prev?.seq ?? 0) + 1 }));
    }
    aim(to);
  }
  function discuss(id: string, label: string, thread?: string, root?: string) {
    thread ??= d.missions.find((m) => m.id === id)?.members[0]?.id;
    go('talk', { id, label, thread, root });
  }
  function back() {
    go((space === 'talk' && origin) || 'feed');
  }

  useLayoutEffect(() => announce(spaces[space]), [space, announce]);
  useLayoutEffect(() => {
    if (move.current && main.current) restore(main.current, positions.current[space]);
    move.current = false;
  }, [space, main, contact]);

  useLayoutEffect(() => {
    if (!goal || !main.current) return;
    aim(undefined);
    const section = main.current.querySelector('[data-part=workspace] > section:not([hidden])');
    const found =
      goal.target && section?.querySelector<HTMLElement>(`[data-target="${CSS.escape(goal.target)}"]`);
    if (found) {
      let ancestor = found.closest('details');
      while (ancestor) {
        if (!ancestor.open) ancestor.open = true;
        ancestor = ancestor.parentElement?.closest('details') ?? null;
      }
    }
    const row: HTMLElement | null =
      (found &&
        (found.querySelector<HTMLElement>(':scope > :is(summary, h1), :scope[data-part=decision-detail] h1') ??
          found)) ||
      null;
    if (row) {
      const isPersonalRow = row.matches('[data-part="personal-desk"] button[data-pull]');
      if (!isPersonalRow && !row.matches('summary')) row.tabIndex = -1;
      const target =
        isPersonalRow && !row.getClientRects().length
          ? section?.querySelector<HTMLElement>('[aria-label="Détail GitHub"] h2') ?? row
          : row;
      if (target !== row) target.tabIndex = -1;
      target.scrollIntoView({ block: 'center' });
      target.focus({ preventScroll: true });
    } else if (goal.target) {
      setAbsent(true);
      main.current.scrollTop = 0;
      focusTitle();
    } else if (!main.current.contains(document.activeElement)) focusTitle();
  }, [goal, main]);

  useLayoutEffect(() => {
    function key(e: KeyboardEvent) {
      main.current?.removeAttribute('data-pointer-focus');
      if (e.isComposing || e.defaultPrevented || e.altKey || !(e.target instanceof HTMLElement)) return;
      if (behindModal(e)) return;
      if (e.target.closest('input:not([type=radio],[type=checkbox]), textarea, select, [contenteditable=true]')) return;
      const key = e.key.toLowerCase();
      if (e.metaKey || e.ctrlKey) {
        if (key === 'k') {
          e.preventDefault();
          search();
        }
        return;
      }
      const item = e.target.closest<HTMLElement>('[data-item]');
      if (key === '?') setDialog('help');
      else if (Object.hasOwn(shortcuts, key)) go(shortcuts[key]);
      else if (key === 'h' && space === 'personal') setRecent(!recent);
      else if (key === 'escape') {
        const open = e.target.closest('details[open]');
        if (open instanceof HTMLDetailsElement) {
          open.open = false;
          open.querySelector('summary')?.focus();
        } else back();
      } else if (key === 'j' || key === 'k') {
        const items = [...(main.current?.querySelectorAll<HTMLElement>('[data-item]') ?? [])].filter(
          (el) => el.getClientRects().length && !el.matches('details:not([open]) details > summary'),
        );
        const index = item ? items.indexOf(item) : -1;
        const next = index === -1 ? (key === 'j' ? 0 : items.length - 1) : index + (key === 'j' ? 1 : -1);
        items[next]?.focus();
      } else if (key === '/') {
        const button =
          (item?.matches('button[data-action=discuss]') ? (item as HTMLButtonElement) : null) ??
          item?.closest('details')?.querySelector<HTMLButtonElement>('[data-action=discuss]') ??
          (space === 'feed' && !item
            ? main.current?.querySelector<HTMLButtonElement>('[data-part=priority] [data-action=discuss]')
            : null);
        if (button) button.click();
        else go('talk');
      } else return;
      e.preventDefault();
    }
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  });

  const directory = d.missions.length > 0;
  const [missionQuery, setMissionQuery] = useState('');
  const [rail, setRail] = useState<HTMLDivElement | null>(null);
  const liveMissions = d.missions.filter(
    (m) => m.members.length === 0 || m.members.some((a) => a.state !== 'resolved'),
  );
  const openPersonalPr = (pr: { repo: string; number: number }) => {
    const found = board.prs?.groups?.flatMap((g) => g.items).find((p) => p.repo === pr.repo && p.number === pr.number);
    if (!found) return;
    if (!isRecent(found, board)) setRecent(false);
    setPersonalJump((prev) => ({ pull: identity(found), seq: (prev?.seq ?? 0) + 1 }));
    go('personal');
  };

  /** The mission of this conversation, or the missions that have none yet. */
  function around(listed: string[]) {
    if (subject?.saved) return null;
    if (subject)
      return (
        <section className="min-[64rem]:hidden">
          <h2>Contexte de la mission</h2>
          <p>{mission ? statusText(mission.fact) : 'Mission hors du relevé actuel.'}</p>
          {mission?.members.map((m) => (
            <p key={m.id}>
              {missionTitle(m.slug)} · {m.note || statusText(m.fact)}
            </p>
          ))}
        </section>
      );
    // The history already leads to these. A name used twice proves nothing, so it stays.
    const others = d.missions.filter(
      (m) => !listed.includes(m.name) || d.missions.filter((x) => x.name === m.name).length > 1,
    );
    if (!others.length) return null;
    if (directory && rail)
      return createPortal(
        <MissionDirectory
          board={board}
          missions={others}
          discuss={discuss}
          openGeneral={() => go('talk')}
          query={missionQuery}
          setQuery={setMissionQuery}
          title={others.length < d.missions.length ? 'Autres missions' : 'Missions'}
        />,
        rail,
      );
    return (
      <section data-part="missions">
        <h2>{others.length < d.missions.length ? 'Autres missions' : 'Missions'}</h2>
        <div className="flex flex-wrap gap-1.5">
          {others.map((m) => (
            <Button
              data-item
              variant="ghost"
              className="bg-secondary px-2 py-0.75 text-left text-foreground wrap-anywhere hover:bg-surface-strong"
              key={m.id}
              onClick={() => discuss(m.id, m.name)}
            >
              {missionTitle(m.name)}
            </Button>
          ))}
        </div>
      </section>
    );
  }

  return (
    <div data-part="workspace" className="pb-6">
      {nav &&
        createPortal(
          <>
            <nav
              aria-label="Espaces"
              className="order-last flex w-full min-w-0 flex-wrap justify-center gap-0.5 @min-[67rem]:gap-2 @min-[50rem]:order-none @min-[50rem]:w-auto @min-[50rem]:flex-1"
            >
              {(Object.keys(spaces) as Space[]).map((id) => {
                const key = keyOf(id);
                const Icon = spaceIcons[id];
                return (
                  <Fragment key={id}>
                    {/* The first four spaces are the owner's work. Reviews is about someone else's. */}
                    {id === 'reviews' && (
                      <span
                        data-part="rule"
                        className="mx-0.5 my-auto hidden h-4 w-px shrink-0 bg-border @min-[20rem]:block @min-[50rem]:mx-2"
                      />
                    )}
                    <Button
                      variant="ghost"
                      className="h-8 min-w-6 shrink-0 gap-2 rounded-none px-1 text-xs/5 hover:bg-transparent @min-[20rem]:h-10 @min-[34rem]:px-2 @min-[34rem]:text-[0.8125rem]/5 @min-[50rem]:h-12 aria-[current]:text-foreground @max-[67rem]:aria-[current]:shadow-[inset_0_-2px_var(--foreground)] @min-[67rem]:h-[2.1875rem] @min-[67rem]:rounded-md @min-[67rem]:px-3 @min-[67rem]:text-sm @min-[67rem]:hover:bg-secondary @min-[67rem]:aria-[current]:bg-secondary @min-[67rem]:aria-[current]:font-semibold"
                      aria-current={space === id ? 'page' : undefined}
                      aria-keyshortcuts={key}
                      aria-describedby={id === 'feed' && waiting ? 'waiting' : undefined}
                      onClick={(e) => {
                        if (e.detail > 0) main.current?.setAttribute('data-pointer-focus', '');
                        else main.current?.removeAttribute('data-pointer-focus');
                        go(id);
                        setOrigin(undefined);
                      }}
                    >
                      <Icon aria-hidden className="hidden size-4 stroke-[1.6] @min-[67rem]:block" />
                      {/* The mark belongs to the word, not to the key beside it. */}
                      <span className="relative">
                        {spaces[id]}
                        {id === 'feed' && waiting && (
                          <span
                            aria-hidden
                            data-part="dot"
                            className="absolute top-0.5 -right-1.5 size-1.5 rounded-full bg-attention"
                          />
                        )}
                      </span>
                      <Kbd aria-hidden className="hidden @min-[50rem]:inline-block">
                        {key}
                      </Kbd>
                    </Button>
                  </Fragment>
                );
              })}
              {waiting && (
                <span id="waiting" className="sr-only">
                  Décisions en attente
                </span>
              )}
            </nav>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Rechercher"
              aria-keyshortcuts="Control+K Meta+K"
              onClick={search}
            >
              <Search className="size-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Raccourcis"
              aria-keyshortcuts="?"
              onClick={() => setDialog('help')}
            >
              <CircleHelp className="size-4" />
            </Button>
          </>,
          nav,
        )}
      {notice && (
        <p role="status">
          Journal réinitialisé · La continuité de lecture est interrompue.{' '}
          <Button variant="outline" onClick={() => setNotice(false)}>
            Compris
          </Button>
        </p>
      )}
      {stale.map((s) => (
        <StatusLabel as="p" tone="warning" key={s.name} className="mb-4">
          {s.name} à vérifier · {s.readAt ? 'Dernier succès ' + dateLabel(s.readAt) : 'Aucune lecture datée'}
        </StatusLabel>
      ))}
      {result && readable && (
        <ResultDialog
          scope={props}
          pr={{ repo: result.repo, number: result.number }}
          review={!!result.review}
          close={() => openResult(undefined)}
        />
      )}
      {dialog === 'help' && <Help close={() => setDialog(undefined)} />}
      {dialog === 'search' && (
        <Palette board={board} loaded={loaded.current} go={reach} close={() => setDialog(undefined)} />
      )}
      {absent && (
        <p role="status" className="mb-4">
          Absent du dernier relevé
        </p>
      )}
      {decision && d.decisions && (
        <Decision
          key={decision}
          memory={props.drafts}
          scope={props}
          id={decision}
          open={decide}
          committed={committed}
          onCommit={markCommitted}
          close={(state, next) => {
            handBack(state);
            decide(next);
          }}
          refresh={retry}
        />
      )}
      <section hidden={space !== 'feed'} aria-label="Fil">
        {d.dialogue && !inMission && summary}
        {pending && !decision && (
          <Button variant="outline" className="my-2" onClick={() => decide(pending)}>
            Vérifier l’envoi des réponses
          </Button>
        )}
        <Feed
          writeAgent={writeAgent}
          committed={committed}
          summary={d.dialogue && inMission && summary}
          archive={d.dialogue && archive}
          editor={
            pending && !decision
              ? undefined
              : { scope: props, memory: props.drafts, returned, cleaned, idle: space !== 'feed' || !!decision }
          }
          decide={decide}
          {...props}
          active={space === 'feed'}
          discuss={discuss}
          talk={() => go('talk')}
          context={context}
          retry={retry}
          picked={picked}
          pick={pick}
        />
      </section>
      <section hidden={space !== 'talk'} aria-label="Avec Fleet" data-directory={directory || undefined}>
        <div ref={setRail} className="mission-rail empty:hidden">
          {subject && directory && (
            <MissionDirectory
              board={board}
              missions={d.missions}
              discuss={discuss}
              openGeneral={() => go('talk')}
              currentId={subject.id}
              query={missionQuery}
              setQuery={setMissionQuery}
              title="Conversations de mission"
            />
          )}
        </div>
        <div data-part="talk-center" className="min-w-0">
        {origin && (
          <Button variant="ghost" className="mt-2 self-start -ml-2.5" onClick={back}>
            ←{' '}
            {
              {
                feed: 'Retour au Fil',
                fleet: 'Retour à la Flotte',
                personal: 'Retour à Mes PR',
                reviews: 'Retour aux Reviews',
                talk: 'Retour à Avec Fleet',
              }[origin]
            }
          </Button>
        )}
        <div className="flex min-h-14 flex-wrap items-center justify-between gap-2">
          <h1 className="m-0 text-lg font-semibold tracking-tight text-foreground">
            {missionTitle((d.dialogue ? subject?.label : mission?.name) || subject?.label || 'Avec Fleet')}
          </h1>
          {d.dialogue && (
            <span className="hidden text-xs text-muted-foreground min-[64rem]:inline">Conversation privée</span>
          )}
        </div>
        {d.decisions &&
          mission &&
          board.needsYou.questions.items
            .filter(
              (q) =>
                q.actionable && q.id && !committed.includes(q.id) && (q.members ?? [q.id]).some((id) => mission.decisions.includes(id)),
            )
            .map((q) => (
              <Button
                key={q.id}
                variant="outline"
                className="my-1 flex text-left wrap-anywhere"
                onClick={() => decide(q.id)}
              >
                Répondre · {questionLabel(q.text)}
              </Button>
            ))}
        {d.planning && space === 'talk' && (
          // A mission conversation has one subject. The panel keeps what was typed for the way back.
          <div hidden={!!subject}>
            <Planning
              inspect={inspect}
              key={cleaned}
              scope={props}
              decide={d.decisions ? decide : undefined}
              opened={plan}
              asked={asked}
            />
          </div>
        )}
        {d.dialogue ? (
          space === 'talk' && (
            <Conversation
              inspect={inspect}
              consult={consult}
              key={subject?.saved ?? subject?.id ?? 'global'}
              scope={props}
              subject={subject}
              main={!planning || !!subject}
              open={(topic) => go('talk', topic)}
              deferred={deferred}
              settle={() => defer(false)}
              around={around}
              take={d.planning && !subject ? (ticket) => ask({ ticket }) : undefined}
              clearDecisions={() => {
                props.drafts.clear();
                clear((n) => n + 1);
              }}
            />
          )
        ) : (
          <>
            <p>Lecture seule · Les messages ne sont pas encore disponibles.</p>
            {around([])}
          </>
        )}
        </div>
        {directory && space === 'talk' && (
          <aside data-part="talk-inspector" aria-label={subject ? 'Mission' : 'En cours'} className="hidden min-[64rem]:block">
            <div className="flex h-14 items-center gap-2 text-xs text-muted-foreground">
              <Clock3 aria-hidden className="size-4" />
              <span>{subject ? 'Mission' : 'En cours'}</span>
            </div>
            {subject ? (
              <section>
                <h2 className="mt-2 mb-1 text-xs font-semibold text-muted-foreground">Contexte de la mission</h2>
                {mission && (
                  <p className="mt-1 mb-1 text-base font-semibold tracking-tight text-foreground">
                    {missionDisplay(mission, board).title}
                  </p>
                )}
                <p className="text-sm text-muted-foreground">
                  {mission ? statusText(mission.fact) : 'Mission hors du relevé actuel.'}
                </p>
                {mission && missionDisplay(mission, board).pr && (
                  <Button
                    variant="ghost"
                    className="mt-3 -ml-2 h-8 px-2 text-xs font-medium text-foreground"
                    onClick={() => openPersonalPr(missionDisplay(mission, board).pr!)}
                  >
                    Voir la PR #{missionDisplay(mission, board).pr!.number}
                    <ArrowUpRight aria-hidden className="size-3.5" />
                  </Button>
                )}
                {mission?.members.map((m) => (
                  <div key={m.id} className="mt-4 border-t border-border pt-3.5">
                    <strong className="block text-sm font-medium text-foreground">
                      {m.pane?.agent || missionTitle(m.slug)}
                    </strong>
                    <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                      {m.note || statusText(m.fact)}
                    </p>
                  </div>
                ))}
              </section>
            ) : (
              <div>
                <h2 className="mt-2 mb-1 text-lg font-semibold tracking-tight text-foreground">
                  {liveMissions.length} mission{liveMissions.length > 1 ? 's' : ''}
                </h2>
                {board.needsYou.questions.items.length > 0 ? (
                  <p className="text-sm text-muted-foreground">
                    {board.needsYou.questions.items.length} décision
                    {board.needsYou.questions.items.length > 1 ? 's' : ''} en attente.
                  </p>
                ) : board.needsYou.questions.more > 0 ? (
                  <p className="text-sm text-muted-foreground">Relevé partiel des décisions.</p>
                ) : (
                  <p className="text-sm text-muted-foreground">Suivi en direct.</p>
                )}
                {liveMissions.slice(0, 6).map((m) => {
                  const info = missionDisplay(m, board);
                  return (
                    <div key={m.id} className="mt-5 border-t border-border pt-4">
                      <h3 className="text-sm font-semibold text-foreground">{info.title}</h3>
                      <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                        {m.members[0]?.note || statusText(m.fact)}
                      </p>
                      <Button
                        variant="ghost"
                        aria-label={'Ouvrir la conversation · ' + info.title}
                        className="mt-2 -ml-2 h-8 px-2 text-xs font-medium text-foreground"
                        onClick={() => discuss(m.id, m.name)}
                      >
                        Ouvrir la conversation
                        <ArrowUpRight aria-hidden className="size-3.5" />
                      </Button>
                    </div>
                  );
                })}
              </div>
            )}
          </aside>
        )}
      </section>
      {contact && writeAgent && (
        <section hidden={space !== 'fleet'} aria-label="Flotte">
          <AgentDialogue
            key={JSON.stringify([contact.target, cleaned])}
            contact={contact}
            scope={props}
            active={space === 'fleet'}
            agents={agents.current}
            offsets={agentOffsets.current}
            back={() => {
              positions.current.fleet = fleetList.current;
              move.current = true;
              selectContact(undefined);
            }}
            writeAgent={writeAgent}
            openPr={openPersonalPr}
          />
        </section>
      )}
      <section className="relative" hidden={space !== 'fleet' || (!!contact && !!writeAgent)} aria-label={contact && writeAgent ? undefined : "Flotte"}>
        <Fleet
          board={board}
          discuss={discuss}
          writeAgent={writeAgent}
          openPr={openPersonalPr}
          resetFilter={filterReset.fleet}
          archive={writeAgent && <AgentArchive scope={props} select={openAgent} />}
        />
      </section>
      <section hidden={space !== 'personal'} aria-label="Mes PR">
        <Personal
          {...props}
          active={space === 'personal' && !result}
          recent={recent}
          setRecent={setRecent}
          resetFilter={filterReset.personal}
          jump={personalJump}
          inspect={inspect}
          consult={consult}
          discuss={discuss}
        />
      </section>
      <section hidden={space !== 'reviews'} aria-label="Reviews">
        <Reviews {...props} active={space === 'reviews'} loaded={loaded} resetFilter={filterReset.reviews} />
      </section>
    </div>
  );
}
