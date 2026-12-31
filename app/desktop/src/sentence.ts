import { titleOf, type OrderRow } from './factory.ts';

const plain = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
/** What stands around a word. A sign that stays, inside it or before it, makes it another word. */
const around = /(^[«»“”"`()[\]{}*]+|[«»“”"`()[\]{}*.:!?…]+$)/;
/**
 * The words of a text. What separates two of them more than a space does stands between them: a sign, the end of a
 * line, or a path or an address, which names nothing. Written as code, a path has its spaces too.
 */
const wordsOf = (text: string) =>
  text
    .replace(/`[^`\n]*`|[^\s`]+/g, (part) => (/[/\\@]/.test(part) ? '/' : part))
    .replace(/['’,;\n]/g, ' $& ')
    .split(/[^\S\n]+/)
    .flatMap((word) => word.split(around));

/**
 * The projects that a sentence names, each by its own name, as a word. « site vitrine » is `site-vitrine`, and not
 * `site` too.
 */
export function projectsIn(sentence: string, projects: readonly string[]) {
  const text = plain(sentence);
  const words = wordsOf(text);
  const found = projects.flatMap((project) => {
    const name = plain(project);
    const parts = name.split(/[-_]/);
    if (!parts.every((part) => text.includes(part))) return [];
    return words.flatMap((word, at) => {
      if (word === name) return { project, at, size: 1 };
      return parts.length > 1 && parts.every((part, i) => words[at + i] === part) ? { project, at, size: parts.length } : [];
    });
  });
  const inLonger = (one: (typeof found)[number]) => found.some((two) => two.size > one.size && two.at <= one.at && one.at + one.size <= two.at + two.size);
  return projects.filter((project) => found.some((one) => one.project === project && !inLonger(one)));
}

/** The first letters of a word: they stay when it takes an ending. */
const root = (word: string) => plain(word).slice(0, 5);
/** What any request says, in French and in English. */
const common = new Set(
  (
    'avec dans pour sans sous vers chez mais donc quand comme alors ainsi plus moins tres trop bien tout tous toute cette leur leurs ' +
    'nous vous elle elles sont etre avoir fait faire doit doive peut peuve faut apres avant depui entre encor aussi deja meme chaqu quel ' +
    'quell dont lors autre plusi parce toujo jamai voir ajout corri repar chang modif mettr perme affic creer suppr retir enlev ameli ' +
    'with from that this when into have must shoul does only also then than them they there where which while make updat remov creat'
  ).split(' '),
);
/** What a request is about: its long words and its acronyms. The name of its project is said by all the others too. */
function topicsOf(title: string, project: string) {
  const own = new Set(project.split(/[-_]/).map(root));
  const words = title.split(/[^\p{L}\p{N}]+/u).filter((word) => word.length > 3 || /^\p{Lu}[\p{Lu}\p{N}]+$/u.test(word));
  return new Set(words.map(root).filter((word) => !own.has(word) && !common.has(word)));
}

/** How much of the shorter one is in both: from a half, when that is more than one word among others. */
function closeness(mine: Set<string>, theirs: Set<string>) {
  const shared = [...mine].filter((topic) => theirs.has(topic)).length;
  const share = shared / Math.min(mine.size, theirs.size);
  return share >= 0.5 && (shared > 1 || theirs.size === 1) ? share : 0;
}

/**
 * The order that a sentence is about: the `same` one, which another start would only make twice, else the closest one
 * that goes on. An order gives the first line of its request alone: more than a line is never the same for sure. Once
 * delivered it is the same under its own name only, as for the daemon.
 */
export function alikeOf(
  sentence: string,
  { project, slug }: { project?: string; slug: string },
  orders: readonly OrderRow[],
): { order: OrderRow; same: boolean } | undefined {
  const title = titleOf(sentence);
  if (!title) return;
  const going = orders.filter(({ closedAt }) => closedAt === null);
  const said = orders.filter((one) => one.title === title);
  const whole = title === sentence.trim().replace(/^[# ]+/, '');
  const twin = whole && said.find((one) =>
    one.closedAt === null
      ? !project || one.project === project
      : one.phase === 'delivered' && one.project === project && (one.asked ?? one.slug) === slug,
  );
  if (twin) return { order: twin, same: true };
  let closest: { order: OrderRow; share: number } | undefined;
  for (const order of going) {
    const here = !project || order.project === project;
    const share = order.title === title ? 1 : here ? closeness(topicsOf(title, order.project), topicsOf(order.title ?? '', order.project)) : 0;
    if (share > (closest?.share ?? 0)) closest = { order, share };
  }
  return closest && { order: closest.order, same: false };
}
