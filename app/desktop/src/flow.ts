/**
 * The way that an order takes, drawn: five steps, the one where it is now, and the one that sent it back.
 * The daemon says the phase and who acts next, this file says what that means for the change.
 */
import type { Tone } from '#components/status-label';
import { contestedIn, fails, isContested, isGiven, isHalted, isSlow, knownHoldKind, line, lower, objectionsOf, pieceName, remarksOf, say, type Expectation, type HoldKind, type OrderPhase, type OrderRow, type Overlap, type Piece } from './factory.ts';
import { capital } from './names.ts';
import type { Member } from './desktop';
import { causeOf, silentSince, type Cause } from './holds.ts';

/** `bad` sent the change back. `again` was done on a version that is being replaced. */
export type Mark = 'done' | 'now' | 'mine' | 'bad' | 'again' | 'next' | 'stopped';
export type StepPhase = (typeof line)[number]['phase'];
/** What a step leads to: a question its agent asks, what holds the order and the ways out, what the owner asked to see, or what one of its five steps gives. */
export type Place = 'question' | 'held' | 'ways' | 'result' | StepPhase;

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
const agentHeldKinds = new Set<HoldKind>([
  'stalled', 'reserved', 'command', 'threadGone', 'threadResolved', 'threadFailed', 'terminal', 'paused',
]);
/** Its agent holds the change: it works on it, asks something or cannot go on. */
const held = (order: OrderRow) =>
  order.who === 'agent' ||
  looksFirst(order) ||
  isHalted(order) ||
  (order.who === 'owner' &&
    (order.held && knownHoldKind(order.held.kind)
      ? agentHeldKinds.has(order.held.kind)
      : /^(?:answer its question|its (?:agent|thread)|Fleet is paused)/.test(order.action)));
const sleeps = ({ action }: OrderRow) => /^sleeps until/.test(action);
/** Its owner put it aside: nothing goes on. */
const aside = ({ suspended, closedAt }: OrderRow) => closedAt === null && typeof suspended === 'string';
export const asks = ({ who, action }: OrderRow) => who === 'owner' && /^answer its question/.test(action);
/** How many objections only its agent answered, while its owner has to settle them. */
export const objections = ({ hold, held }: OrderRow) =>
  held && knownHoldKind(held.kind)
    ? held.kind === 'contested'
      ? (held.count ?? 1)
      : 0
    : Number(/^(\d+) blocking objections? that only its agent answered: /.exec(hold ?? '')?.[1] ?? 0);
/** A check or a review still to be given. Its state alone says it: the line of a list has no why. */
const lacking = ({ name, state }: Piece) => /^(?:checks\.required|review\.(?:logic|threat))$/.test(name) && (state === 'missing' || state === 'waiting');
/** No reviewer reads what answers the last round of a review: its owner does. */
const ofOwner = (piece: Piece) => isContested(piece) || /, which gives for each a test /.test(piece.why ?? '');

/** Its owner set the objection aside on this device, for this exact version and review round. */
const setAside = (order: OrderRow) => !!order.setAside && order.who === 'owner' && !aside(order) && !asks(order) && objections(order) > 0 && !!order.pr;
/** The daemon says that only the merge is left, or the owner set aside the objection on this device. */
const merges = (order: OrderRow) => (order.phase === 'ready' && order.who === 'owner' && !aside(order) && /^merge /.test(order.action)) || setAside(order);
/** Its owner decides of the change now: to merge it, or of an objection to it. */
const decides = (order: OrderRow) => merges(order) || (order.who === 'owner' && !aside(order) && !asks(order) && objections(order) > 0);

/** How the daemon marks what a change does to the tests and to the CI that vouch for it, five of each at most, then a count: in a sentence, and in a few words. */
const weaker: [RegExp, string, (files: string, n: number) => string, (n: number, first: string) => string][] = [
  [/ \(deleted\)$/, '', (files, n) => `supprime ${n > 1 ? `${n} fichiers` : 'un fichier'} de tests\u00a0: ${files}`, (n) => (n > 1 ? `${n} fichiers de tests supprimés` : 'un fichier de tests supprimé')],
  [/ \(adds `(.+)`\)$/, ' ($1)', (files) => `ajoute de quoi empêcher des tests de tourner\u00a0: ${files}`, () => 'des tests empêchés de tourner'],
  [/^(\d+) more$/, '$1', (n) => `compte ${others(n)}`, (_, n) => others(n)],
  [/^marks not looked for: its diff cannot be read$/, '', () => 'n’a pas pu être lue en entier\u00a0: regarde si elle empêche des tests de tourner', () => 'une PR lue en partie'],
  [/ \(CI\)$/, '', (files) => `change sa CI\u00a0: ${files.replace(/, (\d+) more$/, ' et $1 de plus')}`, () => 'une CI changée'],
  [/^/, '', (files) => `touche à ce qui la vérifie\u00a0: ${files}`, () => 'ses vérifications touchées'],
];
const others = (n: string) => `${n} ${Number(n) > 1 ? 'autres points' : 'autre point'} de ce genre`;
/** The same, one for each kind. */
export function weakens(found: string[]) {
  const kinds = found.map((what) => weaker.findIndex(([form]) => form.test(what)));
  return weaker.flatMap(([form, kept, tell, brief], kind) => {
    const files = found.filter((_, i) => kinds[i] === kind).map((what) => what.replace(form, kept));
    return files.length ? [{ does: tell(files.join(', '), files.length), brief: brief(files.length, files[0]) }] : [];
  });
}

const sharedOf = (files: string[], more?: number) => [files.join(', '), more && `et ${more} de plus`].filter(Boolean).join(' ');

/** One other work on the files of an order: how it is called, and these files. A PR that has only some of them is named beside those. */
const crossingOf = ({ slug, number, title, files, moreFiles, prFiles, morePrFiles }: Overlap) => ({
  name: [title, slug, number && !prFiles && `PR #${number}`].filter(Boolean).join(' · '),
  files: sharedOf(files, moreFiles) + (prFiles ? `, dont ${sharedOf(prFiles, morePrFiles)} dans la PR #${number}` : ''),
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
  return [say(order.caution), ...weakens(own).map(({ does }) => `Cette PR ${does}`)].map((one) => `${one}.`).join(' ');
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
  const reached = setAside(order) ? 4 : places[order.phase] ?? Math.max(0, ...steps.map(({ ms }, i) => (ms === undefined ? 0 : i)));
  const failed = steps[2].pieces.some(fails) ? 'checking' : steps[3].pieces.some(fails) ? 'reviewing' : undefined;
  /** Put aside, nobody holds it: what is to mend says that it was back at the code. */
  const back = open && (reached === 2 || reached === 3) && (held(order) || (aside(order) && !!failed));
  const from = back ? failed : undefined;
  const at = back ? 1 : reached;
  const mark = ({ phase, pieces }: (typeof steps)[number], i: number): Mark => {
    if (i < at) return pieces.some(lacking) ? 'stopped' : 'done';
    if (i === at) return !open || aside(order) || isHalted(order) || isSlow(order) ? 'stopped' : order.who === 'owner' ? 'mine' : 'now';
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

/** What became of the checks that nothing requires, for who merges or merged, and in a few words. Nothing when all of them passed. */
export function optionalOf({ phase, who, pr }: OrderRow): { tone?: 'attention' | 'warning'; words: string; brief: string } | undefined {
  const merged = phase === 'delivered';
  if (!pr?.optional || !(merged || who === 'owner')) return;
  const { failed, more, running, whole } = pr.optional;
  const red = failed.length + more;
  const s = red > 1 ? 's' : '';
  const says = [
    red && [`Contrôle${s} facultatif${s} en échec : ${failed.join(', ')}${more ? ` et ${more} de plus` : ''}`, `${red > 2 ? `${red} contrôles facultatifs` : failed.join(' et ')} en échec`],
    !whole && ['Ses contrôles facultatifs n’ont pas tous été lus', 'des contrôles facultatifs non lus'],
    running && [`Des contrôles facultatifs ${merged ? 'étaient' : 'sont'} encore en cours`, 'des contrôles facultatifs en cours'],
  ].filter((one) => !!one);
  if (!says.length) return;
  return { tone: red || !whole ? (merged ? 'warning' : 'attention') : undefined, words: says.map(([words]) => words).join('. '), brief: says.map(([, brief]) => brief).join(', ') };
}

/** What the owner read here of the files of its change: how many are left, when all of them came, and whether they are `apart`, those of another commit. */
export interface Files {
  left?: number;
  apart: boolean;
}

/** What the merge of an order goes without, in a sentence and in a few words, and the part of its page that tells it. With a `tone` it is to look at before. */
export interface Left {
  says: string;
  brief: string;
  to: Exclude<Place, 'held' | 'ways' | 'planning' | 'ready'>;
  tone?: 'attention' | 'warning';
}

/** How many grave objections the Chief lifted for the owner. Fleet counts those of every round: the last one can have no word of it. */
export const waived = ({ action }: OrderRow) => Number(/; includes (\d+) Chief-approved waivers?/.exec(action)?.[1] ?? 0);

/** What its agent alone says of its reviews. Every change is not to be read for its safety: it is said, and calls for nothing. */
const declared: Record<string, Pick<Left, 'says' | 'brief'>> = {
  'review.threat': { says: 'Pas de relecture de sécurité\u00a0: son agent la dit inutile', brief: 'pas de relecture de sécurité' },
  'review.attack_tests': { says: 'Tests d’attaque gardés\u00a0: seul son agent le dit', brief: 'tests d’attaque non vérifiés' },
};
const wordOf = ({ name }: Piece) => declared[name] ?? { says: `${pieceName(name)}\u00a0: seul son agent le dit`, brief: `${pieceName(name)} non vérifié` };

/** What nothing proves where its owner can merge, the gravest first. It holds nothing back: it is theirs to know. */
export function leftOf(order: OrderRow, files?: Files): Left[] {
  if (!decides(order)) return [];
  const { pr, caution, remarks, expectations = [] } = order;
  const expected = (state: Expectation['state'], says: string, one: string, many: string): Left[] => {
    const all = expectations.filter((point) => point.state === state);
    const texts = all.map(({ text }) => text.replace(/[.\s]+$/, '')).join('\u00a0; ');
    return all.length ? [{ says: `${says}\u00a0: ${texts}`, brief: all.length > 1 ? `${all.length} attentes ${many}` : `une attente ${one}`, to: 'result', tone: 'warning' }] : [];
  };
  const checks = pr?.checks ?? [];
  const refused = caution ? 0 : checks.filter(({ state }) => state !== 'passed').length;
  const lifted = waived(order);
  const optional = optionalOf(order);
  const base = /^(\S+) requires no check on GitHub/.exec(caution ?? '')?.[1];
  const off = expectations.some(({ state }) => state === 'contradicted');
  const dismissed = setAside(order);
  const lacks = (name: string) => order.evidence.some((piece) => piece.name === name && !isGiven(piece));
  const all: (Left | false | undefined | 0)[] = [
    ...expected('contradicted', 'Contredit par la relecture', 'contredite', 'contredites'),
    dismissed && (off
      ? { says: 'Écart accepté ici', brief: 'écart accepté ici', to: 'reviewing', tone: 'warning' }
      : { says: objections(order) > 1 ? 'Objections écartées ici' : 'Objection écartée ici', brief: objections(order) > 1 ? 'objections écartées ici' : 'objection écartée ici', to: 'reviewing', tone: 'warning' }),
    refused && { says: `Contrôles exigés, ${checks.length - refused} ${checks.length - refused > 1 ? 'réussis' : 'réussi'} sur ${checks.length}`, brief: `${refused} ${refused > 1 ? 'contrôles exigés' : 'contrôle exigé'} en défaut`, to: 'checking', tone: 'warning' },
    ...weakens(pr?.weakened ?? []).map(({ does, brief }): Left => ({ says: `La PR ${does}`, brief, to: 'building', tone: 'warning' })),
    lifted && { says: `Le Chief a levé ${lifted > 1 ? `${lifted} objections graves` : 'une objection grave'}`, brief: `${lifted > 1 ? `${lifted} objections levées` : 'une objection levée'} par le Chief`, to: 'reviewing', tone: 'warning' },
    dismissed && lacks('base.current') && { says: 'Branche non mise à jour', brief: 'branche non à jour', to: 'checking', tone: 'warning' },
    dismissed && lacks('plan.archived') && { says: 'Plan non archivé', brief: 'plan non archivé', to: 'reviewing', tone: 'warning' },
    !!caution && { says: base ? `${base} n’exige aucun contrôle` : say(caution), brief: base ? 'aucun contrôle exigé' : 'une preuve plus faible', to: 'checking', tone: 'warning' },
    ...expected('unchecked', 'Non vérifié', 'non vérifiée', 'non vérifiées'),
    files?.apart && { says: 'Les fichiers affichés sont ceux d’une autre version', brief: 'fichiers d’une autre version', to: 'building', tone: 'warning' },
    optional?.tone && { says: optional.words, brief: optional.brief, to: 'checking', tone: optional.tone },
    !!remarks && { says: `${remarksOf(remarks)} à lire`, brief: `${remarksOf(remarks)} à lire`, to: 'reviewing' },
    files && !files.apart && files.left !== 0 && { says: filesOf(files.left), brief: lower(filesOf(files.left)), to: 'building' },
    optional && !optional.tone && { says: optional.words, brief: optional.brief, to: 'checking' },
    ...flowOf(order).steps[3].pieces.filter(({ state }) => state === 'declared').map((piece): Left => ({ ...wordOf(piece), to: 'reviewing' })),
  ];
  return all.filter((one) => !!one);
}
const filesOf = (n?: number) => (n === undefined ? 'Fichiers pas tous lus ici' : `${n} ${n > 1 ? 'fichiers' : 'fichier'} à lire`);

/** The same on one line. */
export const briefly = (left: Left[]) => capital(left.map(({ brief }) => brief).join(', '));

/** What was given for the version that its owner can merge, as far as it was read. */
export function provedOf(order: OrderRow, files?: Files): string[] {
  if (!decides(order)) return [];
  const { pr, caution, evidence } = order;
  const given = (name: string) => evidence.some((piece) => piece.name === name && piece.state === 'given');
  const checks = pr?.checks ?? [];
  const passed = checks.filter(({ state }) => state === 'passed').length;
  const ran = passed > 1 ? `${passed} contrôles ont tourné et passent` : '1 contrôle a tourné et passe';
  const says = caution ? (passed ? ran : !checks.length && 'Les contrôles qui ont tourné passent') : passed === checks.length && `Contrôles exigés${passed ? `, ${passed} sur ${passed}` : ' réussis'}`;
  return [
    given('checks.required') && says,
    !objections(order) && given('review.logic') && `Relecture${given('review.threat') ? '' : ' de la logique'} : rien ${waived(order) ? 'd’autre ' : ''}de bloquant`,
    files?.left === 0 && !files.apart && 'Plus aucun fichier à lire',
  ].filter((one) => !!one) as string[];
}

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
  /** The same in a sentence, then what comes next. What a merge stands on is told by `provedOf` and `leftOf`. */
  now: string;
  then: string;
  /** What holds it until its owner does something. */
  cause?: Cause;
  /** The last sign of an agent that is still working, past ten minutes. */
  quiet?: string;
}

/** A count that stays short however far it goes. */
export const few = (n: number, one: string, many: string) => `${['', 'Une', 'Deux'][n] ?? (n < 100 ? n : 'Des')} ${n > 1 ? many : one}`;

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
export function stateOf(order: OrderRow, by: string, member?: Member): State {
  if (order.phase === 'delivered') return { word: 'Fusionné', mark: 'success', now: 'Cet ordre est fusionné.', then: 'Fleet s’arrête là et ne déploie rien.' };
  if (order.closedAt !== null)
    return { word: 'Abandonné', mark: 'muted', now: 'Cet ordre est abandonné.', then: 'Fleet ne le suit plus. Sa branche et sa PR sont restées comme elles étaient.' };
  if (aside(order)) {
    return { word: 'Suspendu', mark: 'muted', now: 'Cet ordre est suspendu.', then: 'Fleet ne réveille plus son agent et ne lance plus de relecture.' };
  }
  if (isHalted(order)) {
    const why = order.action.split('; its PR was not read: ')[1];
    const back = why ? `Sa PR n’a pas pu être lue non plus : ${why}. Il repartira seul une fois les deux revenues.` : 'Il repartira seul avec elle.';
    return { word: 'À l’arrêt', mark: 'muted', now: 'Cet ordre attend la commande de Fleet.', then: `Elle ne se lance plus. ${back}` };
  }
  const quiet = order.who === 'agent' && silentSince(member);
  if (quiet) return { quiet, word: 'Sans activité', mark: 'attention', now: 'Son agent ne donne plus de signe.', then: 'Vérifie son terminal.' };
  const [first, ...rest] = say(order.action).split(/\. (?=[A-ZÀ-Ý])/);
  const now = `${first}.`;
  const more = rest.length ? `${rest.join('. ')}.` : '';
  if (order.who === 'owner') {
    if (asks(order)) return { word: 'Une question', mark: 'attention', act: 'Répondre', now: `${by} attend ta réponse.`, then: 'Le travail reprend dès que tu as répondu.' };
    if (setAside(order)) {
      const off = order.expectations?.some(({ state }) => state === 'contradicted');
      return {
        word: off ? 'Écart accepté' : 'Objection écartée',
        mark: 'warning',
        act: 'Fusionner',
        now: 'Fleet ne sort pas cette PR du brouillon tant que l’objection tient. La fusion se fait sur GitHub.',
        then: '',
      };
    }
    if (merges(order)) {
      const doubt = leftOf(order).some(({ tone }) => tone);
      return { word: doubt ? 'Prêt, à regarder' : 'Prêt à fusionner', mark: doubt ? 'warning' : 'attention', act: 'Fusionner', now: 'Il ne manque que ta fusion.', then: '' };
    }
    const left = objections(order);
    if (left) {
      if (order.held?.kind === 'contested') {
        return {
          word: few(left, 'objection', 'objections'),
          mark: 'attention',
          act: 'Trancher',
          now: `Seul son agent a répondu à ${objectionsOf(left)}.`,
          then: 'Fais vérifier sa réponse, ou fusionne la PR sur GitHub telle quelle.',
        };
      }
      return { word: few(left, 'objection', 'objections'), mark: 'attention', act: 'Trancher', now, then: more };
    }
    const cause = causeOf(order);
    if (!cause) return { word: 'Démarre', mark: 'running', now, then: more };
    return { word: cause.word, ...(cause.kind === 'paused' ? { mark: 'resting' } : cause.kind === 'slow' ? { mark: 'warning' } : { mark: cause.kind === 'terminal' ? 'attention' : 'destructive', act: 'Débloquer' }), now: `${cause.title}.`, then: '', cause };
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
    const n = /^review\.\w+: round (\d+) runs/.exec(order.action)?.[1];
    return { ...(n ? better('Un autre agent relit le changement.') : goes), word: Number(n) > 1 ? `Relecture, tour ${n}` : 'En relecture' };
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
