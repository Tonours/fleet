import type { Tone } from '#components/status-label';
import { observed, type Snapshot } from './board.ts';
import { pullKey, type Personal } from './desktop.ts';
import { pullState } from './facts.ts';
import type { Look } from './OrderFlow';
import { checkRank, figure } from './pull.ts';
import type { PullDetail } from './usePull';

export interface LoneStep {
  id: string;
  name: string;
  count?: string;
  look: Look;
  says: string;
}

export interface LoneLeft {
  says: string;
  brief: string;
  to: string;
  tone?: 'attention' | 'warning';
}

const checkLabels: Record<string, string> = {
  SUCCESS: 'Réussi',
  FAILURE: 'Échec',
  PENDING: 'En attente',
  IN_PROGRESS: 'En cours',
  QUEUED: 'En file',
  WAITING: 'En attente',
  REQUESTED: 'Demandé',
  EXPECTED: 'Attendu',
  CANCELLED: 'Annulé',
  SKIPPED: 'Ignoré',
  TIMED_OUT: 'Délai dépassé',
  STARTUP_FAILURE: 'Échec au démarrage',
  ACTION_REQUIRED: 'Action requise',
  NEUTRAL: 'Neutre',
  ERROR: 'Erreur',
};

/** French label for a GitHub check status. */
export const checkLabel = (status: string) => checkLabels[status] ?? status;

/** Visual tone for a GitHub check status, reusing `OrderFlow`'s `Look`. */
export function checkLook(status: string): Look {
  const rank = checkRank(status);
  if (rank === 0) return 'destructive';
  if (rank === 1) return 'running';
  if (rank === 2) return 'success';
  return status === 'SKIPPED' ? 'muted' : 'next';
}

/** When GitHub last answered, only while the GitHub source is stale and observed. */
export function githubStaleAt(board: Snapshot): string | undefined {
  const github = board.sources.find((s) => s.stale && s.name.toLowerCase() === 'github');
  return github && observed(github) ? github.readAt! : undefined;
}

/** Which group of `board.prs` currently holds this pull request. */
export function groupOfPull(pr: Pick<Personal, 'repo' | 'number'>, board: Snapshot): string | undefined {
  const key = pullKey('personal', pr);
  return board.prs?.groups?.find((g) => g.items.some((item) => pullKey('personal', item) === key))?.key;
}

/** Full 40-character commit SHA required before offering a merge. */
export const isFullHead = (head?: string | null) => !!head && /^[0-9a-f]{40}$/i.test(head);

/** Exact merge guard: only a PR the daemon placed in `merge`, with a full head whose detail was read, present in the reading, online, with no unsent corrections, no read error, and on the commit the owner has read. */
export const canMergePull = ({
  group,
  omitted,
  offline,
  held,
  validHead = true,
  detailRead = true,
  headChanged = false,
  problem = false,
}: {
  group?: string;
  omitted: boolean;
  offline: boolean;
  held: number;
  validHead?: boolean;
  detailRead?: boolean;
  headChanged?: boolean;
  problem?: boolean;
}) => group === 'merge' && !omitted && !offline && held === 0 && validHead && detailRead && !headChanged && !problem;

const groupMeta: Record<string, { word: string; mark: Tone }> = {
  merge: { word: 'Prêt à fusionner', mark: 'attention' },
  feedback: { word: 'Un retour', mark: 'attention' },
  blocked: { word: 'Bloqué', mark: 'destructive' },
  announce: { word: 'À faire relire', mark: 'attention' },
  waiting: { word: 'En attente de review', mark: 'resting' },
  progress: { word: 'En cours', mark: 'resting' },
};

const plural = (n: number, one: string, many: string) => `${n} ${n > 1 ? many : one}`;

/** Checks, open review threads, conflicts, and unread files shared by owner and colleague PR sheets. */
function detailFindings(detail: PullDetail | undefined, unread: number | undefined, warnEmpty: boolean, conflicts = false) {
  const proved: string[] = [];
  const left: LoneLeft[] = [];
  if (detail) {
    const items = detail.checks.items;
    const active = items.filter((c) => c.status !== 'SKIPPED');
    const failed = active.filter((c) => checkRank(c.status) === 0).length;
    const running = active.filter((c) => checkRank(c.status) === 1).length;
    const passed = active.filter((c) => c.status === 'SUCCESS').length;
    if (failed > 0) left.push({ says: plural(failed, 'contrôle en échec', 'contrôles en échec'), brief: `${plural(failed, 'contrôle', 'contrôles')} en échec`, to: 'checking', tone: 'warning' });
    else if (running > 0) left.push({ says: plural(running, 'contrôle en cours', 'contrôles en cours'), brief: `${plural(running, 'contrôle', 'contrôles')} en cours`, to: 'checking' });
    else if (passed > 0 && !detail.checks.partial) proved.push(`Contrôles, ${plural(passed, 'réussi', 'réussis')}`);
    else if (!items.length) left.push({ says: 'Aucun contrôle reçu', brief: 'aucun contrôle', to: 'checking', tone: warnEmpty ? 'warning' : undefined });
    if (detail.checks.partial) left.push({ says: 'Contrôles partiels', brief: 'contrôles partiels', to: 'checking', tone: 'warning' });

    const openThreads = detail.threads.filter((t) => t.resolved === false).length;
    if (openThreads > 0) left.push({ says: plural(openThreads, 'fil de review ouvert', 'fils de review ouverts'), brief: plural(openThreads, 'fil ouvert', 'fils ouverts'), to: 'reviewing', tone: 'attention' });
    if (detail.partial || detail.comments.partial || detail.threads.some((t) => t.discussion.partial))
      left.push({ says: 'Discussions partielles', brief: 'discussions partielles', to: 'reviewing' });
  }
  if (conflicts) left.push({ says: 'Conflits avec la branche de base', brief: 'conflits avec la base', to: 'building', tone: 'warning' });
  if (unread === 0) proved.push('Plus aucun fichier à lire');
  else if (unread !== undefined && unread > 0) left.push({ says: `${figure(unread)} ${unread > 1 ? 'fichiers à lire' : 'fichier à lire'}`, brief: `${figure(unread)} ${unread > 1 ? 'fichiers' : 'fichier'} à lire`, to: 'building' });
  return { proved, left };
}

function checksStepOf(detail: PullDetail | undefined, stale: boolean): LoneStep {
  const checks = detail?.checks.items.filter((c) => c.status !== 'SKIPPED') ?? [];
  const hasFailed = checks.some((c) => checkRank(c.status) === 0);
  const hasRunning = checks.some((c) => checkRank(c.status) === 1);
  const allPassed = checks.some((c) => c.status === 'SUCCESS') && checks.every((c) => ['SUCCESS', 'NEUTRAL'].includes(c.status)) && !detail?.checks.partial;
  return {
    id: 'checking',
    name: 'Contrôles',
    look: stale ? 'muted' : hasFailed ? 'destructive' : hasRunning ? 'running' : allPassed ? 'success' : detail?.checks.partial ? 'warning' : 'next',
    says: stale ? 'lecture datée' : hasFailed ? 'en échec' : hasRunning ? 'en cours' : allPassed ? 'fait' : 'à vérifier',
  };
}

function changeStepOf(unread: number | undefined, stale: boolean, fallbackSays: string): LoneStep {
  return {
    id: 'building',
    name: 'Changement',
    count: unread !== undefined ? (unread ? `${figure(unread)} à lire` : 'tout lu') : undefined,
    look: stale ? 'muted' : unread ? 'read' : unread === 0 ? 'success' : 'next',
    says: stale ? 'lecture datée' : unread === 0 ? 'fait' : fallbackSays,
  };
}

/** Keeps one mounted sheet per open tab and updates each sheet's item in place across polls. */
export function reconcileSheets<T>(
  drawn: readonly { key: number; tab?: string; item: T }[],
  {
    held,
    tab,
    visible,
    selected,
    keyOf,
    pullOf,
    fresh,
  }: {
    held: readonly { id: string; pr?: string }[];
    tab?: string;
    visible: boolean;
    selected?: T;
    keyOf: (item: T) => string;
    pullOf: (item: T) => string;
    fresh?: (item: T) => T | undefined;
  },
) {
  const selection = selected ? keyOf(selected) : undefined;
  const workOf = (one: { tab?: string }) => held.find(({ id }) => id === one.tab);
  const left = drawn.filter((one) => !one.tab || workOf(one) || (visible && !tab && keyOf(one.item) === selection));
  let page =
    left.find((one) => keyOf(one.item) === selection && one.tab === tab) ??
    left.find((one) => keyOf(one.item) === selection && !(one.tab && tab));
  const kept = left.flatMap((one) => {
    if (one !== page) {
      if (workOf(one)?.pr !== pullOf(one.item)) return [];
      const next = fresh?.(one.item);
      return next && next !== one.item ? { ...one, item: next } : one;
    }
    const owner = one.tab ? workOf(one)?.id : tab;
    return owner === one.tab && selected === one.item ? one : { ...one, tab: owner, item: selected! };
  });
  if (selected && !page) {
    page = { key: Math.max(0, ...drawn.map(({ key }) => key)) + 1, tab, item: selected };
    kept.push(page);
  }
  const changed = kept.length !== drawn.length || kept.some((one, i) => one !== drawn[i]);
  return { kept, page, changed };
}

/** What is proved, what is not, and what the foot of a lone PR offers. */
export function pullFoot({
  pr, group, board, detail, unread, held, omitted, offline, hasReviewRequest, detailRead = true, headChanged = false, problem = false,
}: {
  pr: Personal;
  group?: string;
  board: Snapshot;
  detail?: PullDetail;
  unread?: number;
  held: number;
  omitted: boolean;
  offline: boolean;
  hasReviewRequest: boolean;
  detailRead?: boolean;
  headChanged?: boolean;
  problem?: boolean;
}) {
  const validHead = isFullHead(pr.head);
  const canMerge = canMergePull({ group, omitted, offline, held, validHead, detailRead, headChanged, problem });
  const needsRead = group === 'merge' && !omitted && !offline && held === 0 && validHead && detailRead && !problem && headChanged;
  const canAskReview = group === 'announce' && hasReviewRequest && !omitted && !offline;
  const datedAt = githubStaleAt(board) ?? (offline || omitted ? board.at : undefined);
  const { proved, left } = detailFindings(detail, unread, group === 'merge', /Conflicts with base/i.test(pr.fact));
  if (group === 'announce') left.push({ says: 'Personne n’a encore été prévenu', brief: 'relecture à demander', to: 'reviewing', tone: 'attention' });

  const base = (group ? groupMeta[group] : undefined) ?? { word: pullState(pr.fact, board), mark: 'resting' as Tone };
  const doubt = group === 'merge' && left.some(({ tone }) => tone === 'warning');
  const word = needsRead ? 'Un nouveau commit est là' : doubt ? 'Prêt, à regarder' : base.word;
  const mark: Tone = needsRead ? 'attention' : datedAt && group === 'merge' ? 'muted' : doubt ? 'warning' : base.mark;
  return { word, mark, datedAt, canMerge, needsRead, canAskReview, proved, left };
}

/** The steps row (state + table of contents) of a lone PR sheet. */
export function pullSteps({
  group,
  detail,
  unread,
  canMerge,
  stale,
  result,
  snapshotOnly = false,
  showReview = true,
}: {
  group?: string;
  detail?: PullDetail;
  unread?: number;
  canMerge: boolean;
  stale: boolean;
  result?: { shown: boolean; step?: [Look, string] };
  snapshotOnly?: boolean;
  showReview?: boolean;
}): LoneStep[] {
  const openThreads = detail?.threads.filter((t) => t.resolved === false).length ?? 0;
  const commentsTotal = (detail?.comments.items.length ?? 0) + (detail?.threads.length ?? 0);
  const hasFeedback = group === 'feedback' || openThreads > 0;

  const reviewStep: LoneStep = hasFeedback
    ? { id: 'reviewing', name: 'Le retour', count: openThreads ? plural(openThreads, 'ouvert', 'ouverts') : undefined, look: stale ? 'muted' : 'attention', says: stale ? 'lecture datée' : 'à toi' }
    : {
        id: 'reviewing',
        name: 'Relecture',
        count: group === 'announce' ? 'à demander' : commentsTotal ? plural(commentsTotal, 'commentaire', 'commentaires') : undefined,
        look: stale ? 'muted' : group === 'announce' ? 'attention' : group === 'merge' ? 'success' : group === 'waiting' ? 'running' : 'next',
        says: stale ? 'lecture datée' : group === 'announce' ? 'à demander' : group === 'merge' ? 'fait' : 'en cours',
      };
  const resultStep: LoneStep | undefined = result?.shown
    ? {
        id: 'result',
        name: 'Résultat',
        look: stale ? 'muted' : (result.step?.[0] ?? 'muted'),
        says: stale ? 'lecture datée' : (result.step?.[1] ?? 'à voir'),
      }
    : undefined;
  const changeStep = changeStepOf(unread, stale, 'fait');
  const checksStep = checksStepOf(detail, stale);
  const descriptionStep: LoneStep = { id: 'description', name: 'Description', look: 'next', says: '' };
  const demoStep: LoneStep = { id: 'demo', name: 'Démo', look: 'next', says: '' };
  const mergeStep: LoneStep = { id: 'ready', name: 'Fusion', look: canMerge ? (stale ? 'muted' : 'attention') : 'next', says: canMerge ? 'à toi' : 'à venir' };

  const headSteps = resultStep ? [resultStep, changeStep] : [changeStep];
  if (snapshotOnly) {
    return hasFeedback
      ? [reviewStep, ...headSteps, mergeStep]
      : [...headSteps, ...(showReview ? [reviewStep] : []), mergeStep];
  }
  return hasFeedback
    ? [reviewStep, ...headSteps, checksStep, descriptionStep, demoStep, mergeStep]
    : [...headSteps, checksStep, reviewStep, descriptionStep, demoStep, mergeStep];
}

/** What is proved, what is left, and what the foot of a colleague's PR offers. Never offers a merge. */
export function reviewFoot({
  requested,
  causes,
  failed,
  done,
  board,
  detail,
  unread,
  offline,
  requestsUnavailable = false,
  requestsAt,
  detailFailed = false,
  detailAt,
  refused = false,
}: {
  requested?: { title?: string; author?: string };
  causes: readonly string[];
  failed: boolean;
  done: boolean;
  board: Snapshot;
  detail?: PullDetail;
  unread?: number;
  offline: boolean;
  requestsUnavailable?: boolean;
  requestsAt?: string;
  detailFailed?: boolean;
  detailAt?: string;
  refused?: boolean;
}) {
  const datedAt =
    (requestsUnavailable ? requestsAt : undefined) ??
    githubStaleAt(board) ??
    (offline || requestsUnavailable ? board.at : undefined) ??
    (detailFailed ? (detailAt ?? board.at) : undefined);
  const { proved, left: detailLeft } = detailFindings(detail, unread, false);
  const left: LoneLeft[] = [
    ...(requestsUnavailable ? [{ says: 'Demandes GitHub indisponibles', brief: 'demandes indisponibles', to: 'ask', tone: 'warning' as const }] : []),
    ...causes.map((cause) => ({ says: cause, brief: cause, to: 'ask', tone: 'warning' as const })),
    ...detailLeft,
  ];

  const activeRequest = !refused && requested;
  const word = activeRequest
    ? 'À relire'
    : requestsUnavailable
      ? 'Demandes indisponibles'
      : causes.length > 0
        ? 'À vérifier'
        : refused
          ? 'Plus demandée'
          : done
            ? 'Relue'
            : 'Suivie par Fleet';
  const mark: Tone = failed
    ? 'destructive'
    : causes.length > 0 || requestsUnavailable
      ? 'warning'
      : activeRequest
        ? 'attention'
        : !refused && done
          ? 'success'
          : 'resting';
  return { word, mark, datedAt, canMerge: false as const, proved, left };
}

/** The steps row (state + table of contents) of a colleague's PR sheet. Never includes Fusion. */
export function reviewSteps({
  requested,
  causes,
  failed,
  done,
  detail,
  trackingCount,
  unread,
  stale,
  requestsUnavailable = false,
  refused = false,
}: {
  requested: boolean;
  causes: readonly string[];
  failed: boolean;
  done: boolean;
  detail?: PullDetail;
  trackingCount: number;
  unread?: number;
  stale: boolean;
  requestsUnavailable?: boolean;
  refused?: boolean;
}): LoneStep[] {
  const openThreads = detail?.threads.filter((t) => t.resolved === false).length ?? 0;
  const commentsTotal = (detail?.comments.items.length ?? 0) + (detail?.threads.length ?? 0);
  const alert = causes.length > 0 || requestsUnavailable;
  const activeRequest = !refused && requested;
  const settled = !refused && done;
  const due = activeRequest || openThreads > 0;

  const askStep: LoneStep = {
    id: 'ask',
    name: 'La demande',
    look: stale ? 'muted' : failed ? 'destructive' : alert ? 'warning' : activeRequest ? 'attention' : settled ? 'success' : 'resting',
    says: stale ? 'lecture datée' : alert ? 'à vérifier' : activeRequest ? 'à toi' : refused ? 'plus demandée' : settled ? 'fait' : 'suivie',
  };
  const changeStep = changeStepOf(unread, stale, 'à lire');
  const checksStep = checksStepOf(detail, stale);
  const reviewCount = openThreads
    ? plural(openThreads, 'ouvert', 'ouverts')
    : commentsTotal
      ? plural(commentsTotal, 'commentaire', 'commentaires')
      : trackingCount > 0
        ? plural(trackingCount, 'passage', 'passages')
        : undefined;
  const reviewStep: LoneStep = {
    id: 'reviewing',
    name: 'Relecture',
    count: reviewCount,
    look: stale ? 'muted' : failed ? 'destructive' : alert ? 'warning' : due ? 'attention' : settled ? 'success' : 'next',
    says: stale ? 'lecture datée' : alert ? 'à vérifier' : due ? 'à toi' : settled ? 'fait' : 'en cours',
  };
  const descriptionStep: LoneStep | undefined = detail ? { id: 'description', name: 'Description', look: 'next', says: '' } : undefined;
  const actStep: LoneStep = {
    id: 'ready',
    name: 'Ta relecture',
    look: stale ? 'muted' : activeRequest ? 'attention' : requestsUnavailable ? 'warning' : settled ? 'success' : 'next',
    says: stale ? 'lecture datée' : activeRequest ? 'à toi' : requestsUnavailable ? 'à vérifier' : refused ? 'sur GitHub' : settled ? 'fait' : 'suivie',
  };
  return [askStep, changeStep, checksStep, reviewStep, ...(descriptionStep ? [descriptionStep] : []), actStep];
}
