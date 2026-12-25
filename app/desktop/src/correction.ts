import type { ObservedAgent } from './agents';
import type { Reading } from './desktop';
import type { DecidedItem } from './dialogue';
import { inOneLine, questionAlone } from './question.ts';
import type { ChatReference } from './writing';

/** Why the Chief has a message about an agent that works no more. */
export const agentFinished = 'Son agent a fini.';

/**
 * The owner takes back a decision that was made for them. The agent that asked hears it while it can be written
 * to, else the Chief does. The first words are written, the owner goes on.
 */
export function takeBack(
  { id, thread, question, answer }: DecidedItem,
  agents: readonly ObservedAgent[],
  { agentDialogue, agentSend }: Reading['desktop'],
): { agent?: ObservedAgent; reference: ChatReference } {
  const asked = `« ${inOneLine(questionAlone(question)?.question ?? question)} »`;
  const reference = {
    label: asked,
    canonical: `question:${id} ${asked}, répondu pour moi : « ${inOneLine(answer)} »`,
    text: 'Finalement, ',
  };
  const agent = agents.find((one) => one.thread?.member === thread);
  if (agent?.finished) return { reference: { ...reference, note: agentFinished } };
  if (agent?.exactRef?.privateRoot && agentDialogue && agentSend) return { agent, reference };
  return { reference: { ...reference, note: 'Son agent n’est plus joignable.' } };
}
