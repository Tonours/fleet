import { lateHour, months, type Snapshot } from './board.ts';
import { listedPull, memberPull, type Member } from './desktop.ts';

/** The facts that speak of the terminal alone, without a PR or a question. */
const terminals = new Map([
  ['Starting', 'Démarrage'],
  ['Working', 'En cours'],
  ['Idle', 'Au repos'],
  ['Sleeping', 'En veille'],
  ['No agent running', 'Agent arrêté'],
  ['Pane blocked', 'Terminal bloqué'],
]);

const words = new Map([
  ...terminals,
  // The board: `board/topic.rs`.
  ['le chief décide', 'Attend une décision'],
  ['Answer question', 'Attend ta réponse'],
  ['Merged', 'PR fusionnée'],
  ['PR closed', 'PR fermée'],
  ['Finishing after merge', 'PR fusionnée, l’agent termine'],
  ['Finishing after close', 'PR fermée, l’agent termine'],
  ['Report complete', 'Compte rendu prêt'],
  ['Finished', 'Travail terminé'],
  ['Done', 'Travail terminé'],
  ['Stopping', 'Arrêt en cours'],
  ['Stopped', 'Travail arrêté'],
  ['Failed', 'En échec'],
  ['Checks running', 'CI en cours'],
  ['Checks failed', 'CI en échec'],
  ['Awaiting review', 'Attend une relecture'],
  ['Changes requested', 'Modifications demandées'],
  ['Ready to merge', 'PR prête à fusionner'],
  ['Status unavailable', 'État de la PR inconnu'],
  ['Waiting for triage', 'Attend le tri'],
  ['Triaging', 'Tri en cours'],
  ['Queued', 'En file'],
  ['Preview only', 'Aperçu seul'],
  ['Waits for folder trust', 'Attend l’accès au dossier'],
  ['Skipped', 'Ticket laissé de côté'],
  ['Check outcome', 'Résultat à vérifier'],
  ['Approve proposal', 'Proposition à approuver'],
  ['Trust repository', 'Accès au dépôt à accorder'],
  // GitHub PR overview: `daemon/pr_overview.rs`.
  ['Draft', 'Brouillon'],
  ['Conflicts with base', 'Conflits avec la branche de base'],
  ['Behind base', 'En retard sur la branche de base'],
  ['New inline comments', 'Nouveaux commentaires sur le code'],
  ['Approved', 'Approuvée'],
  ['No review required', 'Aucune relecture requise'],
  ['Review required', 'Relecture requise'],
  ['Mergeable', 'Fusion possible'],
  ['no checks', 'Aucun contrôle'],
  ['No write access', 'Pas de droit d’écriture'],
  ['Blocked by branch rules', 'Fusion bloquée par les règles de la branche'],
  ['blocked by branch rules', 'Fusion bloquée par les règles de la branche'],
  ['Some checks not passing', 'Des contrôles ne passent pas'],
  ['Merge state unknown', 'État de la fusion inconnu'],
  ['Waiting', 'En attente'],
  ['Green', 'CI au vert'],
  ['not announced', 'Pas encore annoncée'],
  ['announcement not checked', 'Annonce non vérifiée'],
  ['specialist tick unfinished', 'Un spécialiste s’en occupe'],
  ['follow-up already handled or claimed', 'Suite déjà prise en charge'],
  ['follow-up start queued', 'Suite en file'],
  ['follow-up target unknown', 'Suite inconnue'],
  ['no follow-up observed', 'Aucune suite lancée'],
  [
    "a thread started for another task holds this PR's branch; the conflict stays open",
    'Un autre travail occupe la branche de cette PR, le conflit reste ouvert',
  ],
  ['see the PR event in Slack', 'Voir l’événement dans Slack'],
]);

const units: Record<string, string> = { m: 'min', h: 'h', d: 'j' };
const span = (age: string) =>
  age === '<1m' ? 'moins d’une minute' : age.replace(/^(\d+)([mhd])$/, (_, count, unit) => `${count} ${units[unit]}`);

/** The facts that carry a value. */
const patterns: [RegExp, (...values: string[]) => string][] = [
  [/^Draft PR #\d+$/, () => 'PR en brouillon'],
  [/^Order (.+) says when it may ship$/, (order) => `Pas encore à fusionner, l’ordre ${order} suit son cours`],
  [/^Failed: (.+)$/s, (why) => `En échec · ${why}`],
  [/^Cleanup failed: (.+)$/s, (why) => `Nettoyage en échec · ${why}`],
  [/^Saved work: (.+)$/s, (why) => `Travail gardé · ${why}`],
  [/^Checks failed: (.+)$/s, (names) => `CI en échec · ${names}`],
  [/^Limited until (\d\d:\d\d)$/, (time) => `Quota atteint jusqu’à ${time}`],
  [/^Limited until (\d+) (\w{3})\w*, (.+)$/, (day, month, time) => {
    const at = 'JanFebMarAprMayJunJulAugSepOctNovDec'.indexOf(month) / 3;
    return `Quota atteint jusqu’au ${day === '1' ? '1er' : day} ${months[at] ?? month}, ${time}`;
  }],
  [/^(\d+) threads failed or stopped$/, (count) => `${count} fils en échec ou arrêtés`],
  [/^(\d+) threads$/, (count) => `${count} fils`],
  [/^(\d+) PRs$/, (count) => `${count} PR`],
  [/^(\d+) stalled$/, (count) => `${count} sans activité`],
  [/^stalled (\d+) min$/, (count) => `sans activité depuis ${count} min`],
  [/^(\d+) open review threads?$/, (count) => `${count} ${count === '1' ? 'fil de relecture ouvert' : 'fils de relecture ouverts'}`],
  [/^Running (.+)$/, (age) => `En cours depuis ${span(age)}`],
  [/^Done in (.+)$/, (age) => `Travail terminé en ${span(age)}`],
  [/^Interrupted after (.+)$/, (age) => `Interruption après ${span(age)}`],
  [/^Failed \((.+)\) after (.+)$/, (outcome, age) => `En échec (${outcome}) après ${span(age)}`],
];

function said(part: string) {
  const known = words.get(part);
  if (known) return known;
  for (const [pattern, french] of patterns) {
    const match = pattern.exec(part);
    if (match) return french(...match.slice(1));
  }
  return part;
}

/** What the daemon adds after a fact: its signals, then the note of the agent, which never replaces the fact. */
const signals = / · (?:last tool|wake pending:|note:|checks|review) .*$/s;

/** A fact of the daemon in French. One that this app does not know yet stays as it is. */
export const statusText = (fact: string) => fact.replace(signals, '').split(' · ').map(said).join(' · ');

/** The state of a PR, with its hour once GitHub no longer answers. */
export function pullState(fact: string, board: Snapshot): string {
  const [state, ...rest] = statusText(fact).split(' · ');
  return [state + lateHour(board), ...rest].join(' · ');
}

/** How long an agent has given no sign. The daemon calls it stalled after ten minutes. */
export function silence(activity: Member['activity'], at: string): string {
  const minutes = Math.floor((Date.parse(at) - Date.parse(activity?.at ?? '')) / 60_000);
  if (!(minutes >= 0)) return 'Sans activité récente';
  return `Sans activité depuis ${minutes < 60 ? `${minutes} min` : `${Math.floor(minutes / 60)} h`}`;
}

/** Whether a question of this agent waits for the owner. An older daemon only names the asker of each question. */
const asksOwner = ({ base, state, project, slug, remote }: Member, board: Snapshot) =>
  !remote &&
  (base === 'Answer question' ||
    // A new agent can take the name of one that has finished.
    (state !== 'resolved' && board.needsYou.questions.items.some(({ asker }) => asker === `${project}/${slug}`)));

interface MemberState {
  /** `waiting` is for the owner alone: an agent whose question the Chief decides goes on. */
  kind: 'waiting' | 'done' | 'failed' | 'silent' | 'going';
  text: string;
}

/**
 * The state of a member, for every sentence and every list: its present fact, never its note. The first rule
 * that matches decides. `terminal` is what a finer reading says of a fact about the terminal alone.
 */
export function memberState(member: Member, board: Snapshot, terminal?: string): MemberState {
  // An older daemon only sends the fact with its signals.
  const whole = member.base ?? member.fact.replace(signals, '').replace(/ · stalled \d+ min$/, '');
  const fact = whole.replace(/^#\d+ · /, '');
  const pane = member.pane?.state;
  const listed = listedPull(memberPull(member), board);

  if (asksOwner(member, board)) return { kind: 'waiting', text: statusText('Answer question') };
  if (pane === 'blocked') return { kind: 'waiting', text: terminal ?? statusText('Pane blocked') };
  // Once finished it no longer moves, so the hour of a late reading says nothing.
  if (member.state === 'resolved') return { kind: 'done', text: statusText(fact) };
  // The order is the rule of docs/desktop.md, « Observed agents »: a merged PR ends the work before a failure is
  // looked for. The work is in the branch, so an agent that fails after the merge stays done, on purpose.
  if (member.pr?.state === 'MERGED')
    return { kind: 'done', text: statusText(fact === 'Finishing after merge' ? fact : 'Merged') };
  if (member.state === 'failed') return { kind: 'failed', text: statusText(fact) };
  // The daemon adds red checks at the end of a fact that tells something else. Nothing follows them: one word of the PR
  // gives its checks or its review, never both (`add_signals` in `daemon/board.rs`), and a note stands before. The
  // words of the note are the agent's own: they tell no check.
  const signalled = member.note ? member.fact.split(` · note: ${member.note}`).join('') : member.fact;
  if (fact === 'Checks failed' || signalled.endsWith(' · checks failed'))
    return { kind: 'failed', text: pullState('Checks failed', board) };
  if (listed?.row.fact.startsWith('Conflicts with base'))
    return { kind: 'failed', text: 'PR en conflit' + lateHour(board) };
  if (member.activity?.stalled) return { kind: 'silent', text: silence(member.activity, board.at) };
  // The daemon waits for a review even when the branch asks for none. The GitHub overview then has the PR to merge.
  if (fact === 'Ready to merge' || (fact === 'Awaiting review' && listed?.group === 'merge'))
    return { kind: pane === 'working' ? 'going' : 'done', text: pullState('Ready to merge', board) };
  if (terminal && terminals.has(fact)) return { kind: 'going', text: terminal };
  // A PR gives its number to the fact.
  const pull = fact !== whole || fact.startsWith('Draft PR ');
  return { kind: 'going', text: pull ? pullState(fact, board) : statusText(fact) };
}

const ranks: MemberState['kind'][] = ['waiting', 'failed', 'silent', 'going', 'done'];

/** What to say of several agents on one thing: the state that needs the owner first. One that is over hides no other. */
export const foremost = (members: Member[], board: Snapshot): MemberState | undefined =>
  members.map((member) => memberState(member, board)).sort((a, b) => ranks.indexOf(a.kind) - ranks.indexOf(b.kind))[0];
