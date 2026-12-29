export type Skill = { name: string; description: string };
export type Skills = Record<string, Skill[]>;
/** What a line of the list does: a skill writes its name, a command acts. */
export type Offer = { name: string; says: string; run?: () => void };

/** The name being written at the caret: from its slash, alone at the start or after a space. */
export function naming(text: string, caret: number) {
  if (/^\S/.test(text.slice(caret))) return;
  const found = /(?:^|\s)\/([\w-]*)$/.exec(text.slice(0, caret));
  return found ? { from: caret - found[1].length - 1, query: found[1].toLowerCase() } : undefined;
}

/** The names that hold what is written: those that start with it, then those with a word that does, then the rest. */
export function offered(offers: Offer[], query: string) {
  const rank = ({ name }: Offer) => {
    const low = name.toLowerCase();
    if (low.startsWith(query)) return 0;
    if (low.includes('-' + query)) return 1;
    return low.includes(query) ? 2 : 3;
  };
  return offers
    .map((offer) => ({ offer, rank: rank(offer) }))
    .filter(({ rank }) => rank < 3)
    .sort((a, b) => a.rank - b.rank)
    .map(({ offer }) => offer);
}

/** How a session of this harness is asked for a skill. */
export const called = (harness: string | undefined, name: string) =>
  harness === 'codex' ? '$' + name : harness === 'pi' ? '/skill:' + name : '/' + name;

export function completed(text: string, from: number, caret: number, word: string) {
  const rest = text.slice(caret);
  const start = text.slice(0, from) + word + (/^\s/.test(rest) ? '' : ' ');
  return { text: start + rest, caret: start.length + (/^\s/.test(rest) ? 1 : 0) };
}
