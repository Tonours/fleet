/** Owner decisions and observed results shared by the order and study views. */
export const metrics = {
  check: 'Contrôle obligatoire en échec',
  tests: 'Tests affaiblis',
  threat: 'Risque grave',
  review: 'Objection grave',
  expectation: 'Attente contredite',
  stall: 'Blocage après réveil',
  attention: 'Question au propriétaire',
  plan: 'Échec dû au plan',
  rework: 'Reprise ou abandon',
  cost: 'Jetons hors cache',
  context: 'Lecture répétée',
  tool: 'Appel répété ou en échec',
};
export type Metric = keyof typeof metrics;
export const remedies = {
  code: 'Correction du code', test: 'Test de régression', check: 'Contrôle automatique', tool: 'Outil',
  skill: 'Compétence', workflow: 'Procédure', guidance: 'Consigne',
};
export const dismissals = {
  fixed: 'Déjà corrigé', 'false-positive': 'Fausse alerte', costly: 'Coût trop élevé',
  alternative: 'Autre solution retenue', later: 'À revoir plus tard', scope: 'Hors périmètre',
};
export const verdicts = {
  helped: 'Amélioration constatée', ineffective: 'Sans effet', harmed: 'Effet négatif', inconclusive: 'Résultat incertain',
};
export const causes = {
  plan: 'Plan', execution: 'Réalisation', base: 'Base de départ', ci: 'Intégration continue',
  review: 'Relecture', 'changed-request': 'Demande modifiée', unknown: 'Cause inconnue',
};
export const outcomes = {
  corrected: 'Correction nécessaire', reverted: 'Retour en arrière', escaped: 'Défaut passé inaperçu',
  clear: 'Aucun incident constaté', unknown: 'Effet inconnu',
};
export type Verdict = keyof typeof verdicts;
export type Outcome = keyof typeof outcomes;
export type Cause = keyof typeof causes;
export type Dismissal = keyof typeof dismissals;
export type LearningChange =
  | { kind: 'activate' }
  | { kind: 'launch'; request?: string; includeReport?: boolean }
  | { kind: 'dismiss'; reason: Dismissal }
  | { kind: 'verdict'; verdict: Verdict; finding: string; orders: string[] }
  | { kind: 'outcome'; outcome: Outcome; cause: Cause; pr?: number; restart?: string };

export interface OutcomeRecord {
  revision: number;
  outcome: Outcome | 'abandoned';
  cause: Cause;
  pr: number | null;
  suggestions: number[];
  at: number | null;
  source: 'owner' | null;
  restart: string | null;
  restartSource: 'owner' | 'request' | null;
  traces: {
    complete: boolean;
    countersComplete?: boolean;
    traces: number | null;
    repeatedReads: number | null;
    repeatedCalls: number | null;
    failedCalls: number | null;
    harnesses?: string[];
    requestedModels?: string[];
    effectiveModels?: string[];
  } | null;
}

type Counts = { eligible: number; unknown: number; affected?: number | null; interval?: [number, number] | null };
type Variation = { distinct: number; unknown: number };
export type Provenance = Record<'rules' | 'recipe' | 'model' | 'effort', Variation>;
export interface Sample {
  provenance?: Provenance | null;
  orders: number;
  metrics: Partial<Record<Metric, Counts>>;
  recurring: { metric: Metric; affected: number; projects: string[] }[];
  causes: Partial<Record<Cause, number>>;
  outcomes: Partial<Record<Outcome | 'abandoned', number>>;
  restarted: number;
  questions: number;
  retries: number;
  contested: number;
  reviews: number;
  submissions: number;
  unruled: number;
  elapsed: { known: number; ms: number };
  cost: { whole: number; partial: number; missing: number; tokens: number };
  truncated: boolean;
}
export interface Diagnostics extends Sample {
  pilot: { orders: number; planned: number; unknown: number; failures: number; decision: 'reopen' | 'undecided' | 'monitor' };
}
export interface Cohort extends Sample {
  scanned: number;
  unknown: number;
  ids: string[];
  available: string[];
}

interface Score {
  id: string;
  model: string;
  effective: string | null;
  effort: string;
  prompt: string;
  rules: string;
  wins: number;
  losses: number;
  passed: number;
  controls: number;
  fresh: number | null;
  elapsedMs: number;
  costMicros: number | null;
}

export const reasons = {
  offline: 'Le client était hors ligne.', incomplete: 'Des essais ou des mesures manquent, ou le modèle exécuté diffère du modèle demandé.',
  budget: 'Un essai a dépassé son budget.', control: 'Un contrôle indépendant a échoué.', loss: 'Une réussite de référence a été perdue.',
  small_sample: 'Il faut au moins trois répétitions.', no_failure: 'La référence réussit déjà tous les essais.',
  insufficient_wins: 'Aucune variante ne satisfait les critères de gain.',
};

export interface Replay {
  at: number | null;
  runner: string;
  metric: Metric;
  suite: string;
  baseline: string;
  trials: number;
  status: 'promising' | 'regressed' | 'no_gain' | 'inconclusive';
  suggestion: string | null;
  reason: keyof typeof reasons | null;
  scores: Score[];
  budgetCents: number | null;
  maxTrialCents: number | null;
  timeoutSeconds: number | null;
}

const stages = {
  open: 'à décider', working: 'en cours', merged: 'à activer', observing: 'en observation',
  evaluated: 'évaluée', dismissed: 'écartée', blocked: 'bloquée', abandoned: 'abandonnée', unknown: 'suivi indisponible',
};

export interface Progress {
  revision: number;
  stage: keyof typeof stages;
  bound: boolean;
  needsConfirmation?: boolean;
  route: 'order' | 'thread' | 'etabli' | 'fleet' | null;
  workKind: 'order' | 'thread' | null;
  workGeneration?: string | null;
  canVerify?: boolean;
  witnesses?: Record<string, { project: string; slug: string }>;
  pr: number | null;
  pruned: boolean;
  edited: boolean | null;
  reason: Dismissal | null;
  activatedAt: number | null;
  judgedAt: number | null;
  verdict: { value: Verdict; finding: string; orders: string[] } | null;
  rollback: boolean;
  horizon: number;
  guardrails: Metric[];
  comparison: { trigger: number; from: number | null; provenance?: Provenance | null; before: Cohort; after: Cohort | null } | null;
  report: Replay | null;
  reportIncluded: boolean;
}

export function stageOf(progress: Progress) {
  if (progress.verdict) return verdicts[progress.verdict.value].toLocaleLowerCase('fr');
  if (progress.stage === 'merged' && progress.needsConfirmation) return 'fusionnée, dépôt à confirmer';
  if (progress.stage === 'merged' && !progress.bound) return 'fusionnée, cible indisponible';
  return stages[progress.stage];
}

/** Use the board time so a disconnected screen doesn't invent a deadline. */
/** Unknown includes an ended agent whose PR still needs the owner.
 * The daemon returns its number only after matching the launch. */
export function mayLinkWork(one?: Progress) {
  return !one?.pruned && (one?.stage !== 'unknown' || !one.workKind || (one.workKind === 'thread' && one.pr != null));
}

export function awaitsReview(one?: Progress, now?: number) {
  if (!one) return false;
  if (one.stage === 'merged' || (one.stage === 'unknown' && one.canVerify)) return one.bound || !!one.needsConfirmation;
  if (one.stage !== 'observing') return false;
  const sample = one.comparison?.after;
  return (sample?.orders ?? 0) >= one.horizon || !!sample?.truncated || (sample?.scanned ?? 0) >= 40
    || (one.activatedAt != null && now != null && now - one.activatedAt >= 30 * 86_400_000);
}

export function witnessName(one: Progress, id: string) {
  const entry = one.witnesses?.[id];
  if (!entry?.slug) return id;
  const duplicate = Object.entries(one.witnesses ?? {}).some(([key, other]) =>
    key !== id && other.project === entry.project && other.slug === entry.slug);
  return `${entry.slug} (${entry.project})${duplicate ? ' · ' + id : ''}`;
}

export const number = (n: number) => n.toLocaleString('fr-FR', { maximumFractionDigits: 1 });

const settings = [
  ['rules', 'règles'], ['recipe', 'recette'], ['model', 'modèle demandé'], ['effort', 'effort demandé'],
] as const;

export function variations(origin?: Provenance | null) {
  return settings.filter(([key]) => (origin?.[key]?.distinct ?? 0) > 1).map(([, name]) => name);
}

export function admissions(sample: Sample) {
  if (!sample.provenance || !sample.orders) return '';
  const counts = settings.flatMap(([key, name]) => {
    const field = sample.provenance?.[key];
    if (!field || (field.distinct <= 1 && field.unknown === 0)) return [];
    const { distinct, unknown } = field;
    if (!distinct) return [`${name} (aucune donnée)`];
    const missing = unknown ? `, ${unknown} ordre${unknown > 1 ? 's' : ''} sans indication` : '';
    return [`${name} (${distinct} valeur${distinct > 1 ? 's' : ''}${missing})`];
  });
  return counts.length ? `À l’admission · ${counts.join(' · ')}.` : '';
}

export function measure(metric: Metric, sample: Sample) {
  const count = sample.metrics[metric];
  if (metric === 'cost' && sample.cost.whole) return `${number(sample.cost.tokens / sample.cost.whole)} par ordre`;
  return count?.eligible && count.affected != null ? `${count.affected} sur ${count.eligible}` : 'Non mesuré';
}

export function interval(metric: Metric, sample: Sample) {
  const range = sample.metrics[metric]?.interval;
  if (range) return range.map((n) => Math.round(100 * n)).join('–') + ' %';
}
