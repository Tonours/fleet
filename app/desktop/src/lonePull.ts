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

/** Which group of « Mes PR » currently holds this pull request. */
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
    else if (!items.length) left.push({ says: 'Aucun contrôle reçu', brief: 'aucun contrôle', to: 'checking', tone: group === 'merge' ? 'warning' : undefined });
    if (detail.checks.partial) left.push({ says: 'Contrôles partiels', brief: 'contrôles partiels', to: 'checking', tone: 'warning' });

    const openThreads = detail.threads.filter((t) => t.resolved === false).length;
    if (openThreads > 0) left.push({ says: plural(openThreads, 'fil de review ouvert', 'fils de review ouverts'), brief: plural(openThreads, 'fil ouvert', 'fils ouverts'), to: 'reviewing', tone: 'attention' });
    if (detail.partial || detail.comments.partial || detail.threads.some((t) => t.discussion.partial))
      left.push({ says: 'Discussions partielles', brief: 'discussions partielles', to: 'reviewing' });
  }
  if (/Conflicts with base/i.test(pr.fact)) left.push({ says: 'Conflits avec la branche de base', brief: 'conflits avec la base', to: 'building', tone: 'warning' });
  if (unread === 0) proved.push('Plus aucun fichier à lire');
  else if (unread !== undefined && unread > 0) left.push({ says: `${figure(unread)} ${unread > 1 ? 'fichiers à lire' : 'fichier à lire'}`, brief: `${figure(unread)} ${unread > 1 ? 'fichiers' : 'fichier'} à lire`, to: 'building' });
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
}: {
  group?: string;
  detail?: PullDetail;
  unread?: number;
  canMerge: boolean;
  stale: boolean;
  result?: { shown: boolean; step?: [Look, string] };
}): LoneStep[] {
  const openThreads = detail?.threads.filter((t) => t.resolved === false).length ?? 0;
  const commentsTotal = (detail?.comments.items.length ?? 0) + (detail?.threads.length ?? 0);
  const hasFeedback = group === 'feedback' || openThreads > 0;
  const checks = detail?.checks.items.filter((c) => c.status !== 'SKIPPED') ?? [];
  const hasFailed = checks.some((c) => checkRank(c.status) === 0);
  const hasRunning = checks.some((c) => checkRank(c.status) === 1);
  const allPassed = checks.length > 0 && !hasFailed && !hasRunning && !detail?.checks.partial;
  const checkLookStep: Look = stale ? 'muted' : hasFailed ? 'destructive' : hasRunning ? 'running' : allPassed ? 'success' : detail?.checks.partial ? 'warning' : 'next';
  const checkSays = stale ? 'lecture datée' : hasFailed ? 'en échec' : hasRunning ? 'en cours' : allPassed ? 'fait' : 'à vérifier';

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
  const changeStep: LoneStep = {
    id: 'building',
    name: 'Changement',
    count: unread !== undefined ? (unread ? `${figure(unread)} à lire` : 'tout lu') : undefined,
    look: stale ? 'muted' : unread ? 'read' : unread === 0 ? 'success' : 'next',
    says: stale ? 'lecture datée' : 'fait',
  };
  const checksStep: LoneStep = { id: 'checking', name: 'Contrôles', look: checkLookStep, says: checkSays };
  const descriptionStep: LoneStep = { id: 'description', name: 'Description', look: 'next', says: '' };
  const demoStep: LoneStep = { id: 'demo', name: 'Démo', look: 'next', says: '' };
  const mergeStep: LoneStep = { id: 'ready', name: 'Fusion', look: canMerge ? (stale ? 'muted' : 'attention') : 'next', says: canMerge ? 'à toi' : 'à venir' };

  const headSteps = resultStep ? [resultStep, changeStep] : [changeStep];
  return hasFeedback
    ? [reviewStep, ...headSteps, checksStep, descriptionStep, demoStep, mergeStep]
    : [...headSteps, checksStep, reviewStep, descriptionStep, demoStep, mergeStep];
}
