import type { Improvement, Study } from '../src/factory';
import type { Cohort, OutcomeRecord, Progress, Replay } from '../src/learning';

const before: Cohort = {
  orders: 3, ids: ['o1', 'o2', 'o3'], available: ['o1', 'o2', 'o3'], scanned: 5, unknown: 2, truncated: false,
  metrics: {
    tests: { eligible: 3, affected: 2, unknown: 0, interval: [0.21, 0.94] },
    attention: { eligible: 2, affected: 0, unknown: 1, interval: [0, 0.66] },
    rework: { eligible: 1, affected: 1, unknown: 2, interval: [0.2, 1] },
  },
  recurring: [{ metric: 'tests', affected: 2, projects: ['web', 'api'] }], causes: { plan: 1 }, outcomes: { unknown: 2, reverted: 1 },
  restarted: 0, questions: 0, reviews: 7, retries: 2, contested: 1, submissions: 4, unruled: 1,
  elapsed: { known: 3, ms: 10_000 }, cost: { whole: 0, missing: 2, partial: 1, tokens: 0 },
};

export const after: Cohort = {
  ...before, orders: 2, scanned: 2, unknown: 0, ids: ['o7', 'o8'], available: ['o7', 'o8'],
  metrics: { tests: { eligible: 2, affected: 0, unknown: 0, interval: [0, 0.66] } },
};

const replay = (now: number): Replay => {
  const score = {
    id: 'base', model: 'claude-sonnet-5-5', effective: 'claude-sonnet-5-5', effort: 'medium', rules: 'c'.repeat(40),
    prompt: 'standard', passed: 1, wins: 0, losses: 0, controls: 3, fresh: 3620, elapsedMs: 135000, costMicros: 530000,
  };
  return {
    metric: 'tests', at: now - 240000, suite: 'b'.repeat(64), baseline: score.rules, runner: 'claude',
    status: 'promising', trials: 3, reason: null, suggestion: 'preuve', budgetCents: 400, maxTrialCents: 25, timeoutSeconds: 30,
    scores: [score, { ...score, id: 'preuve', prompt: 'evidence', passed: 3, wins: 2 }],
  };
};

export function learningStudy(now: number): Study {
  const progress: Progress = {
    revision: 1, stage: 'open', route: 'order', bound: true, guardrails: ['rework', 'tests'], horizon: 10,
    comparison: { trigger: 10, from: now - 600000, before, after: null }, pr: null, workKind: null, pruned: false, edited: null,
    rollback: false, reason: null, activatedAt: null, verdict: null, judgedAt: null, reportIncluded: false, report: null,
  };
  const proposal = (id: string, title: string, more: Partial<Progress>): Improvement => ({
    id, title, cause: 'Deux livraisons ont supprimé un cas de test. Le contrôle final n’a pas signalé la perte.',
    target: 'web', study: 'study-1', request: 'Preserve every existing case.', proof: 'Show that the check detects a missing case.',
    metric: 'tests', remedy: 'check', state: 'open', work: null, evidence: [{ order: 'menu', quote: 'Expected four cases, got three.' }],
    learning: { ...structuredClone(progress), ...more },
  });
  return {
    every: 10, unread: 2,
    last: {
      id: 'study-1', status: 'complete', orders: 10, startedAt: now - 300000, endedAt: now - 270000,
      model: 'sonnet', requestedModel: 'sonnet', effectiveModel: 'sonnet', runner: 'claude', effort: 'high',
      tools: { claude: 6, pi: 1, codex: 3 }, traces: { whole: 9, part: 1 }, projects: { web: 7, api: 3 }, refused: 1, partial: 1, reason: null,
    },
    improvements: [
      proposal('i1-1', 'Signaler la suppression d’un test', { report: replay(now) }),
      proposal('i1-2', 'Conserver les exemples de saisie', {}),
      proposal('i1-3', 'Vérifier le calcul des remises', { bound: false, route: null }),
      { ...proposal('i0-1', 'Préserver les cas limites', { stage: 'merged', workKind: 'thread', pruned: true, pr: 26 }), state: 'started', work: 't1' },
    ],
    diagnostics: { ...before, pilot: { orders: 3, planned: 2, failures: 1, unknown: 1, decision: 'undecided' } },
  };
}

export const outcome: OutcomeRecord = {
  revision: 0, outcome: 'unknown', cause: 'unknown', pr: null, restart: null, restartSource: null, source: null, at: null, suggestions: [15, 17],
  traces: { complete: true, traces: 1, repeatedCalls: 2, repeatedReads: 2, failedCalls: 1, harnesses: ['codex'], requestedModels: ['o1'], effectiveModels: [] },
};
