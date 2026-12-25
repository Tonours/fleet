import { missionTitle } from './activity.ts';
import { questionKey, type PresentedBoard, type Question, type VerificationItem } from './board.ts';
import type { Receipt } from './decisions';
import { questionAlone, watchdog } from './question.ts';
import type { ChatReference } from './writing';

/** One thing that waits for the owner: a decision, or a check. */
export interface Waiting {
  /** The same from one reading to the next. */
  key: string;
  /** The subject a sentence names. An effect without an agent has none. */
  name?: string;
  /** What it waits for, in one line. */
  line: string;
  question?: Question;
  check?: VerificationItem;
}

/** What a check asks, what the owner needs to know to settle it, and what they can write to the Chief. */
export function doubt({ kind, title }: VerificationItem): { asked: string; why: string; message: string } {
  switch (kind) {
    case 'unknown':
      return {
        asked: title,
        why: 'Fleet ne sait pas si cette action est allée au bout.',
        message: 'Vérifie si cette action est allée au bout, et dis-moi quoi faire.',
      };
    case 'proposal':
      return {
        asked: title,
        why: 'Cette action attend ton accord.',
        message: 'Explique-moi ce que cette action changerait, et ce que tu me conseilles.',
      };
    case 'blocked':
      return {
        asked: 'Cet agent est bloqué.',
        why: 'Pour savoir pourquoi, ouvre sa session.',
        message: 'Regarde ce qui bloque cet agent, et dis-moi quoi faire.',
      };
    case 'trust':
      return {
        asked: 'Claude Code ne fait pas encore confiance à ce dépôt.',
        why: 'La confiance se donne dans Claude Code.',
        message: 'Explique-moi ce que je dois vérifier avant de faire confiance à ce dépôt.',
      };
  }
}

/** The subject of a check. The board names a blocked agent and a repository by their title. */
export const subject = ({ kind, title, detail }: VerificationItem) =>
  kind === 'blocked' || kind === 'trust' ? title : detail;

/** All that waits, in the order the app asks it: decisions first, then checks. */
export function waitingList({ questionEntries, verifications }: Pick<PresentedBoard, 'questionEntries' | 'verifications'>): Waiting[] {
  return [
    ...questionEntries.map(({ key, question }) => {
      const { asker, text } = question;
      const alert = watchdog(text);
      return {
        key,
        name: alert ? missionTitle(alert.slug) : asker,
        line: alert?.title ?? questionAlone(text)?.question ?? text.trim().split('\n', 1)[0],
        question,
      };
    }),
    ...verifications.map((check, i) => {
      /** An older daemon gives no id: its words make the key, and the rank of those that read the same. */
      const words = ({ kind, title, detail }: VerificationItem) => JSON.stringify([kind, title, detail]);
      const same = verifications.slice(0, i).filter((other) => words(other) === words(check)).length;
      const key = check.id ? `${check.kind}:${check.id}` : `${words(check)}#${same}`;
      return { key, name: subject(check), line: doubt(check).asked, check };
    }),
  ];
}

/** A short mark of a key, without a space. */
const markOf = (key: string) =>
  [...key].reduce((mark, sign) => (Math.imul(mark, 31) + sign.codePointAt(0)!) >>> 0, 7).toString(36);

/**
 * What a message about it tells the Chief, and the owner above the field. The id of the daemon keeps two that
 * read the same apart. Two checks without one are the same subject, with one draft: nobody could tell them apart.
 */
export function about({ name, line, question, check }: Waiting): ChatReference {
  const words = `« ${line} »`;
  /** An older daemon gives no id: who asks, when, and the whole text make one, whatever its rank. */
  if (!check) return { label: words, canonical: `question:${question!.id || markOf(questionKey(question!))} ${words}` };
  const about = [...new Set([name, check.title])].filter(Boolean).join(', ');
  /** One word, whatever the name of a session. */
  const id = check.id ? ':' + encodeURI(check.id) : '';
  return { label: name || check.title, canonical: `check:${check.kind}${id} ${about}`, text: doubt(check).message };
}

/**
 * What a sentence can name: three subjects at most, each once. Else two, and how many requests are
 * left to say.
 */
export function named(list: Waiting[]) {
  const subjects = list.filter(({ name }, i) => !name || i === list.findIndex((other) => other.name === name));
  const whole = subjects.length === list.length && list.length <= 3;
  const shown = subjects.slice(0, whole ? 3 : 2);
  return { shown, others: list.length - shown.length };
}

const numbers =
  'zéro un deux trois quatre cinq six sept huit neuf dix onze douze treize quatorze quinze seize'.split(' ');
/** A number as a sentence says it, up to sixteen. */
export const inWords = (n: number) => numbers[n] ?? String(n);

const list = new Intl.ListFormat('fr');
export const capital = (text: string) => text[0].toUpperCase() + text.slice(1);
/** « une décision », « deux décisions »: for the nouns that take « une ». */
export const some = (n: number, noun: string) =>
  `${inWords(n)} ${noun}${n > 1 ? 's' : ''}`.replace(/^un\b/, 'une');

/** What waits, counted in one sentence, or nothing when nothing waits. */
export function counted(decisions: number, checks: number) {
  const waits = [decisions && some(decisions, 'décision'), checks && some(checks, 'vérification')];
  const said = list.format(waits.filter((part) => typeof part === 'string'));
  return said && `${capital(said)} ${decisions + checks > 1 ? 't’attendent' : 't’attend'}.`;
}

/** The same for a list. */
export function countOf(waiting: Waiting[]) {
  const decisions = waiting.filter((one) => one.question).length;
  return counted(decisions, waiting.length - decisions);
}

/** The same above the field, once the question has left the view: the one that waits alone has a name. */
export function reminder(waiting: Waiting[]) {
  const [{ name, question }] = waiting;
  return waiting.length === 1 && question && name ? `${name} attend ta réponse.` : countOf(waiting);
}

/**
 * What became of an answer, as far as the daemon knows, in one sentence per state. Under the question
 * its agent needs no name. Away from it, `byName` says who.
 */
export function handed(recipients: Receipt['recipients'], byName = false): string[] {
  const states = (['delivered', 'pending', 'unreachable'] as const).flatMap((state) => {
    const to = recipients
      .filter((r) => r.state === state)
      .map((r) => r.label ?? (state === 'delivered' ? 'un agent' : 'Un agent'));
    return to.length ? [{ state, to, several: to.length > 1 }] : [];
  });
  if (!states.length) return ['Ta réponse est enregistrée.'];
  if (states.length === 1 && !(byName && recipients.every((r) => r.label))) {
    const [{ state, several }] = states;
    if (state === 'delivered') return [several ? 'C’est transmis aux agents.' : 'C’est transmis à l’agent.'];
    if (state === 'pending')
      return [several ? 'Les agents auront ta réponse à leur réveil.' : 'L’agent aura ta réponse à son réveil.'];
    return [
      several
        ? 'Leurs agents ne sont plus joignables, ta réponse est gardée.'
        : 'Son agent n’est plus joignable, ta réponse est gardée.',
    ];
  }
  return states.map(({ state, to, several }) => {
    const names = list.format(to);
    if (state === 'delivered') return `C’est transmis à ${names}.`;
    if (state === 'pending')
      return `${names} ${several ? 'auront ta réponse à leur réveil' : 'aura ta réponse à son réveil'}.`;
    return `${names} ${several ? 'ne sont plus joignables' : 'n’est plus joignable'}, ta réponse est gardée.`;
  });
}
