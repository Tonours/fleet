/**
 * The way that an order takes, drawn: five steps, the one where it is now, and the one that sent it back.
 * The daemon says the phase and who acts next, this file says what that means for the change.
 */
import type { Tone } from '#components/status-label';
import { contestedIn, fails, isContested, isGiven, isHalted, line, objectionsOf, remarksOf, say, type OrderPhase, type OrderRow, type Overlap, type Piece } from './factory.ts';

/** `bad` sent the change back. `again` was done on a version that is being replaced. */
export type Mark = 'done' | 'now' | 'mine' | 'bad' | 'again' | 'next' | 'stopped';
export type StepPhase = (typeof line)[number]['phase'];

export interface Step {
  phase: StepPhase;
  name: string;
  mark: Mark;
  ms?: number;
  pieces: Piece[];
}

export interface Flow {
  /** Where the change is. One past the last step once it is merged. */
  at: number;
  /** The step that sent it back to its agent. */
  from?: 'checking' | 'reviewing';
  steps: Step[];
}

const places: Partial<Record<OrderPhase, number>> = { admitted: 0, planning: 0, building: 1, checking: 2, reviewing: 3, ready: 4, delivered: 5 };
/** Its agent asks something. The Chief answers it, or hands it to the owner. */
const looksFirst = ({ action }: OrderRow) => /^the Chief answers its question/.test(action);
/** Its agent holds the change: it works on it, asks something or cannot go on. */
const held = (order: OrderRow) => order.who === 'agent' || looksFirst(order) || isHalted(order) || (order.who === 'owner' && /^(?:answer its question|its (?:agent|thread)|Fleet is paused)/.test(order.action));
const sleeps = ({ action }: OrderRow) => /^sleeps until/.test(action);
/** Its owner put it aside: nothing goes on. */
const aside = ({ suspended, closedAt }: OrderRow) => closedAt === null && typeof suspended === 'string';
export const asks = ({ who, action }: OrderRow) => who === 'owner' && /^answer its question/.test(action);
/** How many objections only its agent answered, while its owner has to settle them. */
export const objections = ({ hold }: OrderRow) => Number(/^(\d+) blocking objections? that only its agent answered: /.exec(hold ?? '')?.[1] ?? 0);
/** A review still to be given. Its state alone says it: the line of a list has no why. */
const lacking = ({ name, state }: Piece) => /^review\.(?:logic|threat)$/.test(name) && (state === 'missing' || state === 'waiting');
/** No reviewer reads what answers the last round of a review: its owner does. */
const ofOwner = (piece: Piece) => isContested(piece) || /, which gives for each a test /.test(piece.why ?? '');

/** Its owner decides of the change now: to merge it, or of an objection to it. */
const decides = (order: OrderRow) => order.who === 'owner' && !aside(order) && !asks(order) && (order.phase === 'ready' || objections(order) > 0);
const merges = (order: OrderRow) => order.phase === 'ready' && decides(order);

/** How the daemon marks what a change does to the tests and to the CI that vouch for it, five of each at most, then a count. */
const weaker: [RegExp, string, (files: string, n: number) => string][] = [
  [/ \(deleted\)$/, '', (files, n) => `supprime ${n > 1 ? `${n} fichiers` : 'un fichier'} de tests\u00a0: ${files}`],
  [/ \(adds `(.+)`\)$/, ' ($1)', (files) => `ajoute de quoi empêcher des tests de tourner\u00a0: ${files}`],
  [/^(\d+) more$/, '$1', (n) => `compte ${n} ${Number(n) > 1 ? 'autres points' : 'autre point'} de ce genre`],
  [/^marks not looked for: its diff cannot be read$/, '', () => 'n’a pas pu être lue en entier\u00a0: regarde si elle empêche des tests de tourner'],
  [/ \(CI\)$/, '', (files) => `change sa CI\u00a0: ${files.replace(/, (\d+) more$/, ' et $1 de plus')}`],
  [/^/, '', (files) => `touche à ce qui la vérifie\u00a0: ${files}`],
];
/** The same in one sentence for each kind. */
function weakens(found: string[], subject: string): string {
  const kinds = found.map((what) => weaker.findIndex(([form]) => form.test(what)));
  const facts = weaker.flatMap(([form, kept, tell], kind) => {
    const files = found.filter((_, i) => kinds[i] === kind).map((what) => what.replace(form, kept));
    return files.length ? [tell(files.join(', '), files.length)] : [];
  });
  return facts.map((fact, i) => `${i ? 'Elle' : subject} ${fact}.`).join(' ');
}
/** The gravest of it, in a few words: its page names the files, and tells the rest. */
export const weakness = (found: string[]) => weakens(found.filter((what) => !/^\d+ more$/.test(what)), 'La PR').split('\u00a0:')[0];

const filesOf = (files: string[], more?: number) => [files.join(', '), more && `et ${more} de plus`].filter(Boolean).join(' ');

/** One other work on the files of an order: how it is called, and these files. A PR that has only some of them is named beside those. */
const crossingOf = ({ slug, number, title, files, moreFiles, prFiles, morePrFiles }: Overlap) => ({
  name: [title, slug, number && !prFiles && `PR #${number}`].filter(Boolean).join(' · '),
  files: filesOf(files, moreFiles) + (prFiles ? `, dont ${filesOf(prFiles, morePrFiles)} dans la PR #${number}` : ''),
});

/** The other live work that changes the files of an open order. It holds nothing back. */
export function crossingsOf({ closedAt, overlaps, overlapsOmitted, overlapsUnknown }: OrderRow) {
  if (closedAt !== null || (!overlaps?.length && !overlapsUnknown?.length)) return undefined;
  return {
    works: (overlaps ?? []).map(crossingOf),
    more: overlapsOmitted ? `Et ${overlapsOmitted} de plus.` : undefined,
    unknown: overlapsUnknown?.length ? 'Fleet n’a pas pu lire tous les autres travaux du dépôt.' : undefined,
  };
}

/** What makes the proof of an open order weaker. */
export function cautionOf(order: OrderRow): string | undefined {
  if (!order.caution || order.closedAt !== null) return undefined;
  const own = decides(order) ? [] : (order.pr?.weakened ?? []).filter((what) => what.endsWith(' (CI)'));
  return [`${say(order.caution)}.`, weakens(own, 'Cette PR')].filter(Boolean).join(' ');
}

/** The piece that the order waits for now, and why it is not there. */
const awaited = ({ action }: OrderRow) => /^(?:sleeps until Fleet wakes it for )?([\w.-]+): (.+?)(?:; its PR was not read: .*)?$/s.exec(action)?.slice(1) ?? [];
/**
 * The evidence, with why the piece that the order waits for is not there: a list says it in the `action` alone, and
 * only the reading of one order, which can be older, has the why of each piece.
 */
function evidenceOf(order: OrderRow): Piece[] {
  const [name, why] = awaited(order);
  return order.evidence.map((piece) => (piece.name === name ? { ...piece, why } : piece));
}

/** Still to give, but for the base and the archive of the plan: they come after a decision of its owner, and `endOf` tells them. */
const isOpen = (piece: Piece) => !isGiven(piece) && !['base.current', 'plan.archived'].includes(piece.name);
/** What the reviews still have to give, whose names a newer recipe can add to. */
const openOf = ({ steps }: Flow) => steps[3].pieces.filter(isOpen);

/**
 * What the reviews of this version still owe. As in the daemon, every one that a reviewer gives comes before the decision
 * of its owner. `unsure` where nothing says why one is missing: it is to give or to settle. The attack tests are its
 * agent's to keep, and hold no review.
 */
export function owedOf(order: OrderRow): 'nothing' | 'review' | 'decision' | 'unsure' {
  const open = openOf(flowOf(order));
  if (!open.length) return 'nothing';
  if (open.some((piece) => lacking(piece) && !ofOwner(piece) && (piece.state === 'waiting' || piece.why))) return 'review';
  const [now] = awaited(order);
  return open.some(ofOwner) && open.every((piece) => ofOwner(piece) || [now, 'review.attack_tests'].includes(piece.name)) ? 'decision' : 'unsure';
}

/**
 * The version that this reading is of. An older daemon does not say its commit: the last move of the order stands for it.
 * An agent that answers in words alone hands the same commit over again, and its reviews are judged anew.
 */
const versionOf = ({ pr, movedAt, tally }: OrderRow) => pr && `${pr.head ?? movedAt} ${tally.versions}`;
export const sameVersion = (one: OrderRow, other: OrderRow) => versionOf(one) === versionOf(other);

/**
 * The line of an order with the why of each piece, from its own reading. A piece that moved since keeps its new state, and
 * what was said of an earlier version says nothing of this one.
 */
export const detailed = (row: OrderRow, full?: OrderRow): OrderRow =>
  full && sameVersion(full, row) ? { ...row, evidence: row.evidence.map((piece) => full.evidence.find(({ name, state }) => name === piece.name && state === piece.state) ?? piece) } : row;

/** What the reviews answered on what the owner expects: nothing yet, their word, one that Fleet reads again, or no answer. */
export type Heard = 'next' | 'read' | 'again' | 'never';
export function heardOf(order: OrderRow): Heard {
  // The daemon says nothing more of an order that was given up.
  if (order.phase === 'abandoned') return 'never';
  const logic = evidenceOf(order).find(({ name }) => name === 'review.logic');
  const answered = order.expectations?.some(({ state }) => state !== 'unchecked') || objections(order) > 0;
  if (!answered && !(logic && (logic.state === 'unread' || isGiven(logic) || isContested(logic) || fails(logic)))) return order.closedAt === null ? 'next' : 'never';
  return order.stale ? 'again' : 'read';
}

export function flowOf(order: OrderRow): Flow {
  const evidence = evidenceOf(order);
  const known = new Set<string>(line.flatMap(({ gives }) => gives));
  const steps = line.map(({ phase, name, gives }) => ({
    phase,
    name,
    ms: order.tally.ms[phase],
    // A piece that a newer recipe asks for is shown with the reviews, a step of the project's own with the code.
    pieces: evidence.filter(
      ({ name }) =>
        (gives as readonly string[]).includes(name) ||
        (!known.has(name) && phase === (name.startsWith('step.') ? 'building' : 'reviewing')),
    ),
  }));
  const open = order.closedAt === null;
  const reached = places[order.phase] ?? Math.max(0, ...steps.map(({ ms }, i) => (ms === undefined ? 0 : i)));
  const failed = steps[2].pieces.some(fails) ? 'checking' : steps[3].pieces.some(fails) ? 'reviewing' : undefined;
  /** Put aside, nobody holds it: what is to mend says that it was back at the code. */
  const back = open && (reached === 2 || reached === 3) && (held(order) || (aside(order) && !!failed));
  const from = back ? failed : undefined;
  const at = back ? 1 : reached;
  const mark = ({ phase, pieces }: (typeof steps)[number], i: number): Mark => {
    if (i < at) return pieces.some(lacking) ? 'stopped' : 'done';
    if (i === at) return !open || aside(order) || isHalted(order) ? 'stopped' : order.who === 'owner' ? 'mine' : 'now';
    if (phase === from) return 'bad';
    if (from === 'reviewing' && phase === 'checking') return 'again';
    return back && !from && pieces.length > 0 && pieces.every(isGiven) ? 'done' : 'next';
  };
  return { at, from, steps: steps.map((step, i) => ({ ...step, mark: mark(step, i) })) };
}

/** It was given, and Fleet reads the PR that it was given on once more. */
export const rereads = ({ mark, pieces }: Step) => mark === 'done' && pieces.some(({ state }) => state === 'unread');

export const markSays: Record<Mark, string> = {
  done: 'fait',
  now: 'en cours',
  mine: 'à toi',
  bad: 'renvoyé',
  again: 'à refaire',
  next: 'à venir',
  stopped: 'arrêté ici',
};

/** The last review that has something to say: its round, and what it found blocking. */
function round({ steps }: Flow): { n: number; blocking: number } | undefined {
  const found = steps[3].pieces.flatMap(({ why = '' }) => {
    const said = /^round (\d+) (?:runs|of the \w+ review has (\d+) blocking)/.exec(why);
    return said ? [{ n: Number(said[1]), blocking: Number(said[2] ?? 0) }] : [];
  });
  return found.sort((a, b) => b.blocking - a.blocking || b.n - a.n)[0];
}
const points = (n: number) => `${n} ${n > 1 ? 'points bloquants' : 'point bloquant'}`;

/** What became of the checks that nothing requires, for who merges or merged. Nothing when all of them passed. */
export function optionalOf({ phase, who, pr }: OrderRow): { tone?: 'attention' | 'warning'; words: string } | undefined {
  const merged = phase === 'delivered';
  if (!pr?.optional || !(merged || who === 'owner')) return;
  const { failed, more, running, whole } = pr.optional;
  const red = failed.length + more;
  const s = red > 1 ? 's' : '';
  const says = [
    red && `Contrôle${s} facultatif${s} en échec : ${failed.join(', ')}${more ? ` et ${more} de plus` : ''}`,
    !whole && 'Ses contrôles facultatifs n’ont pas tous été lus',
    running && `Des contrôles facultatifs ${merged ? 'étaient' : 'sont'} encore en cours`,
  ].filter(Boolean);
  if (!says.length) return;
  return { tone: red || !whole ? (merged ? 'warning' : 'attention') : undefined, words: says.join('. ') };
}

/** What the last reviews leave to read, wherever the owner can merge: a remark holds nothing back. */
export const remarksLeft = (order: OrderRow) =>
  order.remarks && order.who === 'owner' && (order.phase === 'ready' || objections(order)) ? `${remarksOf(order.remarks)} à lire dans Relecture` : undefined;

const calm = 'Tu n’as rien à faire.';
const ahead = [
  'Ensuite : le code, les contrôles de GitHub, puis la relecture.',
  'Ensuite : les contrôles de GitHub, puis la relecture.',
  'Ensuite : un autre agent relit le changement.',
];

/** Where an order stands, said once for each place that shows it: its line, its page, a screen reader. */
export interface State {
  /** Two or three words, which hold on one line. */
  word: string;
  mark: Tone;
  /** What its owner does of it. */
  act?: 'Répondre' | 'Trancher' | 'Fusionner' | 'Débloquer';
  /** The same in a sentence, then what comes next. */
  now: string;
  then: string;
}

/** A count that stays short however far it goes. */
const few = (n: number, one: string, many: string) => `${['', 'Une', 'Deux'][n] ?? (n < 100 ? n : 'Des')} ${n > 1 ? many : one}`;

/** What holds an order, by how the daemon says it. Its owner frees it, but for the last two: they do nothing of the order itself. */
const stops: [RegExp, Partial<State>][] = [
  [/^PR #\d+ is closed: /, { word: 'PR fermée' }],
  [/^no check ran on PR |^\S+ requires no status check, so /, { word: 'Sans contrôle' }],
  [/^the .+\. Mend it, then `fleet order retry /s, { word: 'Relecture en panne' }],
  [/^its agent was woken /, { word: 'Bloqué' }],
  [/^its thread (?:is gone|is resolved|failed): /, { word: 'Agent perdu' }],
  [/^its agent is blocked: /, { word: 'Au terminal' }],
  [/^Fleet is paused: /, { word: 'En pause', mark: 'resting', act: undefined }],
  [/^its agent is starting; /, { word: 'Démarre', mark: 'running', act: undefined }],
];

/** The end of the way, once no review nor decision is left. A branch that takes its base in is checked again. */
function endOf(order: OrderRow, agent: string): string {
  const [now] = awaited(order);
  const lacks = (name: string) => name !== now && order.evidence.some((piece) => piece.name === name && !isGiven(piece));
  const before = [lacks('plan.archived') && `${agent} archive le plan`, lacks('base.current') && 'la branche est mise à jour et vérifiée à nouveau'].filter(Boolean);
  return `Sans défaut, ${before.length ? `${before.join(', ')}, puis ` : ''}la PR sera à toi.`;
}

/**
 * What comes once what goes on now is done, in the daemon's own order: its owner is asked once nothing else is open. Its
 * agent gives at once all that it owes, and what it mends is another version. A review that runs can still find something.
 */
function nextOf(order: OrderRow, { at, from, steps }: Flow, agent: string, decision: string): string {
  // What an earlier daemon read may not hold any more.
  if (/^reads the PR again/.test(order.action)) return '';
  if (at === 0) return ahead[0];
  if (at === 4) return '';
  const [now] = awaited(order);
  const left = evidenceOf(order).filter(isOpen);
  if (at === 1) {
    const owed = owedOf(order);
    if (from || left.some((piece) => piece.name === now && fails(piece)))
      return `Ensuite : nouveaux contrôles, puis ${owed === 'decision' ? decision : from === 'reviewing' && owed === 'review' ? 'une autre relecture' : 'la relecture'}.`;
    if (owed === 'review' || owed === 'unsure') return ahead[1];
    const checks = now === 'base.current' ? 'nouveaux contrôles' : left.some(({ name }) => name === 'checks.required') ? 'les contrôles de GitHub' : '';
    if (owed === 'decision') return `Ensuite : ${checks && `${checks}, puis `}${decision}.`;
    return `${checks && `Ensuite : ${checks}. `}${endOf(order, agent)}`;
  }
  // Reviews run side by side: one that waits beside another does not come after it.
  const others = left.filter(({ name, state }) => name !== now && !(at === 3 && state === 'waiting'));
  const first = others.find((piece) => !isContested(piece));
  if (!first) return others.length ? `Ensuite${at === 3 ? ', sans autre défaut' : ''} : ${decision}.` : endOf(order, agent);
  const ofAgent = ({ name }: Piece) => name === 'review.attack_tests' || steps[1].pieces.some((piece) => piece.name === name);
  if (ofAgent(first)) {
    const then = others.filter((piece) => !ofAgent(piece));
    return `Ensuite : ${agent} complète la PR${then.length && then.every(isContested) ? `, puis${at === 3 ? ', sans autre défaut,' : ''} ${decision}` : ''}.`;
  }
  if (fails(first)) return `Ensuite : ${agent} corrige ce qu’une relecture a déjà trouvé.`;
  if (at === 3) return '';
  return first.why ? ahead[2] : 'Ensuite : la relecture.';
}

/** The state of an order, `by` its agent. Who acts next comes before what sent the change back. */
export function stateOf(order: OrderRow, by: string): State {
  if (order.phase === 'delivered') return { word: 'Fusionné', mark: 'success', now: 'Cet ordre est fusionné.', then: 'Fleet s’arrête là et ne déploie rien.' };
  if (order.closedAt !== null)
    return { word: 'Abandonné', mark: 'muted', now: 'Cet ordre est abandonné.', then: 'Fleet ne le suit plus. Sa branche et sa PR sont restées comme elles étaient.' };
  if (aside(order)) {
    const why = order.suspended!.replace(/[.\s]+$/, '');
    return { word: 'Suspendu', mark: 'muted', now: 'Cet ordre est suspendu.', then: `Pourquoi : ${why}. Fleet ne réveille plus son agent et ne lance plus de relecture.` };
  }
  if (isHalted(order)) {
    const why = order.action.split('; its PR was not read: ')[1];
    const back = why ? `Sa PR n’a pas pu être lue non plus : ${why}. Il repartira seul une fois les deux revenues.` : 'Il repartira seul avec elle.';
    return { word: 'À l’arrêt', mark: 'muted', now: 'Cet ordre attend la commande de Fleet.', then: `Elle ne se lance plus. ${back}` };
  }
  const [first, ...rest] = say(order.action).split(/\. (?=[A-ZÀ-Ý])/);
  const now = `${first}.`;
  const more = rest.length ? `${rest.join('. ')}.` : '';
  if (order.who === 'owner') {
    if (asks(order)) return { word: 'Une question', mark: 'attention', act: 'Répondre', now: `${by} attend ta réponse.`, then: 'Le travail reprend dès que tu as répondu.' };
    const weak = weakens(order.pr?.weakened ?? [], 'Cette version');
    if (merges(order)) {
      const then = weak
        ? `${weak} Commence par là.`
        : `Le plan, les contrôles${order.caution ? '' : ' exigés'} et la relecture sont acquis sur cette version de la PR.`;
      const doubt = !!weak || !!optionalOf(order)?.tone;
      return { word: doubt ? 'Prêt, à regarder' : 'Prêt à fusionner', mark: doubt ? 'warning' : 'attention', act: 'Fusionner', now: 'Il ne manque que ta fusion.', then };
    }
    const left = objections(order);
    if (left) return { word: few(left, 'objection', 'objections'), mark: 'attention', act: 'Trancher', now, then: `${more} ${weak}`.trim() };
    const pulls = Number(/^(?:its branch has )?(\d+) open PRs/.exec(order.action)?.[1] ?? 0);
    const stop = pulls ? { word: few(pulls, 'PR ouverte', 'PR ouvertes') } : stops.find(([says]) => says.test(order.action))?.[1];
    return { word: 'À débloquer', mark: 'destructive', act: 'Débloquer', now, then: more, ...stop };
  }

  const flow = flowOf(order);
  const { at, from } = flow;
  const agent = by === 'Son agent' ? 'son agent' : by;
  const open = openOf(flow);
  const left = open.reduce((n, piece) => n + contestedIn(piece), 0);
  /** What its agent has not answered yet is not counted. */
  const decision = left > 0 && !open.some(fails) ? `ta décision sur ${left > 1 ? 'les objections' : 'l’objection'}` : 'ta décision';
  const after = nextOf(order, flow, agent, decision);
  const next = [left > 0 && `Seul ${agent} a répondu à ${objectionsOf(left)}.`, after, calm].filter(Boolean).join(' ');
  /** What the daemon says of it, unless this window says it better. */
  const goes = { mark: 'running', now, then: [more, next].filter(Boolean).join(' ') } as const;
  const better = (now: string) => ({ ...goes, now, then: next });
  if (order.who === 'github') return { ...better('GitHub vérifie le changement.'), word: 'Contrôles', mark: 'resting' };
  if (order.who === 'fleet') {
    if (order.action === 'starts its agent') return { ...goes, word: 'Démarre' };
    if (looksFirst(order)) return { word: 'Avec le Chief', mark: 'running', now, then: `Il y répond, ou te la transmet. ${calm}` };
    if (/^reads the PR again/.test(order.action)) return { ...goes, word: 'Relit la PR' };
    if (at !== 3) return { ...goes, word: 'Fleet s’en occupe' };
    return { ...(/^review\.\w+: round \d+ runs/.test(order.action) ? better('Un autre agent relit le changement.') : goes), word: 'En relecture' };
  }
  if (sleeps(order)) return { ...goes, word: 'En veille', mark: 'resting' };
  if (from === 'checking') return { word: 'Répare un échec', mark: 'running', now: `Des contrôles ont échoué. ${by} les répare.`, then: `${after} ${calm}` };
  if (from) {
    const n = round(flow)?.blocking ?? 1;
    return { word: 'Corrige un défaut', mark: 'running', now: `La relecture a trouvé ${points(n)}. ${by} ${n > 1 ? 'les corrige' : 'le corrige'}.`, then: `${after} ${calm}` };
  }
  if (at === 0) return { ...(/^its agent writes/.test(order.action) ? better(`${by} écrit le plan.`) : goes), word: 'Écrit le plan' };
  if (order.phase === 'building') return { ...(/^its agent builds/.test(order.action) ? better(`${by} écrit le code.`) : goes), word: 'Écrit le code' };
  return { ...goes, word: 'Complète la PR' };
}
