import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { every, news, subjects } from './beside';
import { personal } from './personal';
import { afterWorkspaceResize, choose, dot, menu, open, plus, poll, seedMessages, source, stopped } from './rig';

// Scroll bars that take room, as macOS draws them beside a mouse. The runner hides them otherwise.
test.use({
  timezoneId: 'Europe/Paris',
  launchOptions: { executablePath: process.env.CHROMIUM_PATH, ignoreDefaultArgs: ['--hide-scrollbars'] },
});

/** 08:12 in Paris: the made-up board has read GitHub at 08:10. */
const now = Date.parse('2026-07-16T06:12:00Z');
const field = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const tab = (page: Page, name: string) =>
  page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name, exact: true });
const agent = (page: Page) => page.getByRole('complementary', { name: 'Discussion · Iris' });
/** A space is whole once it draws what it reads on its own, after the board: a decision, a pull request. The reviews come with the board. */
function whole(page: Page, space: string) {
  const last: Record<string, Locator> = {
    Fleet: page.locator('[data-part=ask-decision]').getByRole('button', { name: 'Continuer' }),
    'Mes PR': page.getByRole('button', { name: 'Actualiser le détail' }),
    Reviews: page.getByRole('region', { name: 'Reviews', exact: true }),
  };
  return expect(last[space], space).toBeVisible();
}

/** Two agents that the app can open and write to: Oscar, who asks the question, and Iris. */
function agents(board: Reading) {
  Object.assign(board.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
  for (const [i, agent] of [
    [0, 'Oscar'],
    [2, 'Iris'],
  ] as const)
    Object.assign(board.desktop.missions[i].members[0], {
      generation: String(i).repeat(64),
      privateRoot: 'parent',
      pane: { agent, state: 'working', harness: 'Codex' },
    });
}

/** Opens Iris from the search, at any width. */
async function inspect(page: Page) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Iris');
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(agent(page).getByRole('heading', { level: 2 })).toBeFocused();
}

/** The edges of what is drawn for a selector, as left, top, right and bottom. */
const edges = (page: Page, selector: string) =>
  page.evaluate(
    (selector) =>
      [...document.querySelectorAll(selector)]
        .filter((el) => el.getClientRects().length && el.checkVisibility({ visibilityProperty: true }))
        .map((el) => {
          const { left, top, right, bottom } = el.getBoundingClientRect();
          return [left, top, right, bottom].map(Math.round);
        }),
    selector,
  );

/** The bar, the columns, their heads and what starts them, the fields and the text over the first one. */
const frame = async (page: Page) => ({
  bar: await edges(page, 'header:has(nav)'),
  columns: await edges(page, '[data-part=split] > :not([data-part=edge]), #side-pane > aside'),
  heads: await edges(page, '[data-part=split] [data-part=head]'),
  starts: (await edges(page, '[data-part=split] [data-part=head] > :first-child')).map(([left]) => left),
  text: (await edges(page, 'main [data-part=transcript]')).map(([left, , right]) => [left, right]),
  fields: await edges(page, '[data-part=split] .composer-box'),
});

for (const [width, height] of [
  [1280, 820],
  [1512, 944],
  [2560, 1440],
])
  test(`Nothing moves at ${width} px, with nothing open, an agent, its details, a list or a long conversation`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    let bare = true;
    const rig = await open(
      page,
      (board) => {
        agents(board);
        if (!bare) return;
        board.needsYou.questions.items = [];
        board.desktop.missions = [];
        board.desktop.agents = [];
      },
      true,
      true,
      { prepare: ({ state }) => Object.assign(state, { moved: news([]), decided: { proposals: 0, items: [] } }) },
    );
    await expect(field(page)).toBeEditable();
    const [root, parts] = width < 2200 ? [16, 5 + 6] : [18, 5 + 6 + 4];
    const inset = Math.min(3 * root, Math.max(1.5 * root, width * 0.032));
    const sides = [5, 11, 15].map((part) => (width * part) / parts).filter((side) => side <= width);
    const near = (found: number[], wanted: number[]) =>
      found.forEach((value, i) => expect(Math.abs(value - wanted[i]), `${found} for ${wanted}`).toBeLessThanOrEqual(1));
    // Nothing waits and nobody works: each column is there all the same, down to the bottom.
    const { fields, ...rest } = await frame(page);
    near(rest.bar[0], [0, 0, width, 3 * root]);
    for (const found of [rest.columns, rest.heads, rest.starts]) expect(found).toHaveLength(sides.length);
    sides.forEach((side, i) => {
      const left = i && sides[i - 1];
      near(rest.columns[i], [left, 3 * root, side, height]);
      near([rest.heads[i][1], rest.heads[i][3]], [3 * root, 6.5 * root]);
      // The second and the third column start with the line between two of them.
      near([rest.starts[i]], [left + Math.min(i, 1) + inset]);
    });
    near([fields[0][0], fields[0][3]], [inset, height - 1.5 * root]);
    expect(fields).toHaveLength(1);
    expect(rest.text[0]).toEqual([fields[0][0], fields[0][2]]);

    bare = false;
    await rig.refresh();
    await expect(page.locator('[data-part=ask-decision]')).toBeVisible();
    await expect(page.locator('.composer-box')).toHaveCount(2);
    const both = (await frame(page)).fields;
    const still = async (what: string) => expect(await frame(page), what).toEqual({ ...rest, fields: both });
    await still('a question and agents');
    expect(both[0]).toEqual(fields[0]);
    // Both fields stand on one line.
    near([both[1][0], both[1][3]], [sides[0] + 1 + inset, both[0][3]]);

    await every(page);
    expect(await frame(page), 'the whole list').toEqual({ ...rest, fields: both.slice(0, sides.length - 1) });
    await page.keyboard.press('Escape');
    // Moved news is seeded above, so the third column holds MovedColumn (spare is false), not the resident subject list.
    await expect(subjects(page)).toHaveCount(0);

    await inspect(page);
    await still('an agent');
    await page.keyboard.press('Enter');
    await expect(agent(page).getByRole('textbox')).toBeFocused();
    await still('its field alive');
    await agent(page).getByRole('button', { name: 'Détails' }).click();
    await expect(page.getByRole('dialog', { name: 'État et liens' })).toBeVisible();
    await still('its details');
    await page.keyboard.press('Escape');

    seedMessages(rig.chat, 24);
    await rig.refresh();
    await expect(page.getByText('Tour 23')).toBeVisible();
    await still('a long conversation');
    for (const part of [0, 0.5, 1]) {
      await page.getByRole('main').evaluate((el, part) => (el.scrollTop = part * el.scrollHeight), part);
      await still(`scrolled to ${part}`);
    }

    await agent(page).getByRole('heading', { level: 2 }).focus();
    await page.keyboard.press('Escape');
    await expect(agent(page)).toHaveCount(0);
    await still('nothing open');
  });

/** Words that a box or the window hides sideways. A name cut short keeps the whole of it in its title. */
const cut = (page: Page) =>
  page.evaluate(() => {
    const found = new Set<string>();
    const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    const range = document.createRange();
    while (texts.nextNode()) {
      const node = texts.currentNode;
      const around = node.parentElement!;
      if (!node.textContent!.trim() || !around.checkVisibility({ visibilityProperty: true }) || around.closest('.sr-only, option')) continue;
      range.selectNodeContents(node);
      const words = [...range.getClientRects()];
      let clip: Element | null = around;
      while (clip && getComputedStyle(clip).overflowX === 'visible') clip = clip.parentElement;
      const edge = clip?.getBoundingClientRect() ?? { left: 0, right: innerWidth };
      if (words.some((word) => word.right > edge.right + 1 || word.left < edge.left - 1) && !around.closest('[title]'))
        found.add(around.textContent!.slice(0, 60));
    }
    return [...found];
  });

for (const width of [600, 1280, 1512, 2560])
  test(`No row is cut at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const long = 'atelier/gestion-des-acces-partages';
    await open(
      page,
      (board) => {
        personal(board);
        agents(board);
        Object.assign(board.desktop.missions[1].members[0], {
          pane: { agent: 'Un agent au nom qui prend toute la place de sa ligne', state: 'working', harness: 'Codex' },
          project: long,
        });
        const [pull] = board.prs!.groups![0].items;
        Object.assign(pull, { repo: long, title: 'Affiner les droits de chaque rôle, avec un titre qui prend plusieurs lignes dans la liste' });
        board.prs!.requests!.push({ repo: long, number: 7, title: 'Relire les droits de chaque rôle, avec un titre qui prend plusieurs lignes' });
      },
      true,
      true,
    );
    await whole(page, 'Fleet');
    expect(await cut(page), 'Fleet').toEqual([]);
    const lines = await page.getByRole('separator', { name: /^Largeur/ }).all();
    expect(lines).toHaveLength(width < 1200 ? 0 : width < 2200 ? 1 : 2);
    for (const line of lines) {
      for (const to of [0, width]) {
        await line.hover();
        await page.mouse.down();
        await page.mouse.move(to, 400);
        expect(await cut(page), `Fleet, a line at ${to}`).toEqual([]);
        await page.mouse.up();
      }
      await line.dblclick();
    }
    for (const [key, space] of [['p', 'Mes PR'], ['3', 'Reviews']]) {
      await page.keyboard.press(key);
      await expect(tab(page, space)).toHaveAttribute('aria-current', 'page');
      await whole(page, space);
      expect(await cut(page), space).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), space).toBe(0);
      // The narrowest list, 292 px, less two insets of 24 px, its line and its scroll bar: a wider inset takes nothing more.
      const rows = await page.locator('.desk-row:visible').evaluateAll((rows) =>
        rows.map((row) => row.clientWidth - 2 * parseFloat(getComputedStyle(row).paddingLeft)),
      );
      expect(Math.min(...rows), space).toBeGreaterThanOrEqual(232);
    }
  });

/** What the bar, its menu, the line under it and the line above the field say of one reading. */
interface State {
  board?: (board: Reading) => void;
  /** The next readings fail this way. */
  failure?: string;
  /** After the name of the source, for a screen reader. */
  says: string;
  /** Beside « Actualiser ». */
  detail: string;
  /** A dot beside the name. */
  dot: boolean;
  /** Under the bar, in every space. */
  late?: string;
  /** Above the field, before the kept draft. In a space without a field, under the bar. */
  stop?: string;
}
const cutShort = (board: Reading) => {
  board.needsYou.questions.more = 3;
};
const github = (board: Reading, readAt: string | null = board.sources[0].readAt!) => {
  board.sources[0] = { name: 'GitHub', readAt, stale: true };
};
const states: Record<string, State> = {
  'up to date': { says: 'tout est à jour', detail: 'à jour', dot: false },
  'with a late GitHub': {
    board: (board) => github(board),
    says: 'GitHub ne répond plus depuis 08:10',
    detail: 'GitHub : 08:10',
    dot: true,
    late: 'GitHub ne répond plus depuis 08:10. L’état des PR peut dater.',
  },
  'with a GitHub that never answered': {
    board: (board) => github(board, null),
    says: 'GitHub n’a pas encore répondu',
    detail: 'GitHub : aucune lecture',
    dot: true,
    late: 'GitHub n’a pas encore répondu.',
  },
  'with two late sources': {
    board: (board) => {
      github(board);
      board.sources.push({ name: 'Linear', readAt: new Date(now - 7 * 60_000).toISOString(), stale: true });
    },
    says: 'GitHub ne répond plus depuis 08:10, Linear ne répond plus depuis 08:05',
    detail: '2 sources en retard',
    dot: true,
    late: 'GitHub ne répond plus depuis 08:10. L’état des PR peut dater. Linear ne répond plus depuis 08:05. Les tickets peuvent dater.',
  },
  'cut short': {
    board: cutShort,
    says: 'relevé partiel',
    detail: 'relevé partiel',
    dot: true,
  },
  paused: {
    board: (board) => {
      board.paused = true;
    },
    says: 'en pause',
    detail: 'en pause',
    dot: false,
    stop: 'Fleet est en pause, rien ne part.',
  },
  'paused and cut short': {
    board: (board) => {
      board.paused = true;
      cutShort(board);
    },
    says: 'en pause, relevé partiel',
    detail: 'en pause, relevé partiel',
    dot: true,
    stop: 'Fleet est en pause, rien ne part.',
  },
  'paused with a late GitHub': {
    board: (board) => {
      board.paused = true;
      github(board);
    },
    says: 'en pause, GitHub ne répond plus depuis 08:10',
    detail: 'en pause, GitHub : 08:10',
    dot: true,
    late: 'GitHub ne répond plus depuis 08:10. L’état des PR peut dater.',
    stop: 'Fleet est en pause, rien ne part.',
  },
  offline: {
    failure: 'offline',
    says: 'hors connexion depuis 08:12',
    detail: 'relevé de 08:12',
    dot: true,
    stop: 'Hors connexion depuis 08:12.',
  },
  'offline after a reading cut short': {
    board: cutShort,
    failure: 'offline',
    says: 'hors connexion depuis 08:12, relevé partiel',
    detail: 'relevé de 08:12, relevé partiel',
    dot: true,
    stop: 'Hors connexion depuis 08:12.',
  },
  'too slow to answer': {
    failure: 'timeout',
    says: 'Fleet ne répond pas depuis 08:12',
    detail: 'relevé de 08:12',
    dot: true,
    stop: 'Fleet ne répond pas depuis 08:12.',
  },
  unavailable: {
    failure: 'unavailable',
    says: 'relevé indisponible depuis 08:12',
    detail: 'relevé de 08:12',
    dot: true,
    stop: 'Relevé indisponible depuis 08:12.',
  },
  'too large': {
    failure: 'tooLarge',
    says: 'relevé trop volumineux depuis 08:12',
    detail: 'relevé de 08:12',
    dot: true,
    stop: 'Relevé trop volumineux depuis 08:12.',
  },
  unreadable: {
    failure: 'invalid',
    says: 'réponse de Fleet illisible depuis 08:12',
    detail: 'relevé de 08:12',
    dot: true,
    stop: 'Réponse de Fleet illisible depuis 08:12.',
  },
};

for (const [name, state] of Object.entries(states))
  test(`A source ${name} says so in words, once, and keeps the draft`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let last!: Reading;
    const rig = await open(page, (board) => {
      state.board?.(board);
      last = board;
    }, true, true, { now });
    await field(page).fill('Un brouillon');
    if (state.failure) {
      rig.options.failure = state.failure;
      await poll(page);
    }
    await expect(field(page)).toHaveValue('Un brouillon');
    await expect(source(page)).toHaveAccessibleName('Source Fleet : Ce poste, ' + state.says);
    await expect(source(page).locator('[data-part=late-dot]')).toHaveCount(state.dot ? 1 : 0);
    const late = page.locator('[data-part=late]');
    for (const space of ['Mes PR', 'Reviews', 'Fleet']) {
      await tab(page, space).click();
      await expect(late, space).toHaveText(state.late ?? '');
      // A list has no field: the line stands under the bar, over all its columns.
      const kept = space === 'Fleet' ? ' Ton brouillon est gardé.' : '';
      await expect(stopped(page).getByRole('status'), space).toHaveText(state.stop ? [state.stop + kept] : []);
      const [[, top]] = await edges(page, '[data-part=split] > :first-child');
      const lines = (state.late ? 1 : 0) + (state.stop && !kept ? 1 : 0);
      expect(top, space).toBe(48 + 41 * lines);
      // Reading again can help a source that failed. A pause ends elsewhere.
      await expect(stopped(page).getByRole('button', { name: 'Réessayer' }), space).toHaveCount(state.failure ? 1 : 0);
    }
    const items = await menu(page);
    await expect(items.getByRole('menuitem', { name: /^Actualiser/ })).toHaveText('Actualiser' + state.detail);
    await page.keyboard.press('Escape');
    if (state.failure) {
      // From a list too.
      if (state.failure === 'offline') await tab(page, 'Reviews').click();
      /** The app also reads again by itself, and the button leaves with the failure: no answer comes before the click. */
      const held = rig.holdRequest('snapshot');
      await stopped(page).getByRole('button', { name: 'Réessayer' }).click();
      await expect.poll(held.waiting).toBe(true);
      rig.options.failure = '';
      held.release(last);
      await expect(stopped(page)).toHaveCount(0);
      await expect(source(page)).toHaveAccessibleName('Source Fleet : Ce poste, ' + (state.board ? 'relevé partiel' : 'tout est à jour'));
      await tab(page, 'Fleet').click();
    }
    await expect(field(page)).toHaveValue('Un brouillon');
  });

test('A night offline is dated the same in the menu and above the field', { tag: '@flow' }, async ({ page }) => {
  // 23:58 in Paris.
  const evening = Date.parse('2026-07-16T21:58:00Z');
  await page.clock.install({ time: evening });
  const rig = await open(page, undefined, true, true, { now: evening });
  rig.options.failure = 'offline';
  await poll(page);
  await expect(stopped(page).getByRole('status')).toHaveText('Hors connexion depuis 23:58.');
  await expect(source(page)).toHaveAccessibleName('Source Fleet : Ce poste, hors connexion depuis 23:58');
  await page.clock.fastForward('10:00');
  await poll(page);
  const said = stopped(page).getByRole('status');
  await expect(said).toHaveText(/^Hors connexion depuis (?!23:58\.)/);
  const [, since] = (await said.textContent())!.match(/^Hors connexion (depuis .+)\.$/)!;
  await expect(source(page)).toHaveAccessibleName('Source Fleet : Ce poste, hors connexion ' + since);
});

test('A conversation that is turned off stops the field, and says nothing over a list', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    board.desktop.dialogue = false;
  }, true, true);
  const said = stopped(page).filter({ visible: true });
  await expect(said).toHaveText('La conversation n’est pas activée sur ce poste.');
  for (const space of ['Mes PR', 'Reviews']) {
    await tab(page, space).click();
    await expect(said, space).toHaveCount(0);
    expect((await edges(page, 'main'))[0][1], space).toBe(48);
  }
});

test('A dot marks what is new for the owner in another space, source by source, and nothing after a failed read', { tag: '@flow' }, async ({ page }) => {
  let shape: (board: Reading) => void = () => {};
  const rig = await open(page, (board) => shape(board), true, true);
  const reread = async (next: (board: Reading) => void) => {
    shape = next;
    await rig.refresh();
  };
  const [mine, asked] = [dot(page, 'Mes PR'), dot(page, 'Reviews')];
  // Never visited: what is marked for the owner is new.
  await expect(mine).toBeVisible();
  await expect(asked).toBeVisible();
  await expect(tab(page, 'Mes PR')).toHaveAccessibleDescription('Du nouveau pour toi depuis ta dernière visite');
  await expect(tab(page, 'Reviews')).toHaveAccessibleDescription('Nouvelle demande de review depuis ta dernière visite');
  await tab(page, 'Mes PR').click();
  await expect(mine).toHaveCount(0);
  await tab(page, 'Fleet').click();
  await expect(mine).toHaveCount(0);
  await expect(tab(page, 'Mes PR')).toHaveAccessibleDescription('');
  await expect(asked).toBeVisible();

  const added = (board: Reading) => {
    const { items } = board.prs!.groups![0];
    items.push({ ...items[0], number: 99, title: 'Une PR de plus' });
  };
  await reread((board) => {
    added(board);
    board.prs!.groups![0].items.at(-1)!.forYou = false;
  });
  await expect(mine, 'not marked for the owner').toHaveCount(0);
  await reread(added);
  await expect(mine).toBeVisible();
  // A list that could not be read says nothing new, and its silence does not count as a visit.
  for (const failed of [
    (board: Reading) => github(board),
    (board: Reading) => Object.assign(board.prs!, { groups: null, requests: null }),
    (board: Reading) => (board.prs = null),
  ]) {
    await reread((board) => {
      added(board);
      failed(board);
    });
    await expect(mine).toHaveCount(0);
    await expect(asked).toHaveCount(0);
    await tab(page, 'Mes PR').click();
    await tab(page, 'Fleet').click();
  }
  await reread(added);
  await expect(mine).toBeVisible();
  rig.options.failure = 'offline';
  await poll(page);
  await expect(stopped(page)).toBeVisible();
  await expect(mine).toHaveCount(0);
  rig.options.failure = '';
  await rig.refresh();
  await expect(mine).toBeVisible();

  // The device keeps what was seen, for each source on its own.
  await tab(page, 'Mes PR').click();
  await tab(page, 'Fleet').click();
  await expect(mine).toHaveCount(0);
  await page.reload();
  await expect(asked).toBeVisible();
  await expect(mine).toHaveCount(0);
  await choose(page, 'macbook-work');
  await expect(source(page)).toHaveAccessibleName(/macbook-work, tout est à jour/);
  await expect(mine).toBeVisible();
});

test('The menu of the bar holds every subject, the sources and the tools, in one order', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare: (chat) => {
      for (const part of [chat.queue, chat.access, chat.blockages]) part.enabled = true;
    },
  });
  const lines = async () => {
    const items = await menu(page);
    const all = await items.locator('[role^=menuitem]').evaluateAll((rows) =>
      rows.map((row) => ({ says: row.textContent, checked: row.ariaChecked, height: row.getBoundingClientRect().height })),
    );
    await page.keyboard.press('Escape');
    await expect(items).toHaveCount(0);
    await expect(source(page)).toBeFocused();
    return all;
  };
  const desk = await lines();
  expect(desk.map((line) => line.says)).toEqual([
    'Tous les sujets',
    'Ce poste',
    'macbook-work',
    'Actualiserà jour',
    'Diagnostic',
    'Agents bloqués',
    'Accès par dépôt',
    'Raccourcis?',
  ]);
  expect(desk.map((line) => line.checked)).toEqual([null, 'true', 'false', null, null, null, null, null]);
  expect(desk.every((line) => line.height === 32)).toBe(true);
  // A phone has no key to learn, and a finger needs more room.
  await page.setViewportSize({ width: 390, height: 844 });
  const phone = await lines();
  expect(phone.map((line) => line.says)).toEqual(desk.slice(0, -1).map((line) => line.says));
  expect(phone.every((line) => line.height === 44)).toBe(true);
});

test('No line of the open menu moves when the tools of Fleet come or go', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const items = page.getByRole('menu').locator('[role^=menuitem]');
  const lines = () =>
    items.evaluateAll((rows) => rows.map((row) => [row.firstChild!.textContent, Math.round(row.getBoundingClientRect().top)]));
  const every = page.getByRole('menuitem', { name: 'Tous les sujets' });

  // A source that has not answered yet has no subject to list.
  const first = rig.holdRequest('snapshot');
  await choose(page, 'macbook-work');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect.poll(first.waiting).toBe(true);
  await menu(page);
  const early = await lines();
  expect(early.map(([name]) => name)).toEqual(['Ce poste', 'macbook-work', 'Actualiser', 'Diagnostic']);
  first.release('unavailable');
  await expect(page.getByRole('navigation', { name: 'Espaces' })).toBeVisible();
  expect(await lines()).toEqual(early);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);

  // Fleet refuses the next reading: nothing is left to list.
  await menu(page);
  const whole = await lines();
  expect(whole[0][0]).toBe('Tous les sujets');
  rig.options.failure = 'refused';
  await poll(page);
  await expect(page.getByRole('heading', { name: 'Accès refusé par Fleet' })).toBeVisible();
  await expect(every).toBeDisabled();
  expect(await lines()).toEqual(whole);
});

for (const [name, show, button] of [
  ['the bar', menu, source],
  ['the field', plus, (page: Page) => page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' })],
] as const)
  test(`The menu of ${name} gives the keyboard back to its button, and leaves it in a field that is clicked`, { tag: '@flow' }, async ({ page }) => {
    await open(page, agents, true, true);
    await inspect(page);
    const opened = async () => {
      await show(page);
      await expect(page.getByRole('menu')).toBeFocused();
    };
    await opened();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(button(page)).toBeFocused();

    const fields = [
      { alive: field(page) },
      { alive: agent(page).getByRole('textbox'), atRest: agent(page).getByRole('button', { name: /^Écrire à l’agent/ }) },
      // At rest, the field for the Chief has no menu.
      ...(show === menu ? [{ alive: field(page), atRest: page.getByRole('button', { name: /^Message à Fleet/ }) }] : []),
    ];
    for (const [i, { alive, atRest = alive }] of fields.entries()) {
      await opened();
      /** At its end: the menu of the field covers the start. */
      const { width, height } = (await atRest.boundingBox())!;
      await atRest.click({ position: { x: width - 8, y: height / 2 } });
      await expect(page.getByRole('menu')).toHaveCount(0);
      await expect(alive).toBeFocused();
      await page.keyboard.type('Mot ' + i);
      await expect(alive).toHaveValue(new RegExp(`Mot ${i}$`));
    }
  });

test('A menu opened from another one keeps the keyboard', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const attach = page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' });
  for (const [first, next] of [[source(page), attach], [attach, source(page)]]) {
    await first.click();
    await expect(page.getByRole('menu')).toBeFocused();
    await next.click();
    await expect(next).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByRole('menu')).toHaveCount(1);
    await expect(page.getByRole('menu')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem').or(page.getByRole('menuitemradio')).first()).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(next).toBeFocused();
  }
});

test('The search opens from a line of a menu that is off', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const lines = await plus(page);
  await expect(lines).toBeFocused();
  await page.keyboard.press('End');
  await expect(lines.getByRole('menuitem', { disabled: true })).toBeFocused();
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox')).toBeFocused();
});

test('The search finds what the menu holds', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  const reach = async (words: string, line: string) => {
    await page.keyboard.press('Control+k');
    await search.getByRole('searchbox').fill(words);
    await expect(search.getByRole('option')).toHaveText([line]);
    await page.keyboard.press('Enter');
    await expect(search).toHaveCount(0);
  };
  await field(page).focus();
  await reach('diagnostic', 'Diagnostic');
  await expect(page.getByRole('dialog', { name: 'Diagnostic' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(field(page)).toBeFocused();
  await reach('tous les sujets', 'Tous les sujets');
  await expect(subjects(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await reach('actualiser', 'Actualiserà jour');
  await expect(page.locator('header [aria-live]')).toHaveText('Relevé actualisé');
  await reach('macbook', 'macbook-workSource Fleet');
  await expect(source(page)).toHaveAccessibleName(/^Source Fleet : macbook-work/);
});

test('An agent opened from another space shows in Fleet, and Escape gives that space back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, (board) => {
    personal(board);
    agents(board);
  }, true, true);
  const row = page.getByRole('button', { name: /Navigation mobile/ });
  await tab(page, 'Mes PR').click();
  await row.focus();
  await inspect(page);
  await expect(tab(page, 'Fleet')).toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('Escape');
  await expect(agent(page)).toHaveCount(0);
  await expect(tab(page, 'Mes PR')).toHaveAttribute('aria-current', 'page');
  await expect(row).toBeFocused();

  // The owner changes space: the agent waits in Fleet with its draft, and leads back nowhere.
  await inspect(page);
  await page.keyboard.press('Enter');
  await agent(page).getByRole('textbox').fill('À relire');
  await tab(page, 'Reviews').click();
  await expect(agent(page)).toBeHidden();
  expect(await edges(page, '#side-pane > aside')).toEqual([]);
  await tab(page, 'Fleet').click();
  await expect(agent(page).getByRole('textbox')).toHaveValue('À relire');
  await agent(page).getByRole('textbox').press('Escape');
  await expect(agent(page).getByRole('heading', { level: 2 })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(agent(page)).toHaveCount(0);
  await expect(tab(page, 'Fleet')).toHaveAttribute('aria-current', 'page');
});

for (const [width, height] of [[1512, 944], [900, 720]])
  test(`One Escape closes what floats, and the space and the agent stay, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, agents, true, true);
    await tab(page, 'Mes PR').click();
    await menu(page);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(tab(page, 'Mes PR')).toHaveAttribute('aria-current', 'page');
    await tab(page, 'Fleet').click();
    await inspect(page);
    const opened = page.getByRole('menu').or(page.getByRole('listbox')).or(page.getByRole('dialog'));
    /** On one page the bar is the head of the agent. */
    const openers =
      width === 1512
        ? [
            source(page),
            page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' }),
            page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }),
          ]
        : [agent(page).getByRole('button', { name: 'Détails' })];
    for (const opener of openers)
      for (const way of ['a click', 'a key']) {
        if (way === 'a click') await opener.click();
        else await opener.press('Enter');
        await expect(opened, way).toBeVisible();
        await page.keyboard.press('Escape');
        await expect(opened, way).toHaveCount(0);
        await expect(agent(page), way).toBeVisible();
      }
    await page.keyboard.press('Escape');
    await expect(agent(page)).toHaveCount(0);
  });

test('The state of a PR carries its hour while GitHub is late', { tag: '@flow' }, async ({ page }) => {
  let late = false;
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (board) => {
      personal(board);
      board.prs!.groups![0].items[0].fact = 'Checks failed';
      if (late) github(board);
    },
    true,
    true,
    { now },
  );
  await tab(page, 'Mes PR').click();
  const row = page.getByRole('button', { name: /Affiner les droits/ });
  const state = page.getByRole('complementary', { name: 'État de la PR' });
  await row.click();
  await expect(row).toContainText('CI en échec · ');
  await expect(state.getByText('CI en échec', { exact: true })).toBeVisible();
  late = true;
  await rig.refresh();
  await expect(row).toContainText('CI en échec à 08:10 · ');
  await expect(state.getByText('CI en échec à 08:10', { exact: true })).toBeVisible();
});

test('Every space goes down to the bottom of the window, under a late line too', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  let late = false;
  const rig = await open(page, (board) => {
    personal(board);
    if (late) github(board);
  }, true, true);
  const sides: Record<string, number[][]> = {};
  for (const line of [0, 41]) {
    late = line > 0;
    await rig.refresh();
    await expect(page.locator('[data-part=late] > *')).toHaveCount(late ? 1 : 0);
    for (const space of ['Fleet', 'Mes PR', 'Reviews']) {
      await tab(page, space).click();
      await whole(page, space);
      const [[, top, , bottom]] = await edges(page, '[data-part=split] > :first-child');
      expect([top, bottom], space).toEqual([48 + line, 820]);
      const columns = await edges(page, '#side-pane > aside, .decision-desk > *, .decision-desk aside');
      for (const column of columns) expect([column[1], column[3]], space).toEqual([48 + line, 820]);
      const heads = await edges(page, '[data-part=head]');
      expect(heads.length, space).toBeGreaterThan(1);
      for (const head of heads) expect([head[1], head[3]], space).toEqual([48 + line, 104 + line]);
      sides[space] = (await edges(page, '.decision-desk aside')).map(([left, , right]) => [left, right]);
    }
  }
  expect(sides['Mes PR']).toHaveLength(2);
  expect(sides.Reviews, 'both lists and both states on the same lines').toEqual(sides['Mes PR']);
});

test('A large screen adds a column, keeps the layout of the others and draws everything one eighth larger', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 2199, height: 1300 });
  await open(page, (board) => {
    personal(board);
    agents(board);
  }, true, true, { prepare: (chat) => seedMessages(chat, 4) });
  await inspect(page);
  await expect(page.getByText('Tour 3')).toBeVisible();
  /**
   * How each part is laid out, without its size. A rule that waits for a width in rem could turn between the two.
   * What happened since the owner left goes to the new column.
   */
  const layout = () =>
    page.evaluate(() => {
      const root = parseFloat(getComputedStyle(document.documentElement).fontSize);
      const shown = [...document.querySelectorAll('header *, [data-part=split] > :not(#list-pane) *')];
      const parts = shown.filter((el) => !el.closest('[aria-live=off]')).map((el) => {
        const { display, position, flexDirection, gridTemplateColumns, fontSize } = getComputedStyle(el);
        const columns = display.includes('grid') ? gridTemplateColumns.split(' ').length : 0;
        return [el.tagName, el.getAttribute('data-part'), display, position, flexDirection, columns, (parseFloat(fontSize) / root).toFixed(3)].join(' ');
      });
      return { root, parts };
    });
  for (const space of ['Fleet', 'Mes PR', 'Reviews']) {
    await tab(page, space).click();
    await whole(page, space);
    await page.setViewportSize({ width: 2199, height: 1300 });
    await afterWorkspaceResize(page);
    const before = await layout();
    await expect(page.locator('#list-pane')).toBeHidden();
    await page.setViewportSize({ width: 2200, height: 1300 });
    const third = expect(page.locator('#list-pane'), space);
    await (space === 'Fleet' ? third.toBeVisible() : third.toBeHidden());
    await afterWorkspaceResize(page);
    const after = await layout();
    expect([before.root, after.root], space).toEqual([16, 18]);
    expect(after.parts, space).toEqual(before.parts);
  }
});

test('A choice gets square corners with its image, not while the image loads', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const digest = crypto.subtle.digest.bind(crypto.subtle);
    const held = new Promise<void>((resolve) => addEventListener('images', () => resolve(), { once: true }));
    crypto.subtle.digest = async (...args) => {
      await held;
      return digest(...args);
    };
  });
  await page.setViewportSize({ width: 900, height: 820 });
  await open(page, undefined, true, true, { compare: true });
  const choice = page.locator('[data-part=option]').first();
  await expect(choice).toBeVisible();
  await expect(choice).toHaveCSS('border-top-left-radius', '9px');
  await page.evaluate(() => dispatchEvent(new Event('images')));
  await expect(page.locator('[data-part=ask-decision] img').first()).toBeVisible();
  await expect(choice).toHaveCSS('border-top-left-radius', '0px');
  await expect(choice).toHaveCSS('border-bottom-left-radius', '9px');
});
