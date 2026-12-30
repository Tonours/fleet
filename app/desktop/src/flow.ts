/**
 * The way that an order takes, drawn: five steps, the one where it is now, and the one that sent it back.
 * The daemon says the phase and who acts next, this file says what that means for the change.
 */
import { fails, isContested, isGiven, line, objectionsOf, phases, remarksOf, say, type OrderPhase, type OrderRow, type Piece } from './factory.ts';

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
/** Its agent holds the change: it works on it, asks something or cannot go on. */
const held = ({ who, action }: OrderRow) => who === 'agent' || (who === 'owner' && /^(?:answer its question|its (?:agent|thread)|Fleet is paused)/.test(action));
const sleeps = ({ action }: OrderRow) => /^sleeps until/.test(action);
/** Its owner put it aside: nothing goes on. */
const aside = ({ suspended, closedAt }: OrderRow) => closedAt === null && typeof suspended === 'string';
export const asks = ({ who, action }: OrderRow) => who === 'owner' && /^answer its question/.test(action);
/** How many objections only its agent answered, while its owner has to settle them. */
export const objections = ({ hold }: OrderRow) => Number(/^(\d+) blocking objections? that only its agent answered: /.exec(hold ?? '')?.[1] ?? 0);
/** A review still to be given. Its state alone says it: the line of a list has no why. */
const lacking = ({ name, state }: Piece) => /^review\.(?:logic|threat)$/.test(name) && (state === 'missing' || state === 'waiting');
/** The files of its CI that the PR changes, as the daemon marks them when no check is required. */
const ownChecks = ({ pr }: OrderRow) => (pr?.weakened ?? []).filter((what) => what.endsWith(' (CI)'));

/** Only the merge is left: its last sentence names the files to look at first. */
const merges = (order: OrderRow) => order.phase === 'ready' && order.who === 'owner' && !aside(order) && !asks(order);

/** What makes the proof of an open order weaker. */
export function cautionOf(order: OrderRow): string | undefined {
  if (!order.caution || order.closedAt !== null) return undefined;
  const changed = merges(order) ? [] : ownChecks(order);
  return [`${say(order.caution)}.`, changed.length > 0 && `Cette PR change sa CI : ${changed.join(', ').replaceAll(' (CI)', '')}.`].filter(Boolean).join(' ');
}

/**
 * The evidence, with why the piece that the order waits for is not there: a list says it in the `action` alone, and
 * only the reading of one order has the why of each piece.
 */
function evidenceOf({ action, evidence }: OrderRow): Piece[] {
  const [, name, why] = /^(?:sleeps until Fleet wakes it for )?([\w.-]+): (.+?)(?:; its PR was not read: .*)?$/s.exec(action) ?? [];
  return evidence.map((piece) => (piece.name === name ? { ...piece, why: piece.why ?? why } : piece));
}

/** The line of an order with the why of each piece, from its own reading. A piece that moved since keeps its new state. */
export const detailed = (row: OrderRow, full?: OrderRow): OrderRow =>
  full ? { ...row, evidence: row.evidence.map((piece) => full.evidence.find(({ name, state }) => name === piece.name && state === piece.state) ?? piece) } : row;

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
    if (i === at) return !open || aside(order) ? 'stopped' : order.who === 'owner' ? 'mine' : 'now';
    if (phase === from) return 'bad';
    if (from === 'reviewing' && phase === 'checking') return 'again';
    return back && !from && pieces.length > 0 && pieces.every(isGiven) ? 'done' : 'next';
  };
  return { at, from, steps: steps.map((step, i) => ({ ...step, mark: mark(step, i) })) };
}

/** The step to read first: the one that sent the change back, or where it is. */
export const main = ({ at, from }: Flow): StepPhase => from ?? line[Math.min(at, line.length - 1)].phase;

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
export function round({ steps }: Flow): { n: number; blocking: number } | undefined {
  const found = steps[3].pieces.flatMap(({ why = '' }) => {
    const said = /^round (\d+) (?:runs|of the \w+ review has (\d+) blocking)/.exec(why);
    return said ? [{ n: Number(said[1]), blocking: Number(said[2] ?? 0) }] : [];
  });
  return found.sort((a, b) => b.blocking - a.blocking || b.n - a.n)[0];
}
const points = (n: number) => `${n} ${n > 1 ? 'points bloquants' : 'point bloquant'}`;

/** What goes on, in two or three words, for the line of an order. A count and what it counts stay on one line. */
export function doing(order: OrderRow, { at, from }: Flow): string {
  if (order.closedAt !== null) return phases[order.phase];
  if (aside(order)) return 'Suspendu';
  if (order.who === 'owner') {
    const left = objections(order);
    return at === 4 ? 'Prêt à fusionner' : asks(order) ? 'Pose une question' : left ? `À arbitrer · ${objectionsOf(left).replace(' ', '\u00a0')}` : 'À débloquer';
  }
  if (order.who === 'github') return 'Contrôles en cours';
  if (order.who === 'fleet') return /^reads the PR again/.test(order.action) ? 'Relit la PR' : at === 3 ? 'Relecture en cours' : 'Fleet s’en occupe';
  if (sleeps(order)) return 'En veille';
  if (from) return from === 'checking' ? 'Répare les contrôles' : 'Corrige un défaut';
  return at === 0 ? 'Écrit le plan' : order.phase === 'building' ? 'Écrit le code' : 'Complète la PR';
}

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
  'Sans défaut, la PR sera à toi.',
  '',
];

/** Where the order is and what comes next, in two sentences. `by` is its agent. */
export function tell(order: OrderRow, flow: Flow, by: string): [now: string, then: string] {
  const { at, from } = flow;
  if (order.phase === 'delivered') return ['Cet ordre est fusionné.', 'Fleet s’arrête là et ne déploie rien.'];
  if (order.closedAt !== null) return ['Cet ordre est abandonné.', 'Fleet ne le suit plus. Sa branche et sa PR sont restées comme elles étaient.'];
  if (aside(order)) return ['Cet ordre est suspendu.', `Pourquoi : ${order.suspended!.replace(/[.\s]+$/, '')}. Fleet ne réveille plus son agent et ne lance plus de relecture.`];
  const next = `${ahead[at]} ${calm}`.trim();
  if (asks(order)) return [`${by} attend ta réponse.`, 'Le travail reprend dès que tu as répondu.'];
  if (merges(order)) {
    const touched = order.pr?.weakened ?? [];
    return [
      'Il ne manque que ta fusion.',
      touched.length
        ? `Elle touche ${ownChecks(order).length ? 'à ce qui la vérifie' : 'à des tests'}, regarde d’abord ${touched.join(', ')}.`
        : `Le plan, les contrôles${order.caution ? '' : ' exigés'} et la relecture sont acquis sur cette version de la PR.`,
    ];
  }
  if (from === 'checking' && !sleeps(order)) return [`Des contrôles ont échoué. ${by} les répare.`, `Ensuite : nouveaux contrôles, puis la relecture. ${calm}`];
  if (from && !sleeps(order)) {
    const n = round(flow)?.blocking ?? 1;
    return [
      `La relecture a trouvé ${points(n)}. ${by} ${n > 1 ? 'les corrige' : 'le corrige'}.`,
      `Ensuite : nouveaux contrôles, puis une autre relecture. ${calm}`,
    ];
  }
  if (order.who === 'agent' && order.phase === 'building' && /^its agent builds/.test(order.action)) return [`${by} écrit le code.`, next];
  if (order.who === 'agent' && at === 0 && /^its agent writes/.test(order.action)) return [`${by} écrit le plan.`, next];
  if (order.who === 'github') return ['GitHub vérifie le changement.', next];
  if (order.who === 'fleet' && at === 3 && /^review\.\w+: round \d+ runs/.test(order.action)) return ['Un autre agent relit le changement.', next];
  const [first, ...rest] = say(order.action).split(/\. (?=[A-ZÀ-Ý])/);
  const more = rest.join('. ');
  return [`${first}.`, order.who === 'owner' ? (more ? `${more}.` : '') : [more && `${more}.`, next].filter(Boolean).join(' ')];
}

/** The words on the way back from a step to the code, and whether the change is on it now. */
export function wayBack(flow: Flow, by: string): { words: string; from: 'checking' | 'reviewing'; on: boolean } {
  const { at, from, steps } = flow;
  const last = round(flow);
  if (from === 'checking') return { words: 'Contrôles à réparer', from, on: true };
  if (from) return { words: `Tour ${last?.n ?? 1} : ${points(last?.blocking ?? 1)}, renvoyé à ${by === 'Son agent' ? 'son agent' : by}`, from, on: true };
  const then = steps[3].pieces.some(isContested) ? 'réponse à vérifier' : 'après correction';
  return { words: at === 3 && last && last.n > 1 ? `Tour ${last.n}, ${then}` : 'Un défaut renvoie au code', from: 'reviewing', on: false };
}
