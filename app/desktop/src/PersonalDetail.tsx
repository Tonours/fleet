import { ArrowUpRight, ChevronLeft, CornerDownLeft, Ellipsis, GitBranch, RefreshCw } from 'lucide-react';
import { memo, useCallback, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { MenuRule, ToolLine, ToolMenu } from '#components/tool-menu';
import { Button, firstClick } from '#components/ui/button';
import { Textarea } from '#components/ui/textarea';
import { useBack, type BackGesture } from './back';
import { dated, dateLabel } from './board';
import { providerLabel, type DiscussionAction } from './Conversation';
import { useLeftToSend } from './corrections';
import { hears, isFinished, memberPull, pullKey, type Discuss, type Member, type Personal, type Scope } from './desktop';
import { cachePrefix, composing, launches } from './dialogue';
import { draftAt, Unkept } from './draft';
import { foremost, pullState } from './facts';
import { canReadCheckName, isFailedCheckStatus, pullCheckTarget, type CheckLogTarget } from './checkLogs';
import { FailedCheckRow, type CheckLogNewer } from './CheckLog';
import { checkLabel, checkLook, groupOfPull, pullFoot, pullSteps, reviewFoot, reviewSteps } from './lonePull';
import { adrift, addressOf, LoneAct, Margin } from './Margin';
import { Markdown, Reply } from './Markdown';
import { beside, folded, useMedia } from './media';
import { behindModal } from './modal';
import { pullHeading, shortName, wholeName } from './names';
import { Fact, Part, PullButton } from './OrderFlow';
import { onToField } from './phone';
import type { ReviewResult } from './proofs';
import { checkRank, showBidi, stripBidi, type Checks } from './pull';
import { PullSection, ToFiles, type SeenPull } from './PullSection';
import { identity } from './requests';
import { ResultSection, type ResultStatus } from './ResultSection';
import { Revision } from './Revision';
import { PullLink, Steps, usePinned, type Contents } from './Sheet';
import { useStill } from './still';
import { usePull, type Discussion } from './usePull';
import { useWebLink, WebLink } from './WebLink';
import { Withdrawn } from './Withdrawn';
import { limited, type ChatReference } from './writing';

const command = /Mac|iP/.test(navigator.userAgent) ? '⌘' : 'Ctrl';
const problemText = (isReview: boolean) => ({
  changed: isReview ? 'La révision a changé. Actualise Reviews.' : 'La révision a changé. Actualise le détail.',
  unavailable: isReview
    ? 'Lecture GitHub incomplète. Réessaie pour actualiser le détail.'
    : 'Lecture GitHub incomplète. Actualise le détail avant de poursuivre.',
  failed: 'Lecture GitHub incomplète. Actualise le détail avant de poursuivre.',
});

export interface ReviewSheetInfo {
  /** Request metadata from GitHub (`board.prs.requests`), when the owner owes a review (or last known before requests became unavailable). */
  requested?: { title?: string; author?: string };
  /** True when `board.prs.requests` could not be read on this snapshot. */
  requestsUnavailable?: boolean;
  /** Last known hour for `board.prs.requests`, used to date the sheet when requests are unavailable. */
  requestsAt?: string;
  /** Alert causes from `assess()` (`Échec de la relecture`, `Réactions indisponibles`, etc.). */
  causes: readonly string[];
  /** Whether any current run or observation failed. */
  failed: boolean;
  /** Whether Fleet recorded a completed review on the current revision. */
  done: boolean;
  /** Headline summary of automated tracking (e.g. `Commentaire`, `Avis divergents`, `Suivi automatique`). */
  headline: string;
  /** Actionable intervention text for `causes`, if any. */
  advice: string;
  /** Candidate revision status when `head` is ambiguous (`Ordre inconnu`) or empty (`Révision inconnue`). */
  revisionLabel?: string;
  /** Number of tracking observations and runs (for the Relecture step badge). */
  trackingCount: number;
  /** Latest activity timestamp (observation or attempt), for the header meta line. */
  latestAt?: string;
  /** Rendered `<ReviewTracking>` block (observations, current outcomes, previous attempts). */
  tracking: ReactNode;
}

function CopyLink({ href, label, compact = false, github = false }: { href?: string | null; label: string; compact?: boolean; github?: boolean }) {
  const { item } = useWebLink(href ?? undefined);
  if (!item || (github && item.host !== 'github.com')) return null;
  return <CopyButton compact={compact} value={item.url} label={label} />;
}

function Comments({ data, now, repo }: { data: Discussion; now: string; repo: string }) {
  if (!data.items.length && !data.partial) return null;
  return (
    <div className="divide-y divide-border">
      {data.items.map((row, i) => (
        <article data-part="pr-comment" tabIndex={-1} className="py-3 first:pt-0" key={row.url ?? i}>
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground">
            <span>
              <strong className="font-medium text-foreground">{row.author ?? 'Auteur inconnu'}</strong> ·{' '}
              {row.at ? dateLabel(row.at, now) : 'Date inconnue'}
            </span>
            <CopyLink compact github href={row.url} label="Copier le lien du commentaire" />
          </div>
          <Reply repo={repo} body={row.text} />
        </article>
      ))}
      {data.partial && <p className="pt-2 text-sm text-muted-foreground">Commentaires ou extraits partiels</p>}
    </div>
  );
}

function CheckRow({ check, muted }: { check: Checks['items'][number]; muted?: boolean }) {
  const { item } = useWebLink(check.url ?? undefined);
  return (
    <Fact
      tone={muted ? 'muted' : checkLook(check.status)}
      name={item ? <WebLink href={item.url} text={check.name} label={`Ouvrir le contrôle ${check.name} dans le navigateur`} /> : check.name}
      says={
        <span className="inline-flex items-center gap-1.5">
          <span>{checkLabel(check.status)}</span>
          {item && <CopyButton compact className="-my-1.5" value={item.url} label={'Copier le lien de ' + check.name} />}
        </span>
      }
    />
  );
}

function CheckList({
  items,
  label,
  muted,
  scope,
  target,
  partial = false,
  newer,
}: {
  items: Checks['items'];
  label: string;
  muted?: boolean;
  scope?: Scope;
  target?: CheckLogTarget | null;
  partial?: boolean;
  newer?: CheckLogNewer;
}) {
  const failedNames = new Map<string, number>();
  for (const check of items) {
    if (!isFailedCheckStatus(check.status)) continue;
    const raw = check.rawName ?? check.name;
    failedNames.set(raw, (failedNames.get(raw) ?? 0) + 1);
  }
  const seen = new Map<string, number>();
  return (
    <ul aria-label={label} className="order-facts">
      {items.map((check) => {
        const raw = check.rawName ?? check.name;
        const failed = !muted && scope && target && isFailedCheckStatus(check.status) && canReadCheckName(raw);
        const pair = `${failed ? 'f' : 'p'}\0${raw}\0${check.url ?? ''}`;
        const count = seen.get(pair) ?? 0;
        seen.set(pair, count + 1);
        const key = `${pair}\0${count}`;
        return failed ? (
          <FailedCheckRow
            key={key}
            scope={scope}
            target={target}
            name={raw}
            url={check.url}
            sharedName={partial || (failedNames.get(raw) ?? 0) > 1}
            status={checkLabel(check.status)}
            newer={newer}
          />
        ) : (
          <CheckRow key={key} check={check} muted={muted} />
        );
      })}
    </ul>
  );
}

/** Lets the owner write what an agent should do on their PR (4,096 chars, persisted draft) or handle it themselves. */
function Handoff({
  scope,
  pr,
  url,
  talkAbout,
  agentName,
  onHandToAgent,
  onFocusChange,
}: {
  scope: Scope;
  pr: Personal;
  url: string;
  talkAbout?: DiscussionAction;
  agentName?: string;
  onHandToAgent?: (text: string, taken: () => void) => void;
  onFocusChange: (focused: boolean) => void;
}) {
  const kept = draftAt<string>(`${cachePrefix(scope)}pull:${identity(pr)}:hand:draft`);
  const text = kept.use() ?? '';
  const trimmed = text.trim();
  const limit = limited(text, { characters: 4096 });
  const offline = scope.disabled;
  const paused = scope.board.paused;
  const toAgent = !!onHandToAgent && !!agentName;
  const off = toAgent
    ? !trimmed || !!limit.past
    : offline || paused || !talkAbout || !trimmed || !!limit.past;
  const submit = () => {
    if (off) return;
    const sent = trimmed;
    const clearIfUnchanged = () => {
      if ((kept.get() ?? '').trim() === sent) kept.set(null);
    };
    if (toAgent) {
      onHandToAgent(sent, clearIfUnchanged);
      return;
    }
    if (!talkAbout) return;
    talkAbout.open({
      label: `la PR #${pr.number} · ${pr.repo}`,
      canonical: `pr:${pr.repo}#${pr.number}`,
      wrote: sent,
      taken: clearIfUnchanged,
    });
  };
  return (
    <ul
      aria-label="Façons de répondre"
      className="order-ways mt-2"
      onFocus={() => onFocusChange(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) onFocusChange(false);
      }}
    >
      {(talkAbout || toAgent) && (
        <li>
          <form
            className="order-way"
            data-handoff=""
            onSubmit={(e) => { e.preventDefault(); submit(); }}
            onKeyDown={(e) => { if (!launches(e.nativeEvent) || e.repeat || composing(e.nativeEvent)) return; e.preventDefault(); submit(); }}
          >
            <h3>{toAgent ? 'Brouillon préparé avant l’agent' : 'Confier à un agent'}</h3>
            <div>
              <Textarea
                rows={2}
                className="[--rows:14] phone:[--rows:9]"
                aria-label="Ce que l’agent doit faire"
                placeholder="Ce que l’agent doit faire sur ta branche…"
                readOnly={!toAgent && (offline || paused)}
                limit={limit}
                value={text}
                onChange={(e) => kept.set(e.currentTarget.value || null)}
              />
              {kept.refused() && <Unkept />}
            </div>
            <p>
              {toAgent ? `Un agent suit maintenant cette PR. Tu peux mettre ce texte dans le message à ${agentName} sans l’envoyer.`
                : offline ? `${scope.lost ?? 'Hors connexion'} : ta demande reste ici.`
                : paused ? 'Fleet est en pause : ta demande reste ici.'
                : 'Il reprend ta branche, tu relis sa version.'}
            </p>
            <Button type="button" variant="default" disabled={off} onClick={firstClick(submit)}>
              {limit.past ? 'Demande trop longue' : toAgent ? `Reprendre pour ${agentName}` : 'Confier à Fleet'}
              <kbd aria-hidden className="inline-flex items-center gap-1 font-sans font-normal opacity-70 phone:hidden">
                {command}
                <CornerDownLeft className="size-3" />
              </kbd>
            </Button>
          </form>
        </li>
      )}
      {!toAgent && (
        <li className="order-way">
          <h3>Le faire toi-même</h3>
          <p>Ce travail reste ici, et se met à jour à ton prochain envoi.</p>
          <PullButton pr={{ number: pr.number, url }} merge={false} variant="outline" />
        </li>
      )}
    </ul>
  );
}

/**
 * The sheet of a pull request of the owner that no order follows: reuses the layout, steps,
 * file-by-file change reading, checks, and margin of `Sheet.tsx` / `OrderFlow.tsx` / `Margin.tsx`.
 */
export const PersonalDetail = memo(
  function PersonalDetail({
    scope, pr, hidden, active, up, upGesture, inspect, consult, discuss, talkAbout, onSent, omitted, review,
  }: {
    scope: Scope;
    pr: Personal;
    /** Its owner has it in hand, and reads another one. */
    hidden: boolean;
    active: boolean;
    omitted: boolean;
    /** Back to the list (`Reviews`) when opened from one of its rows. */
    up?: () => void;
    /** Back gesture for returning to the list. */
    upGesture?: BackGesture;
    inspect?: ReviewResult;
    consult?: ReviewResult;
    discuss?: Discuss;
    talkAbout?: DiscussionAction;
    onSent?: () => void;
    /** Present for a colleague's PR opened from Reviews / Aujourd’hui / À ton retour: reuses this sheet without merge or owner-only acts. */
    review?: ReviewSheetInfo;
  }) {
    const box = useRef<HTMLElement>(null);
    const heading = useRef<HTMLHeadingElement>(null);
    const field = useRef<HTMLTextAreaElement>(null);
    const contents = useRef<Contents<string>>(null);
    const trigger = useRef<HTMLElement | null>(null);
    const focused = useRef<HTMLElement | null>(null);
    const pinned = usePinned(box);
    const pull = usePull(scope, pr, omitted || !scope.board.desktop.personalDetail);
    const refused = pull.problem === 'refused';
    const buildingTop = useRef<number>(undefined);
    const wasRefused = useRef(refused);
    useLayoutEffect(() => {
      const el = box.current;
      const part = el?.querySelector<HTMLElement>('[data-part=order-part][data-step=building]');
      if (el && part && refused && !wasRefused.current && el.scrollTop === 0 && buildingTop.current !== undefined) {
        const delta = part.getBoundingClientRect().top - buildingTop.current;
        if (delta > 0) el.scrollTop += delta;
      }
      wasRefused.current = refused;
      buildingTop.current = part?.getBoundingClientRect().top;
    });
    const still = useStill(box, false, () => contents.current?.asked);
    useLayoutEffect(() => contents.current?.track(true));

    const isReview = !!review;
    const sided = useMedia(beside);
    const folds = useMedia(folded);
    const [talkingOpen, open] = useState(false);
    const whole = !isReview && talkingOpen;
    const [told, tell] = useState(false);
    const [slot, hold] = useState<HTMLElement | null>(null);
    const [levels, level] = useState<HTMLElement | null>(null);
    const [handled, under] = useState<HTMLElement | null>(null);
    const [unreadState, setUnreadState] = useState<{ head?: string; left?: number }>({});
    const [resultStatus, setResultStatus] = useState<ResultStatus>({ shown: false });
    const [commentHead, setCommentHead] = useState<string>();
    const [handFocused, setHandFocused] = useState(false);
    const [bodyFocused, setBodyFocused] = useState(false);
    const [agentRef, setAgentRef] = useState<{ targetKey: string; ref: ChatReference }>();
    const swallowDouble = useRef<() => void>(undefined);
    useLayoutEffect(() => () => swallowDouble.current?.(), []);
    const [seenHead, setSeenHead] = useState<string | undefined>(pr.head ?? undefined);
    const wasHidden = useRef(hidden);
    useLayoutEffect(() => {
      if ((wasHidden.current && !hidden) || (!seenHead && pr.head)) setSeenHead(pr.head ?? undefined);
      wasHidden.current = hidden;
    }, [hidden, pr.head, seenHead]);
    const handDraft = draftAt<string>(`${cachePrefix(scope)}pull:${identity(pr)}:hand:draft`).use();

    const now = scope.board.at;
    const snapshotOnly = !scope.board.desktop.personalDetail;
    const githubStale = scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
    const readingStale = omitted || scope.disabled || githubStale;
    const { page, detail, fileTime, demo, busy, stale, valid, unread: detailUnread } = pull;
    const { item: demoLink } = useWebLink(demo?.demo ?? undefined);
    const unread = detail && unreadState.head === pr.head ? unreadState.left : undefined;
    const count = useCallback((left?: number) => setUnreadState({ head: pr.head ?? undefined, left }), [pr.head]);
    const canReadPull = valid && !snapshotOnly;
    // Calm fallback only when the colleague PR has never been read yet; after a good reading, keep it dated and warn.
    const quietUnavailable = isReview && pull.problem === 'unavailable' && !detail;
    const visibleProblem = pull.problem === 'refused' || quietUnavailable ? undefined : pull.problem;
    const problem = visibleProblem && problemText(isReview)[visibleProblem];
    const blocked = busy || stale || !!visibleProblem || refused;
    const readsPull = canReadPull && !quietUnavailable && !(refused && !detail);
    useLayoutEffect(() => {
      if (busy) return;
      const origin = trigger.current;
      trigger.current = null;
      const previous = focused.current;
      const disabled = previous?.matches(':disabled');
      if (!active || (omitted && previous?.matches('[data-part=pr-result]'))) return;
      if (document.activeElement !== document.body && !(disabled && document.activeElement === previous)) return;
      if (origin?.isConnected && !origin.matches(':disabled')) origin.focus({ preventScroll: true });
      else if (origin || disabled || (previous && !previous.isConnected)) heading.current?.focus({ preventScroll: true });
    });
    function load(part: 'detail' | 'files' | 'demo', keep = false) {
      if (isReview && part === 'demo') return Promise.resolve();
      trigger.current = document.activeElement === focused.current ? focused.current : null;
      return pull.load(part, keep);
    }

    const prUrl = `https://github.com/${pr.repo}/pull/${pr.number}`;
    const group = isReview ? undefined : groupOfPull(pr, scope.board);
    const rawHeld = useLeftToSend(scope, prUrl);
    const held = isReview ? 0 : rawHeld;

    // In review mode, cut agent ownership and corrections at one place so the margin never gets an agent, field, correction, or send key.
    const holds = (m: Member) => { const mp = memberPull(m); return !!mp && identity(mp) === identity(pr); };
    const allMatches = scope.board.desktop.missions.filter((mission) => mission.members.some(holds));
    const matches = isReview ? [] : allMatches;
    const holderCount = matches.length;
    const linkedMission = matches.length === 1 ? matches[0] : undefined;
    const linked = linkedMission && foremost(linkedMission.members.filter(holds), scope.board);
    const member = linkedMission
      ? (linkedMission.members.find((m) => holds(m) && !isFinished(m)) ?? linkedMission.members.find(holds))
      : undefined;
    const target = addressOf(scope, member);
    const targetKey = JSON.stringify(target);
    const liveAgent = !!member && !isFinished(member) && !!target;
    const canMessageAgent = !isReview && liveAgent && hears(member) && !!scope.board.desktop.agentSend;
    const corrects = canMessageAgent;
    useLayoutEffect(() => {
      setAgentRef((was) => (was && canMessageAgent && was.targetKey === targetKey ? was : undefined));
    }, [targetKey, canMessageAgent]);
    useLayoutEffect(() => {
      setAgentRef(undefined);
    }, [handDraft]);
    const shownHolder = allMatches.length === 1
      ? (allMatches[0].members.find((m) => holds(m) && !isFinished(m)) ?? allMatches[0].members.find(holds))
      : undefined;
    const holderNames = allMatches.map((m) => shortName(m.name, scope.board));
    const by = shownHolder
      ? (shownHolder.pane?.harness ? providerLabel(shownHolder.pane.harness) : shortName(shownHolder.id, scope.board))
      : allMatches.length > 0
        ? holderNames.join(', ')
        : 'Personne';
    const marginSub = allMatches.length === 0 ? 'n’est dessus' : undefined;

    const seenPullObj = useMemo<SeenPull>(
      () => ({
        repo: pr.repo,
        number: pr.number,
        url: prUrl,
        state: pullState(pr.fact, scope.board),
        ...(pr.head && valid ? { known: { title: pr.title, head: pr.head, mark: pr.fact + ' · ' + pr.updatedAt } } : {}),
      }),
      [pr.repo, pr.number, prUrl, pr.fact, pr.title, pr.head, pr.updatedAt, scope.board, valid],
    );

    const headChanged = !isReview && !!pr.head && !!seenHead && pr.head !== seenHead;
    /** Merge is offered only once `detail` has been read for this exact `pr.head`, whatever freshness. Never on a colleague's PR. */
    const detailRead = !isReview && valid && (!scope.board.desktop.personalDetail || (!!detail && page?.head === pr.head)) && !pull.problem;
    const ownerFoot = isReview
      ? undefined
      : pullFoot({
          pr,
          group,
          board: scope.board,
          detail,
          unread,
          held,
          omitted,
          offline: scope.disabled,
          hasReviewRequest: !!consult,
          detailRead,
          headChanged,
          problem: !!pull.problem,
        });
    const colleagueFoot = review
      ? reviewFoot({
          requested: refused ? undefined : review.requested,
          causes: review.causes,
          failed: review.failed,
          done: review.done,
          board: scope.board,
          detail,
          unread,
          offline: scope.disabled,
          requestsUnavailable: review.requestsUnavailable,
          requestsAt: review.requestsAt,
          detailFailed: !!detail && (!!visibleProblem || refused),
          detailAt: page?.at,
          refused,
        })
      : undefined;
    const foot = colleagueFoot
      ? { ...colleagueFoot, needsRead: false, canAskReview: false }
      : ownerFoot!;
    const openThreads = detail?.threads.filter((t) => t.resolved === false).length ?? 0;
    const hasFeedback = isReview ? false : group === 'feedback' || openThreads > 0;
    const showOwnerReview = !snapshotOnly || hasFeedback || group === 'announce' || group === 'blocked' || !!handDraft || handFocused;
    const steps = review
      ? reviewSteps({
          requested: !refused && !!review.requested,
          causes: review.causes,
          failed: review.failed,
          done: review.done,
          detail,
          trackingCount: review.trackingCount,
          unread,
          stale: !!foot.datedAt,
          requestsUnavailable: review.requestsUnavailable,
          refused,
        })
      : pullSteps({ group, detail, unread, canMerge: foot.canMerge, stale: !!foot.datedAt, result: resultStatus, snapshotOnly, showReview: showOwnerReview });
    const acknowledgeHead = () => {
      flushSync(() => {
        if (!sided) open(false);
        setSeenHead(pr.head ?? undefined);
      });
      still.toTop();
      heading.current?.focus({ preventScroll: true });
    };

    const sortedChecks = detail ? [...detail.checks.items].sort((a, b) => checkRank(a.status) - checkRank(b.status)) : [];
    const activeChecks = sortedChecks.filter((c) => c.status !== 'SKIPPED');
    const skippedChecks = sortedChecks.filter((c) => c.status === 'SKIPPED');
    const failedCount = sortedChecks.filter((c) => checkRank(c.status) === 0).length;
    const runningCount = sortedChecks.filter((c) => checkRank(c.status) === 1).length;
    const passedCount = sortedChecks.filter((c) => c.status === 'SUCCESS').length;
    const otherCount = activeChecks.length - failedCount - runningCount - passedCount;
    const ciCounts = [
      failedCount && `${failedCount} en échec`,
      runningCount && `${runningCount} en cours`,
      passedCount && `${passedCount} réussi${passedCount > 1 ? 's' : ''}`,
      otherCount && `${otherCount} autre${otherCount > 1 ? 's' : ''}`,
      skippedChecks.length && `${skippedChecks.length} ignoré${skippedChecks.length > 1 ? 's' : ''}`,
    ].filter(Boolean).join(' · ');
    const received = sortedChecks.length;
    const sample = received ? `${received} contrôle${received > 1 ? 's' : ''} reçu${received > 1 ? 's' : ''}` : 'Aucun contrôle reçu';

    const general = detail?.comments.items.length ?? 0;
    const threads = detail?.threads ?? [];
    const resolved = threads.filter((t) => t.resolved === true).length;
    const unknownThreads = threads.length - resolved - openThreads;
    const partialDiscussion = detail?.partial || detail?.comments.partial || threads.some((t) => t.discussion.partial);
    const [domFeedback, setDomFeedback] = useState(hasFeedback);
    if (!bodyFocused && !handFocused && domFeedback !== hasFeedback) setDomFeedback(hasFeedback);
    const firstComment = threads.find((t) => t.resolved === false)?.discussion.items[0] ?? detail?.comments.items[0];
    useLayoutEffect(() => {
      const focusedEl = document.activeElement;
      if (focusedEl instanceof HTMLElement && focusedEl.matches('[data-part=changed-comment]') && box.current?.contains(focusedEl)) {
        focusedEl.scrollIntoView({ block: 'nearest' });
      }
    }, [detail, fileTime, hasFeedback, commentHead]);

    /** Where the page was read when its talk took its place, and where the talk stood across rotations. */
    const left = useRef(0);
    const talkAt = useRef<{ end: boolean; row?: string; top?: number }>({ end: true });
    const talking = useCallback((to: boolean) => {
      if (to && !whole && box.current) {
        left.current = box.current.scrollTop;
        talkAt.current = { end: true };
      }
      open(to);
      tell(false);
    }, [whole]);
    const layout = useRef({ whole, sided });
    useLayoutEffect(() => {
      const el = box.current;
      if (!el) return;
      const track = () => {
        if (layout.current.sided !== matchMedia(beside).matches) return;
        if (!layout.current.whole || layout.current.sided) left.current = el.scrollTop;
        else talkAt.current = still.where();
      };
      for (const moves of ['scroll', 'click']) el.addEventListener(moves, track, { passive: true });
      return () => {
        for (const moves of ['scroll', 'click']) el.removeEventListener(moves, track);
      };
    }, []);
    useLayoutEffect(() => {
      const was = layout.current;
      layout.current = { whole, sided };
      if (!was.whole) return;
      if (!whole || (!was.sided && sided)) still.toTop(was.sided ? box.current!.scrollTop : left.current);
      else if (was.sided && !sided) {
        if (talkAt.current.end) still.toEnd();
        else still.at(talkAt.current.row, talkAt.current.top);
      }
    }, [whole, sided]);
    const closeTalk = useCallback(() => {
      flushSync(() => talking(false));
      if (adrift() || document.activeElement?.matches('[data-hides=field] textarea')) heading.current?.focus({ preventScroll: true });
    }, [talking]);

    useBack(active && !!up, () => up!(), 'sheet', upGesture);
    useBack(active && whole, closeTalk, 'sheet');

    function go(step: string) {
      if (whole && (step === 'ready' ? folds : !sided)) flushSync(() => open(false));
      if (step === 'ready') {
        flushSync(() => tell(true));
        contents.current?.ask(step);
        const actEl = box.current?.querySelector<HTMLElement>('[data-part=act]');
        (actEl ?? box.current?.querySelector<HTMLElement>('.order-notes'))?.focus({ preventScroll: !!actEl });
        return;
      }
      const part = box.current?.querySelector<HTMLElement>(`[data-part=order-part][data-step=${step}]`);
      if (!part) return;
      if (told) flushSync(() => tell(false));
      part.scrollIntoView({ block: 'start' });
      contents.current?.ask(step);
      still.hold();
      part.querySelector<HTMLElement>('h2')?.focus({ preventScroll: true });
    }

    function onKey(e: KeyboardEvent<HTMLElement>) {
      if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent) || behindModal(e.nativeEvent) || !e.currentTarget.contains(e.target as Node)) return;
      const writes = e.target instanceof HTMLTextAreaElement;
      if (whole && !(writes && sided)) closeTalk();
      else if (!writes && !up) return;
      else if (!writes) up!();
      if (writes) heading.current?.focus({ preventScroll: true });
      e.preventDefault();
    }

    const markHead = () => setCommentHead(detail ? (pr.head ?? undefined) : undefined);
    const openChief = talkAbout
      ? () => {
          markHead();
          talkAbout.open(
            isReview
              ? { label: `la PR ${pr.repo} #${pr.number}`, canonical: `review:${pr.repo}#${pr.number}` }
              : { label: `la PR #${pr.number} · ${pr.repo}`, canonical: `pr:${pr.repo}#${pr.number}` },
          );
        }
      : discuss && linkedMission
        ? () => { markHead(); discuss(linkedMission.id, linkedMission.name); }
        : undefined;
    const openResult = !isReview && inspect ? () => { markHead(); inspect({ repo: pr.repo, number: pr.number }); } : undefined;
    const openReviewRequest = !isReview && consult ? () => { markHead(); consult({ repo: pr.repo, number: pr.number }); } : undefined;
    const write = target ? () => { flushSync(() => talking(true)); onToField(field.current); } : openChief;
    const refreshDetail = () => { setCommentHead(undefined); return load('detail', true); };

    const cleanTitle = stripBidi(pr.title);
    const displayTitle = cleanTitle || `${pr.repo} #${pr.number}`;
    const { subject, context } = cleanTitle ? pullHeading(cleanTitle) : { subject: displayTitle, context: undefined };
    const peers = [page?.base, ...(scope.board.prs?.groups ?? []).flatMap((g) => g.items.map((item) => item.head))];
    const headState = isReview
      ? foot.datedAt
        ? `état ${dated('de', foot.datedAt, now)}`
        : !review.requested && page?.at
          ? `lue ${dated('à', page.at, now)}`
          : undefined
      : foot.datedAt
        ? `état ${dated('de', foot.datedAt, now)}`
        : group === 'announce'
          ? 'prête à être relue'
          : page?.at
            ? `lue ${dated('à', page.at, now)}`
            : undefined;
    const footTitle = isReview
      ? foot.datedAt
        ? `${foot.word}, d’après l’état ${dated('de', foot.datedAt, now)}`
        : foot.word
      : !foot.needsRead && foot.datedAt && group === 'merge'
        ? `Prêt, d’après l’état ${dated('de', foot.datedAt, now)}`
        : foot.word;

    const reviewSays = detail
      ? `${general} commentaire${general > 1 ? 's généraux' : ' général'} · ${threads.length} fil${threads.length === 1 ? '' : 's'}${
          threads.length ? ` · ${openThreads} ouvert${openThreads > 1 ? 's' : ''} · ${resolved} résolu${resolved > 1 ? 's' : ''}${unknownThreads ? ` · ${unknownThreads} de statut inconnu` : ''}` : ''
        }`
      : undefined;

    /** After « Reprendre », swallow the second click of a double-click so it cannot hit whatever slid under the pointer. */
    function guardDoubleHandoff() {
      swallowDouble.current?.();
      const stop = () => {
        for (const ev of ['mousedown', 'mouseup', 'click', 'dblclick'] as const)
          window.removeEventListener(ev, onMouse, true);
        window.removeEventListener('keydown', stop, true);
        window.clearTimeout(timer);
        swallowDouble.current = undefined;
      };
      const onMouse = (e: Event) => {
        const count = 'detail' in e ? (e as MouseEvent).detail : 0;
        if (count >= 2 || e.type === 'dblclick') {
          e.preventDefault();
          e.stopPropagation();
        } else if (e.type === 'mousedown' && count === 1) {
          stop();
        }
      };
      const timer = window.setTimeout(stop, 400);
      for (const ev of ['mousedown', 'mouseup', 'click', 'dblclick'] as const)
        window.addEventListener(ev, onMouse, true);
      window.addEventListener('keydown', stop, true);
      swallowDouble.current = stop;
    }

    const reviewBlock = (
      <Part step="reviewing" name={hasFeedback ? 'Le retour' : 'Relecture'} says={reviewSays}>
        {commentHead && commentHead !== pr.head && (
          <p role="status" tabIndex={-1} data-part="changed-comment" className="scroll-my-2 text-sm text-foreground">
            La révision a changé. Vérifie les commentaires de la nouvelle version.
          </p>
        )}
        {group === 'announce' && (
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="m-0 text-sm text-muted-foreground">Personne n’a encore été prévenu.</p>
            {openReviewRequest && <Button variant="outline" onClick={openReviewRequest}>Demander une relecture…</Button>}
          </div>
        )}
        {partialDiscussion && <StatusLabel as="p" tone="warning" className="m-0 text-sm">Discussions partielles</StatusLabel>}
        {detail && (
          <>
            {threads.length > 0 && (
              <div className="grid gap-3">
                {detail.partial && (
                  <p className="m-0 text-sm text-muted-foreground">
                    Lecture partielle · 20 premiers fils, 5 commentaires par fil et 750 caractères par commentaire au maximum.
                  </p>
                )}
                {threads.map((thread, i) => (
                  <div key={i} className="order-found rounded-lg border border-border p-3.5">
                    <p className="m-0 text-xs text-muted-foreground">
                      <span className="font-medium text-foreground">{showBidi(thread.path)}</span>
                      {thread.line != null ? ' · ligne ' + thread.line : thread.originalLine != null ? ' · ligne d’origine ' + thread.originalLine : ''}{' '}
                      · {thread.resolved == null ? 'Résolution inconnue' : thread.resolved ? 'Résolu' : 'Ouvert'}
                      {thread.outdated ? ' · Obsolète' : thread.outdated == null ? ' · Révision inconnue' : ''}
                    </p>
                    <Comments repo={pr.repo} data={thread.discussion} now={now} />
                  </div>
                ))}
              </div>
            )}
            {(detail.comments.items.length > 0 || detail.comments.partial) && (
              <div className="order-found">
                <h3>Commentaires généraux</h3>
                {detail.comments.partial && (
                  <p className="m-0 text-xs text-muted-foreground">Les 20 derniers commentaires au maximum, 750 caractères par commentaire.</p>
                )}
                <Comments repo={pr.repo} data={detail.comments} now={now} />
              </div>
            )}
            {!threads.length && !detail.comments.items.length && group !== 'announce' && !isReview && (
              <p className="m-0 text-sm text-muted-foreground">Aucun commentaire pour le moment.</p>
            )}
          </>
        )}
        {!detail && !busy && !detailUnread && !snapshotOnly && group !== 'announce' && !isReview && (
          <p className="m-0 text-sm text-muted-foreground">Commentaires non lus.</p>
        )}
        {isReview && review.tracking}
        {!isReview && ((!target && (hasFeedback || group === 'blocked')) || !!handDraft || handFocused) && (
          <Handoff
            scope={scope}
            pr={pr}
            url={prUrl}
            talkAbout={talkAbout}
            agentName={canMessageAgent ? by : undefined}
            onHandToAgent={canMessageAgent ? (wrote, taken) => {
              guardDoubleHandoff();
              flushSync(() => {
                setAgentRef({
                  targetKey,
                  ref: {
                    label: `la PR #${pr.number} · ${pr.repo}`,
                    canonical: `pr:${pr.repo}#${pr.number}`,
                    wrote,
                    taken,
                  },
                });
                if (folds) open(true);
              });
              onToField(field.current);
            } : undefined}
            onFocusChange={setHandFocused}
          />
        )}
      </Part>
    );

    const footButton = isReview ? (
      <PullButton key="review-github" pr={{ number: pr.number, url: prUrl }} merge={false} verb="Relire" variant="default" />
    ) : foot.canMerge ? (
      <PullButton key={`merge:${pr.head ?? ''}`} pr={{ number: pr.number, url: prUrl }} merge variant="default" />
    ) : foot.needsRead ? (
      <Button key={`read:${pr.head ?? ''}`} variant="default" onClick={acknowledgeHead}>Lire le nouveau commit</Button>
    ) : foot.canAskReview && openReviewRequest ? (
      <Button key="ask-review" variant="default" onClick={openReviewRequest}>Demander une relecture…</Button>
    ) : group !== 'merge' || !detailRead ? (
      <PullButton key="open" pr={{ number: pr.number, url: prUrl }} merge={false} variant="outline" />
    ) : undefined;

    const marginNotes = (
      <>
        {holderCount === 0 && (hasFeedback || isReview) && firstComment && (
          <div className="rounded-lg border border-border bg-popover p-3 text-sm text-foreground under:hidden">
            <p className="m-0"><strong className="font-semibold">{firstComment.author ?? 'Relecteur'}.</strong> {firstComment.text}</p>
            {firstComment.at && <span className="mt-1 block text-xs text-muted-foreground">GitHub, {dateLabel(firstComment.at, now)}</span>}
          </div>
        )}
        {linkedMission && linked && (
          <div className="text-sm">
            <h3 className="m-0 font-semibold text-foreground">Mission liée</h3>
            <p className="mt-1 text-xs text-muted-foreground">
              <span title={wholeName(linkedMission.name, scope.board)}>{shortName(linkedMission.name, scope.board)}</span> · {linked.text}
            </p>
          </div>
        )}
        {matches.length > 1 && (
          <div className="text-sm">
            <h3 className="m-0 font-semibold text-foreground">Missions liées</h3>
            <ul className="mt-1 grid gap-1 p-0 text-xs text-muted-foreground">
              {matches.map((mission) => {
                const top = foremost(mission.members.filter(holds), scope.board);
                return (
                  <li key={mission.id} className="list-none">
                    <span title={wholeName(mission.name, scope.board)}>{shortName(mission.name, scope.board)}</span>
                    {top && ` · ${top.text}`}
                  </li>
                );
              })}
            </ul>
          </div>
        )}
      </>
    );

    const mainColumn = (
      <div key="main" className="lone-main">
        {isReview ? (
          <Part step="ask" name="La demande">
            {review.requestsUnavailable && (
              <StatusLabel as="p" tone="warning" className="m-0 text-sm">
                Demandes GitHub indisponibles · état {dated('de', review.requestsAt ?? now, now)}
              </StatusLabel>
            )}
            {review.requested && !refused && (
              <>
                <p className="m-0 text-sm text-foreground">Une relecture t’est demandée.</p>
                <p className="m-0 text-sm text-muted-foreground">
                  {detail
                    ? 'Lis les changements ici, puis publie ton avis sur GitHub.'
                    : 'Ouvre la PR sur GitHub pour lire ses changements et publier ton avis.'}
                </p>
              </>
            )}
            {refused && !review.causes.length && !review.requestsUnavailable && (
              <>
                <p className="m-0 text-sm text-foreground">La demande a changé sur GitHub.</p>
                <p className="m-0 text-sm text-muted-foreground">
                  Ouvre la PR sur GitHub pour voir son état actuel.
                </p>
              </>
            )}
            {review.causes.length > 0 ? (
              <>
                {review.trackingCount === 0 && <h3 className="m-0 text-base/6 font-semibold text-foreground">{review.headline}</h3>}
                {review.advice && <p className="m-0 text-sm text-foreground">{review.advice}</p>}
                <div className="flex flex-wrap gap-2">
                  {review.causes.map((cause) => (
                    <StatusLabel key={cause} badge tone={cause === 'Échec de la relecture' ? 'destructive' : 'warning'}>
                      {cause}
                    </StatusLabel>
                  ))}
                </div>
              </>
            ) : !review.requested && !refused && !review.requestsUnavailable ? (
              <p className="m-0 text-sm text-muted-foreground">
                {review.trackingCount > 0 ? 'PR suivie par Fleet · aucune alerte dans ce relevé.' : review.headline}
              </p>
            ) : null}
          </Part>
        ) : (
          <ResultSection
            scope={scope}
            pull={valid ? seenPullObj : null}
            head={pr.head ?? undefined}
            heard="never"
            active={active && (sided || !whole)}
            corrects={corrects}
            margin={sided && !whole ? levels : null}
            autoDemo={false}
            onStatus={setResultStatus}
          />
        )}
        <Part step="building" name="Changement" slot={hold}>
          {fileTime && <p className="m-0 text-xs text-muted-foreground">Dernière page lue {dated('à', fileTime, now)}</p>}
          {readsPull ? (
            <PullSection
              scope={scope}
              pull={seenPullObj}
              opens={sided ? Infinity : 0}
              active={active && (sided || !whole)}
              corrects={corrects}
              noCorrections={isReview}
              title={heading}
              holder={{ said: slot, left: count, margin: sided && !whole ? levels : null, handled }}
              source={pull}
            />
          ) : (
            <ToFiles pull={{ number: pr.number, url: prUrl }} />
          )}
        </Part>
        {(!isReview && !snapshotOnly) || !!detail ? (
          <Part step="description" name="Description">
            {detail ? (
              detail.body.trim() ? <Markdown repo={pr.repo} body={detail.body} className="max-w-[78ch]" /> : <p className="m-0 text-sm text-muted-foreground">Aucune description.</p>
            ) : !busy && !detailUnread && <p className="m-0 text-sm text-muted-foreground">Description non lue.</p>}
          </Part>
        ) : null}
        {!isReview && !snapshotOnly && (
          <Part step="demo" name="Démo">
            {demo?.at && (
              <p className="m-0 text-sm">
                {dateLabel(demo.at, now)} ·{' '}
                {demoLink ? (
                  <CopyButton label="Copier le lien de la démo" value={demoLink.url} />
                ) : (
                  <>
                    {demo.availability === 'pending' ? 'Déploiement en cours.'
                      : demo.availability === 'failed' ? 'Échec du déploiement.'
                      : demo.availability === 'inactive' ? 'Démo inactive.'
                      : 'Aucune démo confirmée.'}{' '}
                    Consulte les captures dans les preuves Fleet si elles sont disponibles.
                  </>
                )}
              </p>
            )}
            <div>
              <Button variant="outline" disabled={blocked} during="Recherche…" onClick={() => load('demo')}>Chercher une démo</Button>
            </div>
          </Part>
        )}
      </div>
    );
    const sideColumn = (isReview || !snapshotOnly) ? (
      <div key="side" className="lone-side">
        <Part step="checking" name="Contrôles" says={detail ? ciCounts || sample : undefined}>
          {detail ? (
            <>
              {detail.checks.partial ? (
                <StatusLabel as="p" tone="warning" className="m-0 text-sm">Contrôles partiels · {sample} · 50 au maximum</StatusLabel>
              ) : (
                <p className="m-0 text-sm text-muted-foreground">{sample} · {detail.checks.summary ? checkLabel(detail.checks.summary) : 'Bilan inconnu'}</p>
              )}
              {activeChecks.length > 0 && (
                <CheckList
                  items={activeChecks}
                  label="Contrôles GitHub"
                  scope={scope}
                  target={scope.board.desktop.checkLog ? pullCheckTarget(pr) : null}
                  partial={detail.checks.partial}
                  newer={
                    headChanged
                      ? { label: 'Lire le nouveau commit', act: acknowledgeHead }
                      : { label: 'Actualiser le détail', act: refreshDetail, disabled: busy || stale }
                  }
                />
              )}
              {skippedChecks.length > 0 && (
                <Disclosure className="border-t border-b-0 pt-1" summary={`${skippedChecks.length} contrôle${skippedChecks.length > 1 ? 's' : ''} ignoré${skippedChecks.length > 1 ? 's' : ''}`}>
                  <CheckList items={skippedChecks} label="Contrôles ignorés" muted />
                </Disclosure>
              )}
            </>
          ) : isReview ? (
            <p className="m-0 text-sm text-muted-foreground">Contrôles disponibles sur GitHub.</p>
          ) : !busy && !detailUnread && <p className="m-0 text-sm text-muted-foreground">Contrôles non lus.</p>}
        </Part>
      </div>
    ) : null;
    const reviewColumn = (isReview || showOwnerReview) ? (
      <div key="review" className="lone-review">
        {reviewBlock}
      </div>
    ) : null;

    const footActions = (openResult || (openChief && !target)) && (
      <div className="flex flex-wrap gap-2">
        {openResult && <Button variant="outline" data-part="pr-result" onClick={openResult}>Voir le résultat</Button>}
        {openChief && !target && (
          <Button variant="outline" data-part="pr-discussion" onClick={openChief}>
            {talkAbout?.label ?? 'En parler à Fleet'}
            <ArrowUpRight aria-hidden className="size-3.5" />
          </Button>
        )}
      </div>
    );

    return (
      <section
        ref={box}
        hidden={hidden}
        aria-label={isReview ? 'Détail de la review' : snapshotOnly ? 'PR GitHub' : 'Détail GitHub'}
        data-part="sheet"
        data-pull={identity(pr)}
        data-target={pullKey(isReview ? 'reviews' : 'personal', pr)}
        data-talk={whole || undefined}
        data-offline={scope.disabled || undefined}
        className="scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none] data-offline:**:data-[part=turning]:animate-none"
        onFocusCapture={(event) => { focused.current = event.target; trigger.current = null; }}
        onScroll={() => contents.current?.track()}
        onKeyDown={onKey}
      >
        <article aria-label={displayTitle} className="order-one">
          <div className="order-sheet">
            <header className="order-head">
              <div data-part="meta">
                {up && (
                  <Button variant="ghost" data-part="up" className="gap-1 px-1.5 text-[0.78125rem]/4.5 font-normal" onClick={up}>
                    <ChevronLeft aria-hidden className="-ml-1.5 size-4" />
                    Reviews
                  </Button>
                )}
                <span>{pr.repo}</span>
                <PullLink pr={{ number: pr.number, url: prUrl }} />
                {(isReview ? review.latestAt : pr.updatedAt) && (
                  <span className="under:hidden">{dated('à', (isReview ? review.latestAt : pr.updatedAt)!, now)}</span>
                )}
                <div className="ml-auto flex items-center gap-1">
                  {canReadPull && (detail || visibleProblem || quietUnavailable || refused) && (
                    <Button variant="ghost" className="px-2 py-1 text-[0.78125rem]/4.5 font-normal" disabled={busy || stale} during="Lecture…" onClick={refreshDetail}>
                      <RefreshCw aria-hidden className="size-3.5" />
                      {detail ? 'Actualiser le détail' : 'Lire sur GitHub'}
                    </Button>
                  )}
                  {(canReadPull || openResult || openReviewRequest || openChief) && (
                    <ToolMenu
                      side="bottom"
                      align="end"
                      trigger={<Button variant="ghost" size="icon" aria-label="Autres actions"><Ellipsis aria-hidden className="size-4" /></Button>}
                    >
                      {canReadPull && (
                        <ToolLine tool={{ label: detail ? 'Actualiser le détail' : 'Lire sur GitHub', disabled: busy || stale || !valid, open: refreshDetail }} />
                      )}
                      {openResult && <ToolLine tool={{ label: 'Voir le résultat', open: openResult }} />}
                      {openReviewRequest && <ToolLine tool={{ label: 'Demander une relecture…', open: openReviewRequest }} />}
                      {openChief && (<>{(canReadPull || openResult || openReviewRequest) && <MenuRule />}<ToolLine tool={{ label: talkAbout?.label ?? 'En parler à Fleet', open: openChief }} /></>)}
                    </ToolMenu>
                  )}
                </div>
              </div>
              <div data-part="name">
                <h1 ref={heading} tabIndex={-1} className="outline-none" title={context ? displayTitle : undefined}>{subject}</h1>
                <p>
                  <b>{isReview ? foot.word : 'Ta PR'}</b>
                  {context && <span>{context}</span>}
                  {headState && <span>{headState}</span>}
                </p>
              </div>
              <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
                {detail && page?.at ? (
                  <span className="inline-flex flex-wrap items-center gap-x-2 gap-y-1">
                    <GitBranch aria-hidden className="size-3.5 shrink-0" />
                    <span>
                      {isReview && 'Auteur de la PR : '}
                      <span className="font-medium text-foreground">{detail.author}</span>
                    </span>
                    <code className="rounded-xs bg-secondary px-1 text-xs text-foreground">{detail.branch} → {detail.baseBranch}</code>
                    <span>· GitHub lu {dated('à', page.at, now)}</span>
                  </span>
                ) : isReview && review.requested?.author ? (
                  <span>Auteur de la PR : <strong className="font-medium text-foreground">{stripBidi(review.requested.author)}</strong></span>
                ) : readsPull && (busy || detailUnread) ? <span role="status">Lecture en cours…</span> : null}
                {pr.head ? <Revision head={pr.head} peers={peers} /> : isReview && review.revisionLabel && <span className="font-mono">{review.revisionLabel}</span>}
              </div>
              {!isReview && !snapshotOnly && !valid && <p className="mt-2 text-sm">Lecture détaillée indisponible sans révision complète.</p>}
              {busy && detail && <p role="status" className="sr-only">Lecture en cours…</p>}
              {refused && (
                <p role="status" data-part="review-refused" className="mt-2 text-sm text-muted-foreground">
                  {isReview ? 'Cette relecture ne t’est plus demandée en ton nom.' : 'Cette PR n’est plus accessible ici.'}{' '}
                  <WebLink href={prUrl} text="Ouvrir sur GitHub" label={`Ouvrir la PR ${pr.number} sur GitHub`} />
                </p>
              )}
              {(problem || (readingStale && (!isReview || detail))) && (
                <div className="mt-2 flex flex-wrap items-baseline gap-x-2 gap-y-1">
                  <StatusLabel as="p" tone="warning" className="text-sm">
                    {problem || (detail
                      ? omitted && scope.board.prs ? 'Dernière lecture disponible · PR absente du relevé partiel' : `Dernière lecture disponible · ${scope.lost ?? 'Données anciennes'}`
                      : 'Aucune lecture disponible pour cette PR.')}
                  </StatusLabel>
                  {visibleProblem && pull.problem !== 'changed' && (
                    <Button variant="link" className="h-auto border-0 p-0 text-sm text-foreground" disabled={busy || stale} during="Lecture…" onClick={refreshDetail}>
                      Réessayer
                    </Button>
                  )}
                </div>
              )}
            </header>

            {(valid || isReview || snapshotOnly) && <Steps ref={contents} row={pinned.steps} box={box} all={steps} go={go} />}

            <div
              className="order-body lone-body"
              data-wide={(isReview ? !!detail || review.trackingCount > 0 : !!detail || resultStatus.shown) || undefined}
              data-feedback={hasFeedback || undefined}
              onFocus={() => setBodyFocused(true)}
              onBlur={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setBodyFocused(false);
              }}
            >
              {domFeedback ? [reviewColumn, mainColumn, sideColumn] : [mainColumn, sideColumn, reviewColumn]}
            </div>
            {!isReview && valid && <Withdrawn scope={scope} pull={seenPullObj} shown={active} />}
          </div>

          <Margin
            scope={scope}
            title={displayTitle}
            lone={{
              mark: foot.mark,
              word: isReview
                ? refused
                  ? review.causes.length > 0
                    ? 'Suivi à vérifier'
                    : 'Plus demandée en ton nom'
                  : review.requested
                    ? 'Relecture demandée'
                    : review.requestsUnavailable
                      ? 'Demandes indisponibles'
                      : review.causes.length > 0
                        ? 'Suivi à vérifier'
                        : review.done
                          ? 'Suivi terminé'
                          : 'Suivi automatique'
                : pullState(pr.fact, scope.board),
              sub: marginSub,
              label: isReview ? 'PR d’un collègue' : 'État de la PR',
              notes: marginNotes,
            }}
            member={member}
            pull={isReview ? null : seenPullObj}
            seenHead={isReview ? undefined : (pr.head ?? undefined)}
            held={foot.canMerge}
            by={by}
            skew={0}
            offline={scope.disabled}
            shown={active}
            whole={whole}
            talk={talking}
            chief={openChief ? () => openChief() : undefined}
            onSent={onSent ?? (() => {})}
            folds={folds}
            acts={!!footButton || held > 0}
            told={false}
            field={field}
            head={pinned.who}
            foot={pinned.foot}
            levels={level}
            handled={under}
            hold={(comes, keep) => !sided && still.hold(comes, keep)}
            toEnd={(asks) => !sided && still.toEnd(asks)}
            lead={(row) => !sided && still.lead(row)}
            talkAt={talkAt}
            reference={agentRef && agentRef.targetKey === targetKey ? agentRef.ref : undefined}
            onReferenced={() => {
              agentRef?.ref.taken?.();
              setAgentRef(undefined);
            }}
          >
            <LoneAct
              title={footTitle}
              mark={foot.mark}
              proved={foot.proved}
              left={foot.left}
              extra={
                isReview
                  ? !refused && review.requested
                    ? <p className="fact">Ta relecture comptera une fois confirmée par GitHub.</p>
                    : undefined
                  : group === 'merge' && held > 0
                    ? <p className="fact">Pour fusionner sans attendre, retire {held > 1 ? 'tes corrections' : 'ta correction'}.</p>
                    : undefined
              }
              actions={footActions}
              button={footButton}
              guardDouble={!isReview && foot.canMerge}
              folds={folds}
              open={told}
              unfold={tell}
              go={go}
              write={write}
            />
          </Margin>
        </article>
      </section>
    );
  },
  (was, now) =>
    was.hidden && now.hidden && was.scope.board.desktop.personalDetail === now.scope.board.desktop.personalDetail,
);
