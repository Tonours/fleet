import { QuestionHeading, questionLabel } from './Titles';
import { CircleHelp, GitPullRequest, ListChecks, MessageCircle, Search } from 'lucide-react';
import { Fragment, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { compareQuestions, dateLabel, type Question } from './board';
import { type Cursor, type Scope, type Space, keyOf, pullKey, shortcuts, spaces } from './desktop';
import { isDesktopMessageAvailable } from './dialogueState';
import { Decision } from './Decision';
import { Help } from './Help';
import { type Draft, pendingId } from './decisions';
import { behindModal, focusTitle } from './modal';
import { Palette, type Goal, type Loaded } from './Palette';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { identity } from './requests';
import { Conversation, type ChatReference } from './Conversation';
import { useReturn } from './Return';
import { Reviews } from './Reviews';
import { isRecent, Personal } from './Work';

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
  /** The scroller is announced under the name of the space it shows. */
  announce: (space: string) => void;
}

type Position = { top: number; focus?: HTMLElement; anchor?: HTMLElement; offset?: number };

function memberIds(q: Question) {
  return q.members?.length ? q.members : q.id ? [q.id] : [];
}

function remember(main: HTMLElement, focus?: HTMLElement): Position {
  const top = main.getBoundingClientRect().top;
  const bounds = focus?.getBoundingClientRect();
  const candidates = main.querySelectorAll<HTMLElement>(
    '[data-part=workspace] > :not([hidden]) [data-anchor]',
  );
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
  chief: MessageCircle,
  personal: GitPullRequest,
  reviews: ListChecks,
};

export function Workspace(props: Props) {
  const { board, main, retry, announce } = props;
  const d = board.desktop;
  const [space, setSpace] = useState<Space>('chief');
  const [committed, setCommitted] = useState<string[]>([]);
  const [pinnedDecision, setPinnedDecision] = useState<{ id: string; text: string; kind: 'receipt' | 'conflict' }>();
  const [chatRef, setChatRef] = useState<ChatReference | null>(null);
  const [conversationAvailable, setConversationAvailable] = useState<boolean>();
  function markCommitted(id: string) {
    setCommitted((ids) => (ids.includes(id) ? ids : [...ids, id]));
  }

  // `review` opens the request panel at once, without waiting for GitHub.
  const [result, openResult] = useState<Pull & { review?: boolean }>();
  const inspect = d.proofs ? (pr: Pull) => openResult(pr) : undefined;
  const consult = d.reviewRequest ? (pr: Pull) => openResult({ ...pr, review: true }) : undefined;
  const readable = d.proofs || d.reviewRequest;
  useLayoutEffect(() => {
    if (!readable) openResult(undefined);
  }, [readable]);

  const pending = d.decisions ? pendingId(props) : undefined;
  const [dialog, setDialog] = useState<'help' | 'search'>();
  const [recent, setRecent] = useState(false);
  const [filterReset, resetFilters] = useState({ personal: 0, reviews: 0 });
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
  const { summary } = useReturn(props, space);
  const nav = document.getElementById('spaces');
  const stale = board.sources.filter((s) => s.stale);

  const sortedQuestions = [...board.needsYou.questions.items].sort(compareQuestions);
  const visibleQuestions = sortedQuestions.filter((q) => !q.id || !committed.includes(q.id));
  const selectedQuestion =
    visibleQuestions.find((q) => q.id && q.id === picked?.id) ??
    visibleQuestions.find((q) => picked && memberIds(q).some((id) => memberIds(picked).includes(id))) ??
    visibleQuestions[0];
  const waiting = space !== 'chief' && visibleQuestions.length > 0;

  const { questions, blocked, trust, proposals, unknown } = board.needsYou;
  const remaining = [
    ...unknown.items.map((item) => 'Résultat à vérifier · ' + item.summary),
    ...proposals.items.map((item) => item.agent + ' · ' + item.summary),
    ...blocked.items.map((item) => item.name + ' attend ton aide'),
    ...trust.items.map((item) => item.project + ' · Accès à vérifier'),
  ];

  const hasAnotherActionable = visibleQuestions.some((q) => q.actionable && q.id);
  const activeDecision =
    pending && d.decisions
      ? { id: pending, text: selectedQuestion?.id === pending ? selectedQuestion.text : 'Envoi en attente' }
      : pinnedDecision && d.decisions
        ? pinnedDecision
        : selectedQuestion && selectedQuestion.actionable && selectedQuestion.id && d.decisions
          ? { id: selectedQuestion.id, text: selectedQuestion.text }
          : undefined;
  const showReadOnlyCard = !activeDecision && !!selectedQuestion;
  const showingReceipt = !!(
    pinnedDecision?.kind === 'receipt' &&
    activeDecision?.id === pinnedDecision.id &&
    !pending
  );
  const showingPinned = !!(pinnedDecision && activeDecision?.id === pinnedDecision.id && !pending);
  // ADR 0046: at most one filled (variant="default") CTA visible across `main`.
  const hasFilledDecisionCta = !!activeDecision && (!showingReceipt || hasAnotherActionable);

  function go(to: Space, quiet = false) {
    defer(quiet);
    setAbsent(false);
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

  function talkAbout(ref: ChatReference) {
    setChatRef(ref);
    go('chief');
  }

  function selectDecisionById(id: string) {
    setPinnedDecision(undefined);
    const found = visibleQuestions.find((q) => q.id === id || memberIds(q).includes(id));
    if (found) pick(found);
    else {
      // Follow successor / review target even if it hasn't landed in the snapshot list yet.
      pick({
        id,
        project: selectedQuestion?.project ?? '',
        asker: selectedQuestion?.asker ?? 'Fleet',
        text: selectedQuestion?.text ?? 'Décision',
        createdAt: board.at,
        actionable: true,
      });
    }
  }

  function search() {
    before.current = document.activeElement;
    setDialog('search');
  }

  /** Follow the palette. It only moves the view and the focus. */
  function reach(to: Goal) {
    const stayInChief = to.space === 'chief' && space === 'chief' && !to.question;
    go(to.space, stayInChief ? deferred : to.space === 'chief' && !to.question);
    setDialog(undefined);
    if (to.space === 'personal') resetFilters((r) => ({ ...r, personal: r.personal + 1 }));
    if (to.space === 'reviews') resetFilters((r) => ({ ...r, reviews: r.reviews + 1 }));
    if (to.question) {
      setPinnedDecision(undefined);
      pick(to.question);
    }
    const pr = board.prs?.groups?.flatMap((g) => g.items).find((x) => pullKey('personal', x) === to.target);
    if (pr && !isRecent(pr, board)) setRecent(false);
    if (to.space === 'personal' && pr) {
      setPersonalJump((prev) => ({ pull: identity(pr), seq: (prev?.seq ?? 0) + 1 }));
    }
    aim(to);
  }

  useLayoutEffect(() => announce(spaces[space]), [space, announce]);
  useLayoutEffect(() => {
    if (move.current && main.current) restore(main.current, positions.current[space]);
    move.current = false;
  }, [space, main]);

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
        (found.querySelector<HTMLElement>(':scope > :is(summary, h1, h2), :scope [data-part=ask-decision] h1, :scope [data-part=ask-decision] h2') ??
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
      const key = e.key.toLowerCase();
      if (e.metaKey || e.ctrlKey) {
        if (key === 'k') {
          e.preventDefault();
          search();
        }
        return;
      }
      // Global shortcuts never fire inside inputs (including radios/checkboxes), textareas, or inline AskDecisionCard.
      if (e.target.closest('input, textarea, select, [role=combobox], [role=listbox], [contenteditable=true], [data-part=ask-decision]')) return;
      const item = e.target.closest<HTMLElement>('[data-item]');
      if (key === '?') setDialog('help');
      else if (Object.hasOwn(shortcuts, key)) go(shortcuts[key]);
      else if (key === 'h' && space === 'personal') setRecent(!recent);
      else if (key === 'escape') {
        const open = e.target.closest('details[open]');
        if (open instanceof HTMLDetailsElement) {
          open.open = false;
          open.querySelector('summary')?.focus();
        } else go('chief');
      } else if (key === 'j' || key === 'k') {
        const items = [...(main.current?.querySelectorAll<HTMLElement>('[data-item]') ?? [])].filter(
          (el) => el.getClientRects().length && !el.matches('details:not([open]) details > summary'),
        );
        const index = item ? items.indexOf(item) : -1;
        const next = index === -1 ? (key === 'j' ? 0 : items.length - 1) : index + (key === 'j' ? 1 : -1);
        items[next]?.focus();
      } else if (key === '/') {
        go('chief');
        const box = main.current?.querySelector<HTMLTextAreaElement>('[data-part=composer] textarea');
        box?.focus();
      } else return;
      e.preventDefault();
    }
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  });

  const selectedAdvice =
    selectedQuestion?.options?.find((o) => o.key === selectedQuestion.recommended)?.label ||
    selectedQuestion?.recommendedText;

  return (
    <div data-part="workspace" className={space === 'chief' ? '' : 'pb-6'}>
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
                      aria-describedby={id === 'chief' && waiting ? 'waiting' : undefined}
                      onClick={(e) => {
                        if (e.detail > 0) main.current?.setAttribute('data-pointer-focus', '');
                        else main.current?.removeAttribute('data-pointer-focus');
                        go(id);
                      }}
                    >
                      <Icon aria-hidden className="hidden size-4 stroke-[1.6] @min-[67rem]:block" />
                      {/* The mark belongs to the word, not to the key beside it. */}
                      <span className="relative">
                        {spaces[id]}
                        {id === 'chief' && waiting && (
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

      <section hidden={space !== 'chief'} aria-label="Fleet" className="flex min-h-[calc(100dvh-7.5rem)] flex-col">
        <div data-anchor className="flex min-h-12 flex-wrap items-center justify-between gap-2 pb-1">
          <h1 className="m-0 text-lg font-semibold tracking-tight text-foreground">Fleet</h1>
          <span className="text-xs text-muted-foreground">
            {d.dialogue
              ? isDesktopMessageAvailable(d) && conversationAvailable !== false
                ? 'Chief of Staff · actions actives'
                : 'Chief of Staff'
              : 'Lecture seule'}
          </span>
        </div>

        {(activeDecision || showReadOnlyCard) && (
          <section data-anchor data-part="priority" aria-label="À décider" className="mb-4 grid gap-2.5">
            {!pending && !showingPinned && visibleQuestions.length > 1 && (
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="mr-1 text-xs font-medium text-muted-foreground tabular-nums">
                  {visibleQuestions.length} décisions en attente
                </span>
                {visibleQuestions.map((q, i) => {
                  const active = q === selectedQuestion;
                  return (
                    <Button
                      key={q.id ?? `${q.project}:${i}`}
                      variant="ghost"
                      aria-current={active ? 'true' : undefined}
                      className="h-7 max-w-56 truncate rounded-full border border-border px-2.5 text-xs aria-[current=true]:border-foreground aria-[current=true]:bg-secondary aria-[current=true]:font-semibold aria-[current=true]:text-foreground"
                      onClick={() => pick(q)}
                    >
                      {questionLabel(q.text)}
                    </Button>
                  );
                })}
              </div>
            )}

            {activeDecision && (
              <div data-target={'question:' + activeDecision.id}>
                <Decision
                  key={activeDecision.id}
                  inline={activeDecision.text || 'Décision'}
                  memory={props.drafts}
                  scope={props}
                  id={activeDecision.id}
                  open={selectDecisionById}
                  committed={committed}
                  onCommit={(cid) => {
                    markCommitted(cid);
                    setPinnedDecision({ id: activeDecision.id, text: activeDecision.text, kind: 'receipt' });
                  }}
                  onConflict={() => {
                    setPinnedDecision({ id: activeDecision.id, text: activeDecision.text, kind: 'conflict' });
                  }}
                  onDismiss={() => setPinnedDecision(undefined)}
                  idle={space !== 'chief'}
                  refresh={retry}
                />
              </div>
            )}

            {showReadOnlyCard && selectedQuestion && (
              <article
                data-part="readonly-decision"
                data-target={selectedQuestion.id ? 'question:' + selectedQuestion.id : undefined}
                className="grid gap-2 rounded-xl border border-border bg-surface-subtle/60 p-4"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <StatusLabel as="p" tone="attention" className="m-0 font-semibold">
                    {selectedQuestion.actionable ? 'À décider' : 'À vérifier'}
                  </StatusLabel>
                  {selectedQuestion.createdAt && (
                    <time className="text-xs text-muted-foreground">
                      {dateLabel(selectedQuestion.createdAt, board.at)}
                    </time>
                  )}
                </div>
                <QuestionHeading as="h2" text={selectedQuestion.text} compact />
                <p className="m-0 text-xs text-muted-foreground">
                  {[selectedQuestion.project, selectedQuestion.asker].filter(Boolean).join(' · ')}
                </p>
                {selectedAdvice && (
                  <p className="m-0 text-sm text-foreground">
                    <strong>Recommandation · {selectedAdvice.split('\n')[0]}</strong>
                  </p>
                )}
                {d.dialogue && (
                  <div className="pt-1">
                    <Button
                      variant="outline"
                      className="h-8 px-3 text-xs"
                      onClick={() =>
                        talkAbout({
                          label: questionLabel(selectedQuestion.text),
                          canonical: selectedQuestion.id
                            ? `question:${selectedQuestion.id}`
                            : `question:${selectedQuestion.project}:${questionLabel(selectedQuestion.text)}`,
                        })
                      }
                    >
                      En parler au Chief
                    </Button>
                  </div>
                )}
              </article>
            )}
          </section>
        )}

        {(questions.more > 0 || remaining.length > 0) && (
          <div data-anchor className="mb-3 grid gap-1.5">
            {questions.more > 0 && (
              <p className="m-0 text-xs text-muted-foreground">
                {questions.more} autres décisions dans Fleet.
              </p>
            )}
            {remaining.length > 0 && (
              <Disclosure
                item
                className="rounded-xl border border-border bg-surface-subtle/60 px-3.5 py-0.5 open:pb-2.5"
                summary={`${remaining.length} point${remaining.length > 1 ? 's' : ''} à vérifier dans Fleet`}
              >
                {remaining.map((v, i) => (
                  <p key={i} className="text-sm text-foreground">
                    {v}
                  </p>
                ))}
              </Disclosure>
            )}
          </div>
        )}

        {d.dialogue && summary}

        {d.dialogue ? (
          space === 'chief' && (
            <Conversation
              chiefHome
              inspect={inspect}
              consult={consult}
              key="global"
              scope={props}
              main={!hasFilledDecisionCta}
              open={() => go('chief')}
              deferred={deferred}
              settle={() => defer(false)}
              around={() => null}
              reference={chatRef}
              onClearReference={() => setChatRef(null)}
              onMessageAvailabilityChange={setConversationAvailable}
              clearDecisions={() => props.drafts.clear()}
            />
          )
        ) : (
          <div
            data-anchor
            className="mt-2 rounded-xl border border-border bg-surface-subtle/60 p-4 text-sm text-muted-foreground"
          >
            <p className="m-0 text-foreground">
              {d.decisions
                ? 'Lecture seule · La conversation avec Fleet n’est pas activée sur ce poste.'
                : 'Mode lecture seule · Les décisions et la conversation ne sont pas disponibles sur cette source.'}
            </p>
            {!visibleQuestions.length && !pending && (
              <p className="mt-1.5 mb-0">Aucune décision en attente.</p>
            )}
          </div>
        )}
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
          talkAbout={d.dialogue ? talkAbout : undefined}
        />
      </section>

      <section hidden={space !== 'reviews'} aria-label="Reviews">
        <Reviews
          {...props}
          active={space === 'reviews'}
          loaded={loaded}
          resetFilter={filterReset.reviews}
          talkAbout={d.dialogue ? talkAbout : undefined}
        />
      </section>
    </div>
  );
}
