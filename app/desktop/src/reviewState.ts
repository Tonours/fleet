import { pullKey, type Attempt, type Reading, type Watch } from './desktop.ts';

export interface ReviewGroup {
  pull: string;
  repo: string;
  number: number;
  /** GitHub asks the owner for this review. Only then are the title and the author known. */
  requested?: { title?: string; author?: string };
  runs: ReviewRun[];
  observations: Watch[];
}

export const verdicts: Record<string, string> = {
  'changes-requested': 'Modifications demandées',
  commented: 'Commentaire',
  clean: 'Rien à signaler',
  inconclusive: 'Sans conclusion',
  approve: 'Favorable',
  comment: 'Commentaire',
  'request-changes': 'Modifications demandées',
};

export const reviewFailure = 'Échec de la relecture';
export const unavailable = 'Réactions indisponibles';
export const unknownOrder = 'Ordre inconnu';

export function projectReview(run: Attempt) {
  const native = run.attempts !== null;
  const failed = run.state === 'failed' || run.verdict === 'failed';
  const github = run.approved
    ? 'Approbation GitHub confirmée'
    : run.verdict && run.verdict !== 'failed' && run.verdict !== 'approved'
      ? (native ? 'Avis local · ' : 'GitHub · Avis rapporté · ') + (verdicts[run.verdict] || run.verdict)
      : 'GitHub · Aucune approbation confirmée';
  const slack = !native && run.delivery !== null;
  const uncertain = slack && run.delivery === 'unavailable';
  const reactions = !slack ? null
    : uncertain ? unavailable
    : run.delivery === 'done' ? 'Traitement des réactions terminé'
    : run.delivery === 'pending' ? 'Réactions en attente'
    : 'État des réactions inconnu';
  const post = native ? null
    : !slack ? 'Aucune publication Slack prévue'
    : !run.posted ? 'Publication non confirmée'
    : uncertain ? 'Envoi enregistré · présence du message à revérifier'
    : 'Envoi enregistré';
  return { ...run, native, failed, github, reactions, post, uncertain };
}

export type ReviewRun = ReturnType<typeof projectReview>;

export function grouped(board: Reading, history: Attempt[] = []): ReviewGroup[] {
  const groups = new Map<string, ReviewGroup>();
  function get(row: { repo: string; number: number }) {
    const key = row.repo.toLowerCase() + '#' + row.number;
    const { repo, number } = row;
    if (!groups.has(key))
      groups.set(key, { pull: repo + ' #' + number, repo, number, runs: [], observations: [] });
    return groups.get(key)!;
  }
  for (const w of board.desktop?.watch ?? []) get(w).observations.push(w);
  const unique = new Map<string, Attempt>();
  for (const a of [...history, ...(board.desktop?.history?.items ?? [])]) unique.set(a.id, a);
  for (const a of [...unique.values()].sort((a, b) => b.at.localeCompare(a.at) || b.id.localeCompare(a.id)))
    get(a).runs.push(projectReview(a));
  for (const pr of board.prs?.requests ?? []) get(pr).requested = pr;
  return [...groups.values()];
}

/** Which revisions may be the current one, and why a person should look. */
export function assess(group: ReviewGroup) {
  const heads = [
    ...group.observations.map((w) => ({ head: w.seenSha, at: w.seenAt })),
    ...group.runs.map((r) => ({ head: r.head, at: r.at })),
  ]
    .filter((x) => x.head && x.at)
    .sort((a, b) => b.at!.localeCompare(a.at!));
  const latest = heads[0];
  /** A watcher's transition time cannot establish the order of pushes. */
  const candidates = new Set<string>();
  for (const h of heads) if (h.at === latest.at && h.head) candidates.add(h.head);
  for (const watch of group.observations) {
    if (watch.sha) candidates.add(watch.sha);
    if (!watch.seenAt && watch.seenSha) candidates.add(watch.seenSha);
  }
  const current = group.runs.filter((r) => candidates.has(r.head));
  /** An incident or a failure on an older revision is read in its own attempt. */
  const observationFailed = group.observations.some((w) => w.state === 'failed');
  const failed = observationFailed || current.some((r) => r.failed);
  const uncertain = current.some((r) => r.uncertain);
  const unconfirmed = current.some(
    (run) => !run.native && run.delivery !== null && !run.posted && !!(run.verdict || run.approved) && !run.verifying,
  );
  const causes = [
    failed && reviewFailure,
    uncertain && unavailable,
    !uncertain && unconfirmed && 'Publication non confirmée',
    candidates.size > 1 && unknownOrder,
  ].filter((cause) => cause !== false);
  /** The recorded time may denote a request, not the verdict; never use it to pick a winning opinion. */
  const opinions = new Map<string, ReviewRun>();
  for (const run of current) {
    const verdict = run.verdict;
    const meaning = run.approved
      ? verdicts.approve
      : verdict && verdict !== 'failed' && verdict !== 'approved'
        ? verdicts[verdict] ?? verdict
        : null;
    if (!meaning) continue;
    /** An agreeing local note must not displace a reported GitHub opinion. */
    if (!opinions.has(meaning) || !run.native) opinions.set(meaning, run);
  }
  const opinion = opinions.size > 1 ? 'Avis divergents' : opinions.values().next().value?.github;
  const headline = failed
    ? reviewFailure
    : candidates.size > 1
      ? 'Révision courante à confirmer'
      : opinion
        ? opinion
        : current.some((r) => r.verifying)
          ? 'Vérification en cours'
          : current.length > 1
            ? 'Plusieurs essais sur cette révision'
            : group.observations.some((w) => w.state === 'running')
              ? 'Analyse en cours'
              : 'Suivi automatique';
  const done =
    !failed &&
    (current.some((r) => r.approved || (!!r.verdict && r.verdict !== 'failed' && r.verdict !== 'inconclusive')) ||
      group.observations.some((w) => w.state === 'done' || w.state === 'reviewed'));
  return { group, latest, candidates: [...candidates], current, causes, headline, opinion, observationFailed, done };
}

export type ReviewAssessment = ReturnType<typeof assess>;

/** The pull requests that Fleet follows, and whether the review of each one came to its end with nothing left to check. */
export const followedReviews = (board: Reading, history: Attempt[] = []) =>
  new Map(
    grouped(board, history)
      .filter(({ runs, observations }) => runs.length + observations.length > 0)
      .map((group) => {
        const { done, causes } = assess(group);
        return [pullKey('personal', group), done && !causes.length] as const;
      }),
  );

export function intervention(causes: string[]) {
  return causes
    .map((cause) => {
      if (cause === unavailable || cause === 'Publication non confirmée') return 'Vérifier la présence du message dans Slack.';
      if (cause === unknownOrder) return 'Confirmer la révision actuelle sur GitHub.';
      return 'Examiner l’échec de la relecture.';
    })
    .join(' ');
}

export const reviewRequestLimit = 50;

export const reviewRequestsCapped = (board: Reading) =>
  (board.prs?.requests?.length ?? 0) >= reviewRequestLimit;

export function reviewGaps(desktop: Reading['desktop'], hasNext: boolean, capped = false): string[] {
  return [
    capped && 'Liste limitée aux 50 plus anciennes',
    hasNext && 'Historique partiel',
    desktop.watchError && 'Observations indisponibles',
    desktop.watchMore > 0 && desktop.watchMore + ' observations hors du relevé',
    desktop.requestsMore > 0 && desktop.requestsMore + ' demandes hors du tableau de bord',
  ].filter((gap): gap is string => Boolean(gap));
}

/** Whether the current snapshot cannot prove that a missing review left GitHub. */
export const reviewPartial = (board: Reading) =>
  !board.prs?.requests ||
  reviewRequestsCapped(board) ||
  board.desktop.requestsMore > 0 ||
  board.desktop.watchMore > 0 ||
  !!board.desktop.watchError;
