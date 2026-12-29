import type { ObservedAgent } from './agents';
import type { Reading } from './desktop';
import type { DecidedItem } from './dialogue';
import { inOneLine, questionAlone } from './question.ts';
import type { ChatReference } from './writing';

/** Why the Chief has a message about an agent that works no more. */
export const agentFinished = 'Son agent a fini.';

/** What the owner reads of a question: what it asks, else its start. */
const asked = (question: string) => `« ${inOneLine(questionAlone(question)?.question ?? question)} »`;
const answered = (answer: string) => `, répondu pour moi : « ${answer} »`;

/**
 * The owner takes back a decision that was made for them. The agent that asked hears it while it can be written
 * to, else the Chief does: they get the question and its answer whole. The first words are written, the owner
 * goes on.
 */
export function takeBack(
  { id, thread, asker, question, answer }: DecidedItem,
  agents: readonly ObservedAgent[],
  { agentDialogue, agentSend }: Reading['desktop'],
  origin?: Reading,
): { agent?: ObservedAgent; reference: ChatReference } {
  const reference = {
    label: asked(question),
    /** One word for the id, whatever characters a question id holds. */
    canonical: `question:${encodeURI(id)} « ${inOneLine(question, Infinity)} »${answered(inOneLine(answer, Infinity))}`,
    text: 'Finalement, ',
    unfinished: true,
  };
  let matching = thread ? agents.filter((one) => one.thread?.member === thread) : [];
  if (thread && origin) {
    const originMembers = origin.desktop.missions.flatMap((mission) =>
      mission.members
        .filter((member) => member.id === thread)
        .map((member) => ({
          missionId: mission.id,
          memberId: member.id,
          generation: member.generation,
          project: member.project,
          slug: member.slug,
        })),
    );
    const narrowed =
      originMembers.length > 1 && asker
        ? originMembers.filter((m) => m.slug === asker || `${m.project}/${m.slug}` === asker)
        : originMembers;
    if (narrowed.length > 1) return { reference: { ...reference, note: 'Son agent n’est pas joignable d’ici.' } };
    if (narrowed.length === 0) return { reference: { ...reference, note: 'Son agent n’est plus joignable.' } };
    const [orig] = narrowed;
    matching = matching.filter((one) =>
      one.exactRef
        ? one.exactRef.missionId === orig.missionId &&
          one.exactRef.memberId === orig.memberId &&
          one.exactRef.generation === orig.generation
        : one.thread?.mission === orig.missionId && one.thread.member === orig.memberId,
    );
  }
  if (matching.length > 1) return { reference: { ...reference, note: 'Son agent n’est pas joignable d’ici.' } };
  const agent = matching[0];
  if (agent?.finished) return { reference: { ...reference, note: agentFinished } };
  if (agent?.hears && agent.exactRef?.privateRoot && agentDialogue && agentSend) return { agent, reference };
  return { reference: { ...reference, note: agent ? 'Son agent n’est pas joignable d’ici.' : 'Son agent n’est plus joignable.' } };
}

/**
 * The same for the owner, once it has left: the question is told as over the field, and its answer is cut too. The end
 * of either can have given way to the words of the owner.
 */
export const inShort = (subject: string) =>
  subject.replace(
    /^« (?:(.*?) », répondu pour moi : « (.*?)(?: »)?|(.*…))$/,
    (_, question: string, answer: string, cut?: string) => (cut ? asked(cut) : asked(question) + answered(inOneLine(answer))),
  );

/** The first words of a reference are for who gets the message: what the owner reads comes after them. */
export const sentSubject = (reference: string) =>
  inShort(reference.replace(/^(?:question|check|thread|order):\S+ /, '').replace(/^(?:pr|review):/, 'la PR '));
