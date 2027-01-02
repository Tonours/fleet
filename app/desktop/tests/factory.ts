import type { Act, Effect, Lesson, LineAPI, ProjectLine, Workflow } from '../src/line';
import { titleOf, type FullOrder, type Improvement, type OrderAPI, type OrderPage, type OrderPhase, type OrderRow, type Piece, type Study, type Tally } from '../src/factory.ts';
import type { LearningChange, OutcomeRecord, Progress } from '../src/learning';
import { memberPull, type Member } from '../src/desktop.ts';

type Request = OrderAPI['orders'][0];

export const plain: Workflow = { threatAlways: false, keep: [], reviewers: [], wakes: null, steps: [], guidance: [], dismissed: [] };

const minute = 60_000;
const none: Tally = { ms: {}, plans: 0, versions: 0, logic: 0, threat: 0, failed: 0, high: 0, wakes: 0, stalls: 0, retries: 0 };
const names = [
  'plan.ready', 'checks.local', 'checks.required', 'review.logic', 'review.spec', 'review.threat',
  'review.attack_tests', 'plan.archived', 'base.current',
];
/** The whole recipe, given but for `others`. */
export const evidence = (others: Record<string, Omit<Piece, 'name'>> = {}): Piece[] =>
  names.map((name) => ({ name, ...(others[name] ?? { state: 'given' }) }));

/** An order that entered each phase twenty minutes after the one before. */
export function order(id: string, phase: OrderPhase, now: number, own: Partial<FullOrder> = {}): FullOrder {
  const line: OrderPhase[] = ['admitted', 'planning', 'building', 'checking', 'reviewing', 'ready', 'delivered'];
  const entered = line.slice(0, Math.max(line.indexOf(phase), 1) + 1);
  const closed = phase === 'delivered' || phase === 'abandoned';
  if (phase === 'abandoned') entered.push(phase);
  const first = now - entered.length * 20 * minute;
  const steps = entered.map((phase, i) => ({ phase, at: first + i * 20 * minute }));
  return {
    id, project: 'web', slug: id, title: `Ordre ${id}`, phase, who: closed ? 'nobody' : 'agent',
    action: closed ? `the order is ${phase}` : 'its agent builds the change', hold: null, stale: false, thread: 'working',
    pr: null, evidence: evidence(), createdAt: first, closedAt: closed ? steps.at(-1)!.at : null, movedAt: steps.at(-1)!.at,
    tally: {
      ...none,
      ms: Object.fromEntries(steps.filter(({ phase }) => !['delivered', 'abandoned'].includes(phase)).map(({ phase }) => [phase, 20 * minute])),
      plans: 1, versions: 1,
    },
    steps, reviews: [], missingAtMerge: null,
    facts: steps.map(({ phase, at }) => ({ kind: 'phase', by: 'daemon', at, phase })), earlier: 0,
    ...own,
  };
}

const url = 'https://github.com/acme/web/pull/7';
const pull = { number: 7, url, weakened: [] as string[] };
const holds = (hold: string) => ({ who: 'owner' as const, hold, action: hold });
const waits = (action: string) => ({ who: 'owner' as const, action });
const objects = (n: number) =>
  holds(`${n} blocking ${n > 1 ? 'objections' : 'objection'} that only its agent answered: \`fleet order retry <id>\` has the change checked again, or merge its PR on GitHub as it is`);
/** The last round of a review, which only its agent answered. */
export const only = (axis: string, n = 1) => ({ state: 'missing' as const, why: `round 2 of the ${axis} review has ${n} blocking, which only its agent answered` });
/** A review that sends the change back. No reviewer reads what answers its second round, the last. */
export const blocks = (axis: string, round: 1 | 2) => ({
  state: 'missing' as const,
  why: `round ${round} of the ${axis} review has 1 blocking: fix or refute each, then \`fleet order submit\` with \`--findings\`${round === 2 ? ', which gives for each a test that failed on the commit reviewed and passes now, or what was tried' : ''}`,
});
const runs = (round: number) => ({ state: 'waiting' as const, why: `round ${round} runs` });
const replan = { state: 'missing' as const, why: 'the plan changed: say how the change answers it with `fleet order submit`' };
const behind = { state: 'missing' as const, why: 'main moved: merge it into the branch' };
const tests = { state: 'missing' as const, why: 'the threat review lists 2 attack tests: keep them in the suite, and say so with `--tests` at each `fleet order submit`' };
const unarchived = { state: 'missing' as const, why: 'the plan is not archived with `fleet order archive <path>`' };
const reserved = { name: 'paths.reserved', state: 'missing' as const, why: 'it changes docs/a.md, which no order may: put it back as it is on main' };
/** Its agent was woken in vain for what lacks. */
export const stops = (others?: Record<string, Omit<Piece, 'name'>>) => ({
  ...holds('its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`'),
  evidence: evidence(others),
});
/** Until it is read again, all that its PR had given is only what an earlier daemon read. */
export const unread = (reviews: Record<string, Omit<Piece, 'name'>> = {}) =>
  evidence(reviews).map((piece) => (piece.state === 'given' && !piece.name.startsWith('plan.') ? { name: piece.name, state: 'unread' as const } : piece));
const checked = (reviews: Record<string, Omit<Piece, 'name'>>) => ({
  who: 'github' as const, action: 'checks.required: Tests runs', evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' }, ...reviews }),
});
/** Fleet's own command does not run: the daemon says it of each order that needs it. */
export const halts = (why = '/opt/fleet is gone') =>
  holds(`Fleet's own command does not run, so every command of its agent is refused: ${why}. Once it runs again, Fleet goes on by itself`);
const work: OrderPhase[] = ['planning', 'building', 'checking', 'reviewing'];
const pr: OrderPhase[] = ['checking', 'reviewing'];

/**
 * Each thing that the daemon says of an order, with the phases where it says it: the word of its line, what its owner
 * does of it, the mark, and the sentence that opens its page. `then` is what comes next, where only the whys of its own
 * reading tell it, and `listed` what comes next by a list, where that is not the same.
 */
export const cases: { phases: OrderPhase[]; own: Partial<FullOrder>; word: string; act?: string; mark: string; now: string; then?: string; listed?: string }[] = [
  { phases: ['delivered'], own: {}, word: 'Fusionné', mark: 'success', now: 'Cet ordre est fusionné.' },
  { phases: ['abandoned'], own: {}, word: 'Abandonné', mark: 'muted', now: 'Cet ordre est abandonné.' },
  {
    phases: [...work, 'ready'], own: { who: 'nobody', suspended: 'Plus tard.', action: 'suspended, `fleet order resume <id>` takes it up again: Plus tard.' },
    word: 'Suspendu', mark: 'muted', now: 'Cet ordre est suspendu.',
  },
  { phases: work, own: waits('answer its question: `fleet context --question q1`'), word: 'Une question', act: 'Répondre', mark: 'attention', now: 'Claude attend ta réponse.' },
  {
    phases: work, own: { who: 'fleet', action: 'the Chief answers its question, or hands it to you: `fleet context --question q1`' },
    word: 'Avec le Chief', mark: 'running', now: 'Le Chief regarde d’abord la question de son agent.', then: 'Il y répond, ou te la transmet. Tu n’as rien à faire.',
  },
  { phases: ['reviewing'], own: objects(1), word: 'Une objection', act: 'Trancher', mark: 'attention', now: 'Seul son agent a répondu à 1 objection grave.' },
  { phases: ['reviewing'], own: objects(2), word: 'Deux objections', act: 'Trancher', mark: 'attention', now: 'Seul son agent a répondu à 2 objections graves.' },
  { phases: ['reviewing'], own: objects(12), word: '12 objections', act: 'Trancher', mark: 'attention', now: 'Seul son agent a répondu à 12 objections graves.' },
  { phases: ['reviewing'], own: objects(120), word: 'Des objections', act: 'Trancher', mark: 'attention', now: 'Seul son agent a répondu à 120 objections graves.' },
  { phases: ['ready'], own: { ...waits(`merge ${url} on GitHub`), pr: pull }, word: 'Prêt à fusionner', act: 'Fusionner', mark: 'attention', now: 'Il ne manque que ta fusion.' },
  {
    phases: ['ready'], own: { ...waits(`merge ${url} on GitHub; look first at a.test.ts (deleted)`), pr: { ...pull, weakened: ['a.test.ts (deleted)'] } },
    word: 'Prêt, à regarder', act: 'Fusionner', mark: 'warning', now: 'Il ne manque que ta fusion.',
  },
  {
    phases: ['ready'],
    own: { ...waits(`merge ${url} on GitHub; look first at its optional checks that failed: visual`), pr: { ...pull, optional: { failed: ['visual'], more: 0, running: false, whole: true } } },
    word: 'Prêt, à regarder', act: 'Fusionner', mark: 'warning', now: 'Il ne manque que ta fusion.',
  },
  { phases: pr, own: holds('PR #7 is closed: reopen it or abandon the order'), word: 'PR fermée', act: 'Débloquer', mark: 'destructive', now: 'Sa PR a été fermée sans être fusionnée.' },
  {
    phases: pr,
    own: holds('2 open PRs come from its folder: #7 (fleet/a), #9 (fleet/b). Only #7 carries the order. Close any other on GitHub without merging it, since its merge would end the order. Its work can open again from a branch that this folder was never on'),
    word: 'Deux PR ouvertes', act: 'Débloquer', mark: 'destructive', now: 'Deux PR ouvertes viennent de son dossier.',
  },
  { phases: pr, own: holds('its branch has 3 open PRs: keep one'), word: 'Trois PR ouvertes', act: 'Débloquer', mark: 'destructive', now: 'Trois PR ouvertes viennent de sa branche.' },
  {
    phases: ['checking'],
    own: holds('no check ran on PR #7 and main requires none, so nothing proves the change. You need no administrator rights: take the PR out of draft if its CI skips drafts, start a workflow on its branch, or add one to main and merge main into the branch. The order goes on by itself once a check reports'),
    word: 'Sans contrôle', act: 'Débloquer', mark: 'destructive', now: 'Aucun contrôle n’a tourné.',
  },
  {
    phases: ['checking'], own: holds('main requires no status check, so nothing proves the change: add a rule on GitHub'),
    word: 'Sans contrôle', act: 'Débloquer', mark: 'destructive', now: 'Sa base n’exige aucun contrôle.',
  },
  {
    phases: pr, own: holds('the logic review failed 2 times: no login. Mend it, then `fleet order retry <id>`'),
    word: 'Relecture en panne', act: 'Débloquer', mark: 'destructive', now: 'La relecture n’a pas pu se faire, deux fois.',
  },
  {
    phases: ['reviewing'], own: holds('the change still moves after 5 logic reviews. Mend it, then `fleet order retry <id>`'),
    word: 'Bouge encore', act: 'Débloquer', mark: 'destructive', now: 'Cinq relectures, et le changement bouge encore.',
  },
  { phases: ['planning'], own: stops({ 'plan.ready': { state: 'missing', why: 'no READY plan was handed over with `fleet order plan <path>`' } }), word: 'Bloqué', act: 'Débloquer', mark: 'destructive', now: 'Son plan n’arrive pas.' },
  { phases: ['building'], own: stops({ 'checks.required': { state: 'missing', why: 'the branch has no PR' } }), word: 'Bloqué', act: 'Débloquer', mark: 'destructive', now: 'Sa PR n’arrive pas.' },
  {
    phases: pr, own: { ...stops({ 'checks.required': { state: 'missing', why: 'Tests failed' } }), pr: { ...pull, checks: [{ name: 'Tests', state: 'failed' }] } },
    word: 'Bloqué', act: 'Débloquer', mark: 'destructive', now: 'Un contrôle échoue encore.',
  },
  { phases: pr, own: { ...stops(), pr: pull, evidence: [reserved, ...evidence()] }, word: 'Fichier réservé', act: 'Débloquer', mark: 'destructive', now: 'Il lui faut un fichier réservé.' },
  { phases: work, own: halts(), word: 'À l’arrêt', mark: 'muted', now: 'Cet ordre attend la commande de Fleet.' },
  { phases: work, own: waits('its thread is gone: `fleet order abandon <id> --reason <text>`, then start it again'), word: 'Agent perdu', act: 'Débloquer', mark: 'destructive', now: 'Son agent n’existe plus.' },
  { phases: work, own: waits('its thread is resolved: `fleet order abandon <id> --reason <text>`, then start it again'), word: 'Agent perdu', act: 'Débloquer', mark: 'destructive', now: 'Le fil de son agent a été clos.' },
  {
    phases: work, own: waits('its thread failed: `fleet thread resolve web-1`, `fleet order abandon <id> --reason <text>`, then start it again'),
    word: 'Agent perdu', act: 'Débloquer', mark: 'destructive', now: 'Son agent s’est arrêté sur un échec.',
  },
  { phases: work, own: waits('its agent is blocked: look at the pane of web-1'), word: 'Au terminal', act: 'Débloquer', mark: 'attention', now: 'Il attend dans son terminal.' },
  { phases: work, own: waits('Fleet is paused: `fleet resume` starts its agent'), word: 'En pause', mark: 'resting', now: 'Fleet est en pause.' },
  {
    phases: pr, own: waits('Fleet is paused: `fleet resume` wakes its agent for checks.required: CI requires no status check, lint failed'),
    word: 'En pause', mark: 'resting', now: 'Fleet est en pause.',
  },
  {
    phases: ['checking'],
    own: holds('a long wait on GitHub since once: its CI has not ended on the last commit of PR #7, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end'),
    word: 'Longue attente', mark: 'warning', now: 'GitHub n’a pas fini ses contrôles.',
  },
  { phases: ['admitted', ...work], own: waits('its agent is starting; if this lasts, look for a dialog in the pane of web-1'), word: 'Démarre', mark: 'running', now: 'Son agent démarre.' },
  { phases: work, own: holds('a sentence of a newer daemon'), word: 'À débloquer', act: 'Débloquer', mark: 'destructive', now: 'Fleet l’a arrêté, sans que cette fenêtre sache pourquoi.' },
  { phases: ['admitted', 'planning'], own: { who: 'fleet', action: 'starts its agent' }, word: 'Démarre', mark: 'running', now: 'Son agent démarre.' },
  { phases: ['checking'], own: { who: 'github', action: 'checks.required: Tests runs' }, word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.' },
  { phases: ['reviewing'], own: { who: 'fleet', action: 'review.logic: round 1 runs' }, word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.' },
  {
    phases: ['reviewing'], own: { who: 'fleet', action: 'review.threat: round 2 runs', evidence: evidence({ 'review.logic': only('logic'), 'review.threat': runs(2) }) },
    word: 'Relecture, tour 2', mark: 'running', now: 'Un autre agent relit le changement.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite, sans autre défaut : ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { who: 'fleet', action: 'review.logic: round 1 runs', evidence: evidence({ 'review.logic': runs(1), 'review.threat': blocks('threat', 1) }) },
    word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.', then: 'Ensuite : Claude corrige ce qu’une relecture a déjà trouvé. Tu n’as rien à faire.',
    listed: 'Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'review.logic': only('logic'), 'review.threat': { state: 'waiting', why: 'round 2 starts once the required checks pass' } }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite : un autre agent relit le changement. Tu n’as rien à faire.',
    listed: 'Ensuite : la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'review.logic': blocks('logic', 2) }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.', then: 'Ensuite : Claude corrige ce qu’une relecture a déjà trouvé. Tu n’as rien à faire.',
    listed: 'Ensuite : la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'review.spec': replan, 'review.logic': only('logic') }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite : Claude complète la PR, puis ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Ensuite : la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'review.logic': blocks('logic', 1), 'review.spec': replan }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.', then: 'Ensuite : Claude corrige ce qu’une relecture a déjà trouvé. Tu n’as rien à faire.',
    listed: 'Ensuite : la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { who: 'fleet', action: 'review.logic: round 1 runs', evidence: evidence({ 'review.logic': runs(1), 'review.spec': replan, 'review.threat': only('threat') }) },
    word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite : Claude complète la PR, puis, sans autre défaut, ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Ensuite : Claude complète la PR. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'],
    own: { who: 'fleet', action: 'review.logic: round 1 runs', evidence: evidence({ 'review.logic': runs(1), 'review.threat': runs(2), 'review.attack_tests': tests }) },
    word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.', then: 'Ensuite : Claude complète la PR. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'base.current': behind }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.', then: 'Sans défaut, la branche est mise à jour et vérifiée à nouveau, puis la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'], own: checked({ 'review.logic': only('logic'), 'plan.archived': unarchived, 'base.current': behind }),
    word: 'Contrôles', mark: 'resting', now: 'GitHub vérifie le changement.', then: 'Seul Claude a répondu à 1 objection grave. Ensuite : ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Ensuite : la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { who: 'fleet', action: 'review.logic: round 1 runs', evidence: evidence({ 'review.logic': runs(1), 'plan.archived': unarchived }) },
    word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.', then: 'Sans défaut, Claude archive le plan, puis la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'],
    own: { who: 'fleet', action: 'review.logic: round 1 runs', evidence: evidence({ 'review.logic': runs(1), 'review.threat': runs(1), 'plan.archived': unarchived, 'base.current': behind }) },
    word: 'En relecture', mark: 'running', now: 'Un autre agent relit le changement.',
    then: 'Sans défaut, Claude archive le plan, la branche est mise à jour et vérifiée à nouveau, puis la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: [...pr, 'ready'], own: { who: 'fleet', action: 'reads the PR again after its start', evidence: unread({}) },
    word: 'Relit la PR', mark: 'running', now: 'Relit la PR après son démarrage.', then: 'Tu n’as rien à faire.',
  },
  {
    phases: pr, own: { who: 'fleet', action: 'reads the PR again after its start', evidence: unread({ 'review.logic': only('logic') }) },
    word: 'Relit la PR', mark: 'running', now: 'Relit la PR après son démarrage.', then: 'Seul Claude a répondu à 1 objection grave. Tu n’as rien à faire.',
    listed: 'Tu n’as rien à faire.',
  },
  { phases: ['ready'], own: { who: 'fleet', action: `takes ${url} out of draft` }, word: 'Fleet s’en occupe', mark: 'running', now: 'Sort la PR du brouillon.' },
  { phases: work, own: { action: 'sleeps until Fleet wakes it for plan.archived: missing' }, word: 'En veille', mark: 'resting', now: 'En veille.' },
  {
    phases: ['checking'], own: { action: 'checks.required: Tests failed', evidence: evidence({ 'checks.required': { state: 'missing', why: 'Tests failed' } }) },
    word: 'Répare un échec', mark: 'running', now: 'Des contrôles ont échoué. Claude les répare.',
  },
  {
    phases: ['reviewing'],
    own: {
      action: 'review.logic: round 1 of the logic review has 2 blocking: fix or refute each',
      evidence: evidence({ 'review.logic': { state: 'missing', why: 'round 1 of the logic review has 2 blocking: fix or refute each' } }),
    },
    word: 'Corrige un défaut', mark: 'running', now: 'La relecture a trouvé 2 points bloquants. Claude les corrige.',
  },
  {
    phases: ['reviewing'], own: { action: `review.logic: ${blocks('logic', 2).why}`, evidence: evidence({ 'review.logic': blocks('logic', 2), 'review.threat': blocks('threat', 1) }) },
    word: 'Corrige un défaut', mark: 'running', now: 'La relecture a trouvé 1 point bloquant. Claude le corrige.', then: 'Ensuite : nouveaux contrôles, puis une autre relecture. Tu n’as rien à faire.',
    listed: 'Ensuite : nouveaux contrôles, puis la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { action: `review.logic: ${blocks('logic', 2).why}`, evidence: evidence({ 'review.logic': blocks('logic', 2), 'review.threat': only('threat') }) },
    word: 'Corrige un défaut', mark: 'running', now: 'La relecture a trouvé 1 point bloquant. Claude le corrige.',
    then: 'Ensuite : nouveaux contrôles, puis ta décision. Tu n’as rien à faire.',
    listed: 'Ensuite : nouveaux contrôles, puis la relecture. Tu n’as rien à faire.',
  },
  { phases: ['admitted', 'planning'], own: { action: 'its agent writes the plan' }, word: 'Écrit le plan', mark: 'running', now: 'Claude écrit le plan.' },
  { phases: ['building'], own: { action: 'its agent builds the change' }, word: 'Écrit le code', mark: 'running', now: 'Claude écrit le code.' },
  {
    phases: pr, own: { action: 'plan.archived: the plan is not archived with `fleet order archive <path>`' },
    word: 'Complète la PR', mark: 'running', now: 'Plan archivé : l’agent n’a pas encore archivé le plan.', then: 'Sans défaut, la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { action: `base.current: ${behind.why}`, evidence: evidence({ 'base.current': behind }) },
    word: 'Complète la PR', mark: 'running', now: 'Branche à jour : main a avancé, la branche doit la reprendre.', then: 'Ensuite : nouveaux contrôles. Sans défaut, la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'],
    own: { action: 'checks.required: Tests has not run on this commit', evidence: evidence({ 'checks.required': { state: 'missing', why: 'Tests has not run on this commit' }, 'base.current': behind }) },
    word: 'Complète la PR', mark: 'running', now: 'Contrôles de GitHub : tests n’a pas tourné sur ce commit.',
    then: 'Ensuite : les contrôles de GitHub. Sans défaut, la branche est mise à jour et vérifiée à nouveau, puis la PR sera à toi. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { action: `review.spec: ${replan.why}`, evidence: evidence({ 'review.spec': replan, 'review.logic': only('logic') }) },
    word: 'Complète la PR', mark: 'running', now: 'Réponse au plan : le plan a changé, l’agent doit dire comment la PR y répond.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite : ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Ensuite : les contrôles de GitHub, puis la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['reviewing'], own: { action: `paths.reserved: ${reserved.why}`, evidence: [reserved, ...evidence({ 'review.logic': only('logic') })] },
    word: 'Complète la PR', mark: 'running', now: 'Fichiers réservés : il touche docs/a.md, réservé.',
    then: 'Son agent doit le remettre comme il était, sauf si tu autorises sa modification. Seul Claude a répondu à 1 objection grave. Ensuite : nouveaux contrôles, puis ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Son agent doit le remettre comme il était, sauf si tu autorises sa modification. Ensuite : nouveaux contrôles, puis la relecture. Tu n’as rien à faire.',
  },
  {
    phases: ['checking'],
    own: { action: 'checks.required: Tests has not run on this commit', evidence: evidence({ 'checks.required': { state: 'missing', why: 'Tests has not run on this commit' }, 'review.logic': only('logic') }) },
    word: 'Complète la PR', mark: 'running', now: 'Contrôles de GitHub : tests n’a pas tourné sur ce commit.',
    then: 'Seul Claude a répondu à 1 objection grave. Ensuite : les contrôles de GitHub, puis ta décision sur l’objection. Tu n’as rien à faire.',
    listed: 'Ensuite : les contrôles de GitHub, puis la relecture. Tu n’as rien à faire.',
  },
];

/** A list has no why, as in the daemon. */
export const row = ({ steps, reviews, answer, missingAtMerge, facts, earlier, learning, ...row }: FullOrder): OrderRow => ({
  ...row,
  evidence: row.evidence.map(({ name, state }) => ({ name, state })),
});

const refused = (reason: string) => ({ version: 1, order: null, refused: reason });

type Thread = Member & { resolution?: string | null };

function threadStage({ pr, state, resolution }: Thread): Progress['stage'] {
  if (pr?.state === 'MERGED' || resolution === 'merged') return 'merged';
  if (pr?.state === 'OPEN' && (state === 'resolved' || state === 'failed')) return 'unknown';
  if (state === 'resolved') return resolution === 'closed' || pr?.state === 'CLOSED' ? 'abandoned' : 'unknown';
  return state === 'failed' || state === 'blocked' ? 'blocked' : 'working';
}

function sameCheckout(a: FullOrder, b: FullOrder, keys: ReadonlyMap<string, string>) {
  const first = keys.get(a.id);
  return first != null && a.project === b.project && first === keys.get(b.id);
}

function checkVerdict(
  item: Improvement, change: Extract<LearningChange, { kind: 'verdict' }>,
  orders: FullOrder[], checkouts: ReadonlyMap<string, string>, discovery: Set<string>, admitted?: Set<string>,
) {
  const active = item.learning?.activatedAt;
  if (active == null) return 'activate the change before assessing its effect';
  const ids = change.orders;
  if (!change.finding.trim() || Array.from(change.finding).length > 2000 || change.finding.includes('\0') ||
      ids.length > 10 || new Set(ids).size !== ids.length || (!ids.length && change.verdict !== 'inconclusive')) {
    return 'give a finding and cite up to ten distinct subsequent orders for a conclusion';
  }
  const sources = orders.filter(source => item.evidence.some(quote => quote.id === source.id));
  for (const id of ids) {
    const row = orders.find(one => one.id === id);
    if (!row) return `unknown order ${id}`;
    const later = admitted ? !admitted.has(id) : row.createdAt > active;
    if (row.closedAt == null || !later || item.work === id || discovery.has(id) ||
        !sources.some(source => sameCheckout(source, row, checkouts))) {
      return 'evidence must be closed work started after activation on a contributing project and repository';
    }
  }
}

/** What the Chief said a moment ago. The name of an order leads to it there. */
export const said = (reply: string, now: number) => ({
  ...{ seq: 1, operation: 'said', conversation: 'global', previous: 0, recipient: 'chief-of-staff', profileIdentity: null },
  ...{ message: 'Où en est l’usine ?', sent: now - 60_000, state: 'answered' as const, reply, finished: now - 50_000 },
});

/** A synthetic daemon for `desktop-orders`. */
export function factoryPeer(now: number) {
  // The daemon records the last admitted order. A pre-activated fixture
  // without this boundary uses the same timestamp fallback as an older DB.
  const atActivation = new WeakMap<Improvement, Set<string>>();
  const launchedOrders = new WeakMap<Improvement, Pick<FullOrder, 'id' | 'project' | 'createdAt'>>();
  const peer = {
    now,
    enabled: false,
    projects: ['web'],
    orders: [] as FullOrder[],
    threads: [] as Thread[],
    /** Private admission identity, including the full task and expectations. */
    requestKeys: new Map<string, string>(),
    /** Checkout observed at admission, even after the path is reused. */
    checkouts: new Map<string, string>(),
    /** Orders already admitted when the owner abandoned the indicated order. */
    atAbandonment: new Map<string, Set<string>>(),
    /** All orders read by each study, including ones no proposal quoted. */
    studyOrders: new Map<string, Set<string>>(),
    /** Pull request confirmed by a fresh lookup for the original thread. */
    confirmedMerges: new Map<string, number>(),
    /** Closed orders of one page. */
    size: 25,
    failure: undefined as string | undefined,
    /** An order whose own reading fails. */
    lost: undefined as string | undefined,
    /** The order that takes its time to be read. */
    slow: undefined as string | undefined,
    calls: [] as Request[],
    /** Whether the daemon tells of a change: a call with `after` then waits for one. */
    follows: false,
    /** Whether a start takes what the owner expects. */
    expects: false,
    /** What Etabli's recipe opens. An older daemon does not say it. */
    opens: undefined as string[] | undefined,
    /** Whether the owner may act here, and what each project asks on top of the recipe. */
    acts: false,
    lines: {} as Record<string, { revision: string | null; workflow: Workflow; problem?: string }>,
    acted: [] as Act[],
    lessons: [] as Lesson[],
    effects: [] as Effect[],
    study: undefined as Study | undefined,
    learning: false,
    health: undefined as ProjectLine['health'],
    /** Why the next act or line is refused. */
    refusal: undefined as string | undefined,
    /** What was asked of the lines, and whether the daemon is from before `task`, which it then refuses. */
    asked: [] as LineAPI['line'][0][],
    older: false,
    handle,
    line,
    act,
  };
  // Fixtures list admissions newest first, even if the clock moved back.
  function restarts(row: FullOrder) {
    const closed = row.closedAt;
    if (row.phase !== 'abandoned' || closed == null) return [];
    const admitted = peer.atAbandonment.get(row.id);
    return peer.orders.slice(0, peer.orders.indexOf(row)).reverse()
      .filter(next => sameCheckout(row, next, peer.checkouts) &&
        (admitted ? !admitted.has(next.id) : next.createdAt >= closed));
  }
  function assessment(row: FullOrder): OutcomeRecord {
    const saved: OutcomeRecord = row.learning ?? {
      revision: 0, outcome: row.phase === 'abandoned' ? 'abandoned' : 'unknown', cause: 'unknown',
      pr: null, suggestions: [], at: null, source: null, restart: null, restartSource: null, traces: null,
    };
    if (row.phase !== 'abandoned' || saved.restartSource === 'owner') return saved;
    const key = peer.requestKeys.get(row.id);
    const match = key == null ? undefined : restarts(row).find(next => peer.requestKeys.get(next.id) === key);
    return { ...saved, restart: match?.id ?? null, restartSource: match ? 'request' : null };
  }
  function progressOf(item: Improvement, progress: Progress): Progress {
    if (item.state !== 'started') return progress;
    const decided = progress.verdict ? 'evaluated' : progress.activatedAt != null ? 'observing' : undefined;
    if (progress.workKind === 'order') {
      const launch = launchedOrders.get(item);
      const work = peer.orders.find(o => o.id === item.work && o.project === item.target &&
        (!launch || (launch.id === o.id && launch.project === o.project && launch.createdAt === o.createdAt)));
      const stage = !work ? 'unknown' : work.phase === 'delivered' ? 'merged' : work.phase === 'abandoned' ? 'abandoned' : 'working';
      return { ...progress, stage: decided ?? stage, pr: work?.pr?.number ?? null, canVerify: false };
    }
    if (progress.workKind !== 'thread' || progress.pruned) return progress;
    const thread = peer.threads.find(t => t.id === item.work && t.project === item.target &&
      (!progress.workGeneration || t.generation === progress.workGeneration));
    // Older fixtures can provide a study reading without a live board.
    if (!thread && !progress.workGeneration) return progress;
    const stage = decided ?? (thread ? threadStage(thread) : 'unknown');
    const pr = thread?.pr;
    const canVerify = stage === 'unknown' && thread?.pr?.state === 'OPEN' && !!memberPull(thread);
    return { ...progress, stage, pr: pr?.number ?? null, canVerify };
  }
  function mark() {
    if (!peer.learning) return JSON.stringify(peer.orders);
    const threads = peer.threads.filter(t => peer.study?.improvements.some(i => i.state === 'started' && i.work === t.id))
      .map(t => [t.id, t.project, t.generation, t.state, t.pr?.state, t.pr?.number, t.pr?.url, t.resolution]);
    return JSON.stringify([peer.orders, peer.study, threads]);
  }
  async function handle(q: Request) {
    peer.calls.push(q);
    // In real time: the clock of the window can be held.
    while ('after' in q && q.after === mark()) await new Promise((done) => setTimeout(done, 20));
    if (peer.failure) return peer.failure;
    const at = new Date(peer.now).toISOString();
    if ('order' in q) {
      while (peer.slow === q.order) await new Promise((done) => setTimeout(done, 20));
      if (peer.lost === q.order) return 'timeout';
      const found = peer.orders.find(({ id }) => id === q.order);
      if (!found) return 'rejected';
      const order = peer.learning && found.closedAt != null ? { ...found, learning: assessment(found) } : found;
      return { version: 1, at, order };
    }
    const closed = peer.orders.filter(({ closedAt }) => closedAt !== null);
    const from = 'before' in q ? closed.findIndex(({ id }) => id === q.before) + 1 : 0;
    const shown = closed.slice(from, from + peer.size);
    const study = peer.study && peer.learning ? {
      ...peer.study, improvements: peer.study.improvements.map(item =>
        item.learning ? { ...item, learning: progressOf(item, item.learning) } : item),
    } : peer.study;
    return {
      version: 1, at, ...(peer.follows && { mark: mark() }), projects: peer.projects, ...(peer.expects && { expectations: true }), lessons: peer.lessons.length ? { [peer.projects[0]]: peer.lessons.length } : {},
      ...(!from && study && { study }),
      ...(peer.learning && { learning: true }),
      open: from ? [] : peer.orders.filter(({ closedAt }) => closedAt === null).map(row),
      closed: shown.map(row),
      next: from + shown.length < closed.length ? shown.at(-1)!.id : null,
    } satisfies OrderPage;
  }
  function line(q: LineAPI['line'][0]): ProjectLine | string {
    peer.asked.push(q);
    if (q.task !== undefined && peer.older) return 'unavailable';
    const known = (peer.lines[q.project] ??= { revision: null, workflow: plain });
    let refused = q.workflow ? (peer.refusal ?? null) : null;
    if (q.workflow && (q.revision ?? null) !== known.revision) {
      refused = `order workflow refused: the line of ${q.project} changed since it was read: read it again`;
    }
    if (q.workflow && !refused) {
      peer.lines[q.project] = { revision: `r${Number(known.revision?.slice(1) ?? 0) + 1}`, workflow: q.workflow };
    }
    const now = peer.lines[q.project];
    const keep = ['.github', 'scripts'];
    return {
      version: 1, project: q.project, file: `/config/workflows/${q.project}.json`, revision: now.revision,
      problem: now.problem ?? null, refused, workflow: now.workflow,
      health: peer.health && { ...peer.health, blocked: peer.health.blocked.filter(({ id }) => !now.workflow.dismissed.includes(id)) },
      lessons: peer.lessons.filter(({ id }) => !now.workflow.dismissed.includes(id)), effects: peer.effects, families: ['anthropic', 'openai', 'zai'],
      named: [...keep, ...now.workflow.keep].filter((name) => q.task?.includes(`${name}/`)),
      recipe: {
        evidence: names.filter((name) => name !== 'base.current').map((name) => ({
          name, when: { 'review.threat': 'threat-trigger', 'review.attack_tests': 'threat-lists-tests' }[name] ?? null,
        })),
        keep, open: peer.opens, wakes: 3,
      },
    };
  }
  let nextOrder = 0;
  function improvementOrder(item: Improvement, request = item.request) {
    let id: string;
    do { id = `o${String(++nextOrder).padStart(9, '0')}`; } while (peer.orders.some(row => row.id === id));
    const work = order(id, 'planning', peer.now, { project: item.target, title: titleOf(request), createdAt: peer.now });
    peer.orders.unshift(work);
    return work;
  }
  function act(q: Act) {
    const now = peer.now;
    if (peer.failure) return peer.failure;
    peer.acted.push(q);
    if (peer.refusal) return { version: 1, order: null, refused: peer.refusal };
    if (q.act === 'learn') {
      const { id, change, revision } = q;
      const row = peer.orders.find((order) => order.id === id);
      const item = peer.study?.improvements.find((one) => one.id === id);
      if (change.kind === 'outcome' && !row) return refused(`unknown order ${id}`);
      if (change.kind !== 'outcome' && !item) return refused('no such improvement');
      const prior = change.kind === 'outcome' && row ? assessment(row) : undefined;
      if (!peer.learning || (prior ?? item?.learning)?.revision !== revision) {
        return { version: 1, order: null, refused: 'the assessment changed, read it again before deciding' };
      }
      if (change.kind === 'outcome' && row && prior) {
        if (row.closedAt == null) return refused('only a closed order can be assessed');
        if (row.phase === 'abandoned' && (change.outcome !== 'unknown' || change.pr != null)) {
          return refused('an abandoned order cannot have a delivery outcome or follow-up PR');
        }
        if (row.phase !== 'abandoned' && (change.outcome === 'unknown' || change.outcome === 'clear') &&
            (change.cause !== 'unknown' || change.pr != null)) {
          return refused('record the incident before its cause or follow-up PR');
        }
        if (change.pr != null && (!Number.isInteger(change.pr) || change.pr < 1 || change.pr > 2147483647 || change.pr === row.pr?.number)) {
          return refused('give a different, positive follow-up PR number');
        }
        if (change.restart != null) {
          const next = peer.orders.find(order => order.id === change.restart);
          if (!next) return refused(`unknown order ${change.restart}`);
          if (!restarts(row).includes(next)) {
            return refused('a restart must follow an abandonment in the same project and repository');
          }
        }
        row.learning = {
          ...prior, revision: revision + 1, at: now, source: 'owner', cause: change.cause,
          outcome: row.phase === 'abandoned' ? 'abandoned' : change.outcome, pr: change.pr ?? null,
          restart: change.restart ?? null, restartSource: change.restart ? 'owner' : null,
        };
      } else if (item?.learning) {
        const progress = item.learning;
        if (change.kind === 'launch' && (item.state !== 'open' || !progress.bound || !progress.route)) {
          return refused('the improvement is no longer open on its original target');
        }
        if (change.kind === 'activate') {
          const { activatedAt, bound, canVerify, pr, stage, workKind } = progressOf(item, progress);
          const verify = stage === 'unknown' && workKind === 'thread' && canVerify && pr != null;
          if (item.state !== 'started' || !item.work || !workKind || !bound || activatedAt != null || (stage !== 'merged' && !verify)) {
            return refused('only a merged change on the original target can be activated once');
          }
          if (verify && peer.confirmedMerges.get(item.work) !== pr) {
            return refused('the original pull request could not be confirmed as merged');
          }
        }
        if (change.kind === 'verdict') {
          const discovery = new Set(item.study ? peer.studyOrders.get(item.study) : undefined);
          for (const proposal of peer.study!.improvements) {
            if (proposal === item || (item.study && proposal.study === item.study)) {
              for (const quote of proposal.evidence) if (quote.id) discovery.add(quote.id);
            }
          }
          const issue = checkVerdict(item, change, peer.orders, peer.checkouts, discovery, atActivation.get(item));
          if (issue) return refused(issue);
        }
        progress.revision++;
        if (change.kind === 'launch') {
          item.state = 'started';
          progress.stage = 'working';
          progress.workKind = progress.route === 'order' ? 'order' : 'thread';
          progress.edited = (change.request ?? item.request).trim() !== item.request.trim();
          progress.reportIncluded = !!change.includeReport;
          if (progress.workKind === 'order') {
            const work = improvementOrder(item, change.request);
            item.work = work.id;
            launchedOrders.set(item, { id: work.id, project: work.project, createdAt: work.createdAt });
          } else {
            item.work = `fait-${id}`;
            progress.workGeneration = `gen-${item.work}`;
            peer.threads.unshift({
              id: item.work, generation: progress.workGeneration, slug: item.work, project: item.target, state: 'working', stage: 'code',
              fact: 'Working', note: null, session: `session-${item.work}`, wake: null,
              pane: { agent: item.work, harness: 'claude', state: 'working' }, activity: null, pr: null,
            });
          }
          return { version: 1, order: item.work, refused: null };
        } else if (change.kind === 'dismiss') {
          item.state = 'dismissed';
          progress.stage = 'dismissed';
          progress.reason = change.reason;
        } else if (change.kind === 'activate') {
          atActivation.set(item, new Set(peer.orders.map(order => order.id)));
          progress.stage = 'observing';
          progress.canVerify = false;
          progress.activatedAt = now;
        } else if (change.kind === 'verdict') {
          progress.stage = 'evaluated';
          progress.verdict = { value: change.verdict, finding: change.finding.trim(), orders: change.orders };
          progress.rollback = change.verdict === 'harmed';
          progress.judgedAt = now;
        }
      }
      return { version: 1, order: id, refused: null };
    }
    if (q.act === 'start') {
      const kept = peer.orders.find(({ slug, project, phase }) => slug === q.slug && project === q.project && phase !== 'abandoned');
      if (kept) return { version: 1, order: kept.id, refused: null };
      const starts = { phase: 'admitted' as const, thread: 'starting', who: 'fleet' as const, action: 'starts its agent' };
      let id = q.slug;
      for (let n = 2; peer.orders.some(one => one.id === id); n++) id = `${q.slug}-${n}`;
      peer.requestKeys.set(id, JSON.stringify([q.project, q.slug, q.repo, q.task, q.expected, q.mustNotChange]));
      peer.orders = [order(id, 'planning', now, { title: q.task.trim().split('\n')[0].replace(/^[# ]+/, ''), project: q.project, slug: q.slug, repo: q.repo, createdAt: now, ...starts }), ...peer.orders];
      return { version: 1, order: id, refused: null };
    }
    if (q.act === 'study') {
      const last = { status: 'running' as const, orders: peer.study!.unread, startedAt: now, endedAt: null, reason: null, model: null, partial: null };
      peer.study = { ...peer.study!, unread: 0, last };
      return { version: 1, order: 'study-1', refused: null };
    }
    if (q.act === 'improve' || q.act === 'dismiss') {
      const started = q.act === 'improve';
      const item = peer.study!.improvements.find((one) => one.id === q.id)!;
      const work = started ? improvementOrder(item).id : null;
      const improvements = peer.study!.improvements.map((one) => (one.id === q.id ? { ...one, state: started ? ('started' as const) : ('dismissed' as const), work } : one));
      /** What waits for the owner comes first. */
      improvements.sort((a, b) => Number(a.state !== 'open') - Number(b.state !== 'open'));
      peer.study = { ...peer.study!, improvements };
      return { version: 1, order: work ?? q.id, refused: null };
    }
    /** What the daemon writes of it, by which a window finds what it asked. */
    const moved = (one: FullOrder, phase?: OrderPhase) => {
      const at = Math.max(now, (one.movedAt ?? 0) + 1);
      return { ...one, movedAt: at, facts: [...one.facts, phase
        ? { kind: 'phase', by: 'owner', at, phase }
        : { kind: q.act, by: 'owner', at }] };
    };
    if (q.act === 'suspend' || q.act === 'resume') {
      const suspended = q.act === 'suspend' ? q.reason : null;
      const put = suspended === null
        ? { who: 'agent' as const, action: 'its agent builds the change', acts: ['suspend'] }
        : { who: 'nobody' as const, action: `suspended, \`fleet order resume ${q.id}\` takes it up again: ${suspended}`, acts: ['resume'], hold: null };
      peer.orders = peer.orders.map((one) => (one.id === q.id ? { ...moved(one), ...put, suspended } : one));
      return { version: 1, order: q.id, refused: null };
    }
    if (q.act === 'abandon') {
      const current = peer.orders.find(one => one.id === q.id);
      if (!current || current.closedAt != null) return refused('only an open order can be abandoned');
      peer.atAbandonment.set(q.id, new Set(peer.orders.map(one => one.id)));
      const ended = moved(current, 'abandoned');
      const at = ended.movedAt;
      const closed: FullOrder = {
        ...ended, phase: 'abandoned', who: 'nobody', action: 'the order is abandoned',
        hold: null, suspended: null, acts: [], closedAt: at, movedAt: at,
        steps: [...current.steps, { phase: 'abandoned', at }],
      };
      peer.orders = peer.orders.map(one => one.id === q.id ? closed : one);
      return { version: 1, order: q.id, refused: null };
    }
    peer.orders = peer.orders.map((one) =>
      one.id !== q.id ? one : { ...moved(one), hold: null, who: 'fleet', action: 'review.logic: round 1 runs' },
    );
    return { version: 1, order: q.id, refused: null };
  }
  return peer;
}
