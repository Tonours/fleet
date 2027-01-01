import { expect, type Locator, type Page } from '@playwright/test';
import type { Member } from '../src/desktop';
import type { ChangedFile, Check } from '../src/pull';
import { name, now, portal, search, type day } from './beside.ts';

type Day = Parameters<typeof day>[1];
type Request = { number: number; head: string; base?: string; files?: number };

const link = (number: number): Member['pr'] => ({
  number,
  state: 'OPEN',
  url: 'https://github.com/atelier/portail/pull/' + number,
});

/** A changed file, whose changes hold these words: one line less, two more. */
export const changed = (path: string, more: Partial<ChangedFile> = {}, words = path): ChangedFile => ({
  path,
  status: 'modified',
  partial: false,
  patch: `@@ -1,3 +1,4 @@ export function rates()\n const day = today();\n-old ${words}\n+new ${words}\n+more ${words}`,
  ...more,
});

/**
 * A file with changes to correct: a function, a line wider than any column, then a table higher than a window. `start` is
 * where the function begins, and `total` what the changes make of its total.
 */
export const table = ({ path = 'src/rates.ts', start = 6, total = 'sum(all)' } = {}) => {
  const days = Array.from({ length: 30 }, (_, i) => (i % 5 === 2 ? [`-  day${i}: rate(${i}),`, `+  day${i}: rate(${i}, day),`] : [`   day${i}: rate(${i}),`]));
  return changed(path, {
    patch: [
      `@@ -6,6 +${start},8 @@ import { rate } from './rate';`,
      ' export function rates(day: string) {',
      '   const [all, setAll] = useRates(day);',
      '-  const total = all.length;',
      `+  const total = ${total};`,
      '+  const next = { ...all, total };',
      '   if (!total) {',
      '     return null;',
      '   }',
      `+  // ${'Ce que la table montre pour ce jour, avec son total. '.repeat(4)}`,
      `@@ -40,30 +${start + 36},30 @@ const table = {`,
      ...days.flat(),
    ].join('\n'),
  });
};

/** As many files, whose changes hold these words. */
export const many = (count: number, words: string) =>
  Array.from({ length: count }, (_, i) => changed(`src/file-${i}.ts`, {}, words));

/** Eight checks. The named ones failed, and each has its page. */
export const checks = (...red: string[]): Check[] => [
  ...Array.from({ length: 8 - red.length }, (_, i) => ({ name: 'vert ' + i, status: 'SUCCESS', url: null })),
  ...red.map((name) => ({ name, status: 'FAILURE', url: 'https://ci.example.test/' + encodeURIComponent(name) })),
];

/** A day where two agents, Iris and Nora, each have an open PR of the owner. A flow changes these PRs in place. */
export function pulls({ subjects, adjust, prepare, ...today }: Day = { subjects: [portal, search] }, of = portal.id) {
  const pull = (number: number, title: string, fact: string, head: string) => ({
    ...{ number, title, fact, head: head.repeat(40) },
    base: 'c'.repeat(40),
    baseBranch: 'main',
    updatedAt: new Date(now).toISOString(),
    checks: checks(),
    files: [changed('src/rates.ts'), changed(`src/${number}.ts`), changed('ci.yml')],
  });
  const first = pull(241, 'fix(prix): attendre la page avant de lire les prix', 'Checks failed: prix', '1');
  const second = pull(240, 'Ajouter des filtres à la recherche', 'Draft', '2');
  first.checks = checks('prix');

  const calls: { number: number; part: string }[] = [];
  const state: {
    /** GitHub no longer answers since 08:10. */
    late?: boolean;
    /** What GitHub answers to one part, or how long it takes before its usual answer. */
    answer?: (part: string) => unknown;
    /** How many minutes went by since the window opened. */
    minutes?: number;
    /** When GitHub was read. */
    at?: number;
    snapshots: number;
  } = { snapshots: 0 };
  /** What was read, in order, without the number of the PR. */
  const parts = (number = first.number) => calls.filter((call) => call.number === number).map(({ part }) => part);

  async function personal({ number, head, base, files }: Request) {
    const part = files ? 'files ' + files : 'detail';
    calls.push({ number, part });
    const special = await state.answer?.(part);
    if (special) return special;
    const pull = number === first.number ? first : second;
    if (pull.head !== head || (base && base !== pull.base)) return { version: 1, state: 'changed' };
    const page = { version: 1, state: 'ok', at: new Date(state.at ?? Date.now()).toISOString(), head, base: pull.base };
    if (files) return { ...page, files: pull.files.slice((files - 1) * 20, files * 20) };
    return {
      ...page,
      detail: {
        ...{ author: 'Alice', branch: 'fix', baseBranch: pull.baseBranch, body: '', changed: pull.files.length },
        checks: { partial: false, summary: null, items: pull.checks },
        comments: { partial: false, items: [] },
        ...{ threads: [], partial: false },
      },
    };
  }

  return {
    ...today,
    ...{ first, second, calls, parts, state, personal },
    subjects: subjects.map((one) => ({
      ...one,
      pr: { [of]: link(first.number), [search.id]: link(second.number) }[one.id] ?? one.pr,
    })),
    adjust(board: Parameters<NonNullable<Day['adjust']>>[0]) {
      board.desktop.personalDetail = true;
      adjust?.(board);
      board.at = new Date(Date.parse(board.at) + 1000 * state.snapshots++ + 60_000 * (state.minutes ?? 0)).toISOString();
      if (state.late) board.sources[0] = { name: 'GitHub', readAt: board.sources[0].readAt, stale: true };
      board.prs!.groups = [
        {
          key: 'blocked',
          items: [first, second].map(({ number, title, fact, head, updatedAt }) => ({
            ...{ repo: 'atelier/portail', number, title, fact, head, updatedAt },
            forYou: true,
          })),
        },
      ];
    },
    prepare(chat: Parameters<NonNullable<Day['prepare']>>[0]) {
      const { handle } = chat;
      chat.handle = (q) => (q.personal ? personal(q.personal) : handle(q)) as ReturnType<typeof handle>;
      prepare?.(chat);
    },
  };
}

/** The lines of a file that is unfolded there. */
export const codeIn = (where: Locator, path = 'src/rates.ts') => where.getByRole('group', { name: 'Changements de ' + path });
/** One of them by its number after the change, or by the one it had before when the change took it away. */
export const lineIn = (code: Locator, number: number, taken = false) =>
  code
    .locator(`[data-part=code-line]${taken ? '[data-sign="-"]' : ':not([data-sign="-"])'}`)
    .filter({ has: code.page().locator(`[data-part=number] > :nth-child(${taken ? 1 : 2})`).getByText(String(number), { exact: true }) });

/** The page of this agent, by its name. */
export async function opens(page: Page, agent: string) {
  await page.getByRole('button', { name: 'Chercher' }).waitFor();
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText(agent);
}
