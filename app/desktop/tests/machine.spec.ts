import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { FullOrder, OrderPhase } from '../src/factory';
import { repositories } from './access';
import { cause, day, name, night, now, portal, put, search, type Subject } from './beside';
import { sessions } from './blockages';
import { order } from './factory';
import { enlarge, finger, goBack, pocket, small, unfit } from './phone';
import {
  choose, faint, filled, find, finish, headline, here, machine, menu, moves, open, poll, pressTool, raw, scrolls, seedMessages, shapes, source, still,
  tinted, unmarked, visit,
} from './rig';
import { title as opened } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const pane = (page: Page) => page.locator('[data-part=machine]');
const title = (page: Page) => pane(page).getByRole('heading', { level: 1 });
const health = (page: Page) => pane(page).locator('[data-part=health]');
const retry = (page: Page) => health(page).getByRole('button', { name: 'Réessayer' });
const part = (page: Page, name: 'Travaux' | 'Terminaux' | 'Accès' | 'Lectures') => pane(page).getByRole('region', { name, exact: true });
const rows = (page: Page) => part(page, 'Travaux').locator('[data-work]');
const work = (page: Page, words: string) => rows(page).locator('[data-item]').filter({ hasText: words });
/** The names of the works, in their order. One that has left is between brackets. */
const names = (page: Page) =>
  rows(page).evaluateAll((all) =>
    all.map((row) => {
      const name = row.querySelector('.font-medium')!.firstChild!.textContent!;
      return row.hasAttribute('data-left') ? `(${name})` : name;
    }),
  );
const marks = (page: Page) => rows(page).locator('svg').evaluateAll((all) => all.map((one) => one.dataset.tone ?? one.dataset.part));
const places = (page: Page) => rows(page).evaluateAll((all) => all.map((row) => Math.round(row.getBoundingClientRect().top)));
const field = (page: Page) => page.locator('[data-part=composer] textarea');
const today = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });
const factory = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });

const minute = 60_000;
const at = (minutes: number) => new Date(now - minutes * minute).toISOString();
const url = 'https://github.com/atelier/portail/pull/247';
const one = (id: string, phase: OrderPhase, title: string, own: Partial<FullOrder> = {}) => order(id, phase, now, { title, project: 'portail', ...own });
const session = () =>
  one('session', 'ready', 'Garder la session ouverte', {
    who: 'owner', action: `merge ${url} on GitHub`, waitsSince: now - 30 * minute, pr: { number: 247, url, weakened: [] },
  });
const theme = () => one('theme', 'building', 'Thème sombre du site');
const all = ['Reparer la ci', 'Garder la session ouverte', 'Navigation au clavier', 'Thème sombre du site', 'Filtres de recherche'];

/** An agent that asks, one that says nothing any more and one that works. */
function morning() {
  const keyboard: Subject = { id: 't5', agent: 'navigation-au-clavier', project: 'portail', slug: 'navigation-au-clavier' };
  put('silent', keyboard);
  return { subjects: [{ ...portal, state: 'working' as const }, { ...search }, keyboard], asks: [{ ...cause, minutes: 45 }] };
}
const nothing = { subjects: [] as Subject[], asks: [] };
/** Two sources that were just read, and a PR that no agent of this machine follows. */
const read = (board: Reading) => {
  board.sources = [{ name: 'github', readAt: at(1), stale: false }, { name: 'linear', readAt: at(2), stale: false }];
  board.prs = {
    total: 1, read: 1, readAt: at(0), requests: [],
    groups: [{ key: 'feedback', items: [{ repo: 'atelier/portail', number: 239, title: 'feat(droits): affiner les droits', fact: 'Changes requested', head: null, updatedAt: null, forYou: true }] }],
  } as never;
};
type Setup = Partial<Parameters<typeof day>[1]>;
/** The window on its first page. The orders come as soon as the daemon has them. */
const start = (page: Page, { orders = [session(), theme()], prepare, ...setup }: Setup & { orders?: FullOrder[] } = {}) =>
  day(page, {
    ...morning(), adjust: read, ...setup, today: true,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders });
      prepare?.(chat);
    },
  });

test('The menu leads to the page of a machine: how it is, what it works on, and how old each reading is', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const lines = (await menu(page)).getByRole('menuitem');
  await expect(lines).toHaveText(['Tous les sujets', 'Ce posterépond', 'macbook-workpas lue', /^Lire à nouveau/, 'Appairer un téléphone', 'Raccourcis?']);
  await lines.filter({ hasText: 'Ce poste' }).click();
  await expect(title(page)).toHaveText('Ce poste');
  await expect(title(page)).toBeFocused();
  await expect(health(page)).toContainText('Fleet répond.');
  await expect.poll(() => names(page)).toEqual(all);
  await expect(work(page, 'Reparer la ci')).toHaveText(/portaildepuis 45 minOn corrige la cause de la panne, ou on retire le test \?$/);
  await expect(part(page, 'Lectures').getByRole('listitem')).toHaveText(['Travaux et agents08:45', 'GitHub08:44', 'Linear08:43']);
  await expect(part(page, 'Lectures')).toContainText('Relevé complet.');
  await expect(here(page), 'its place in the bar').toHaveText('Ce poste');
  await page.getByRole('button', { name: 'Fermer, revenir à la journée' }).click();
  await expect(today(page)).toBeVisible();
});

/** What a work opens, the place that it takes in the bar, and what shows it. */
const opens: [words: string, where: string, shows: (page: Page) => Promise<void>][] = [
  ['Thème sombre', 'Thème sombre du site', (page) => expect(opened(page)).toHaveText('Thème sombre du site')],
  ['Navigation au clavier', 'Navigation au clavier', (page) => expect(name(page)).toHaveText('Navigation au clavier')],
  ['Reparer la ci', 'Aujourd’hui', (page) => expect(page.locator('[data-part=day] [data-part=ask-decision]').getByRole('radio').first()).toBeVisible()],
];

test('A work of a machine opens the page that it has from the day', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  for (const [words, where, shows] of opens) {
    await machine(page);
    await work(page, words).click();
    await expect(here(page)).toContainText(where);
    await shows(page);
    await expect(pane(page)).toHaveCount(0);
  }
  await machine(page);
  await work(page, 'Navigation au clavier').click();
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(work(page, 'Navigation au clavier'), 'an agent that is closed gives its row back').toBeFocused();
});

test('A row deep in the page of a machine is where it was once its agent is closed', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 480 });
  await start(page);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  const row = work(page, 'Navigation au clavier');
  await scrolls(pane(page), 200);
  const at = (await row.boundingBox())!.y;
  await row.click();
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(row).toBeFocused();
  await expect.poll(async () => (await row.boundingBox())?.y).toBe(at);
});

test('A search closed over the page of a machine gives the focus to its title, when the row that had it has left', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await machine(page);
  await work(page, 'Thème sombre du site').focus();
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog').locator('input')).toBeFocused();
  chat.factory.orders = [session()];
  await poll(page);
  await expect(pane(page).locator('[data-work]').filter({ hasText: 'Thème sombre du site' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
});

test('Beside the page of a machine the Chief keeps its conversation, under its own title', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 900 });
  await start(page, { ...night(), prepare: (chat) => seedMessages(chat, 30) });
  await machine(page);
  const chief = page.locator('#main-pane');
  const chiefHead = chief.locator('[data-part=opening] h1');
  await expect(chief).toContainText('Tour 29');
  await expect(chiefHead).toHaveText('Le Chief');
  await expect(chiefHead, 'it stays over the last message').toBeInViewport({ ratio: 1 });
  await expect(chief.locator('[data-part=door]').first()).toBeVisible();
  await chiefHead.focus();
  await page.keyboard.press('j');
  await expect(chief.locator('[data-part=door]:focus'), 'the names of the conversation are the ones that are walked').toBeVisible();
  await chief.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(chief.getByText('Tour 3', { exact: true }), 'what was asked for stays').toBeVisible();
});

test('The page of a machine lists who works, and leaves to the Chief what came since the return', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 900 });
  await start(page, { subjects: [{ ...search }], asks: [], orders: [] });
  const working = page.locator('[data-part=at-work]');
  await machine(page);
  await expect(work(page, 'Filtres de recherche')).toBeVisible();
  await expect(working).toBeHidden();
  const summary = page.locator('#main-pane').getByText('Depuis ton retour');
  await expect(summary).toBeVisible();
  await page.setViewportSize({ width: 2560, height: 900 });
  await expect(summary, 'the third column belongs to Fleet').toBeVisible();
});

test('A machine that gives no sign any more keeps what it said last, with its hour and one way out', { tag: '@flow' }, async ({ page }) => {
  const { state, holdRequest } = await start(page);
  await machine(page);
  await expect.poll(() => marks(page)).toEqual(['attention', 'attention', 'attention', 'running', 'turning']);
  state.offline = true;
  await poll(page);
  await expect(health(page).getByRole('status')).toHaveText('Ne répond plus depuis 08:45');
  await expect(health(page)).toContainText('Ses agents continuent peut-être. Ce que tu lis ici date de sa dernière réponse.');
  await expect(health(page)).toContainText('Vérifie que le daemon Fleet est lancé sur ce poste ou choisis le Mac dans le menu.');
  await expect(health(page)).toContainText('Sinon, nouvel essai automatique.');
  await expect(health(page)).not.toContainText(/Fleet répond|Lire à nouveau|brouillon/);
  await expect(page.locator('[data-part=stopped]:visible'), 'it is said once').toHaveCount(0);
  await expect(source(page)).toHaveText('Ce poste ne répond plus');
  await expect(source(page)).toHaveAccessibleName('Machine : Ce poste ne répond plus, hors connexion depuis 08:45');
  expect(await names(page)).toEqual(all);
  expect(await marks(page), 'nothing turns').toEqual(['attention', 'attention', 'attention', 'resting', 'resting']);
  await expect(work(page, 'Reparer la ci')).not.toContainText('depuis');
  expect(await filled(page)).toEqual(['Réessayer']);
  await expect((await menu(page)).getByRole('menuitem', { name: 'Ce poste' })).toHaveText('Ce postene répond plus');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);

  state.offline = false;
  const reading = holdRequest('snapshot');
  const key = retry(page).locator('[data-part=enter-key]');
  await expect(key).toBeHidden();
  await title(page).focus();
  await expect(key, 'Enter presses it from there').toBeVisible();
  await page.keyboard.press('Enter');
  await expect(health(page).getByRole('button', { name: 'Nouvel essai…' })).toBeVisible();
  reading.pass();
  await expect(health(page)).toContainText('Fleet répond.');
  await expect(health(page).locator('[data-part=strip]')).toHaveCount(0);
  await expect.poll(() => marks(page)).toEqual(['attention', 'attention', 'attention', 'running', 'turning']);
  await expect(title(page)).toBeFocused();
});

for (const [failure, button, says, more] of [
  ['timeout', 'Ce poste ne répond plus', 'Ne répond plus depuis 08:45', /Ses agents continuent peut-être.*Sinon, nouvel essai automatique\.$/],
  ['unavailable', 'Ce poste', 'Relevé indisponible depuis 08:45', /date de son dernier relevé\.Fleet répond mais le relevé n’est pas disponible\. Nouvelle tentative automatique\.Réessayer$/],
  ['tooLarge', 'Ce poste', 'Relevé trop volumineux depuis 08:45', /Pour lire la suite, lance fleet topo sur ce poste\..*Sinon, nouvel essai automatique\.$/],
  ['invalid', 'Ce poste', 'Réponse de Fleet illisible depuis 08:45', /Vérifie la version du daemon\./],
] as const)
  test(`A reading that fails on « ${failure} » says what is wrong, and what its owner can do of it`, { tag: '@flow' }, async ({ page }) => {
    const { options } = await start(page);
    await machine(page);
    await expect(health(page)).toContainText('Fleet répond.');
    options.failure = failure;
    await poll(page);
    await expect(health(page).getByRole('status')).toHaveText(says);
    await expect(health(page)).toHaveText(more);
    await expect(source(page)).toHaveText(button);
    await expect(source(page).locator('[data-part=late-dot]')).toBeVisible();
  });

test('What the owner was writing is told kept while their machine gives no sign', { tag: '@flow' }, async ({ page }) => {
  const { state } = await start(page);
  await machine(page);
  await field(page).fill('Relance les tests');
  state.offline = true;
  await poll(page);
  await expect(health(page)).toContainText('Ton brouillon est gardé.');
  state.offline = false;
  await retry(page).click();
  await expect(health(page)).toContainText('Fleet répond.');
  await expect(field(page)).toHaveValue('Relance les tests');
});

test('The other machine opens on its own page once it answers, even after a failure', { tag: '@flow' }, async ({ page }) => {
  const { options, holdRequest } = await start(page);
  await expect(source(page)).toHaveText('Ce poste');
  options.failure = 'offline';
  await choose(page, 'macbook-work');
  await expect(page.getByRole('heading', { name: 'Hors connexion' })).toBeVisible();
  await expect(page.locator('main')).toContainText('Machine · macbook-work');
  await expect(source(page), 'it never answered').toHaveText('macbook-work');
  const line = (await menu(page)).getByRole('menuitem', { name: 'macbook-work' });
  await expect(line).toHaveText('macbook-workne répond pas');
  await expect(line, 'it has no page yet').toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('Escape');

  options.failure = '';
  await page.locator('main').getByRole('button', { name: 'Réessayer' }).click();
  await expect(title(page)).toHaveText('macbook-work');
  await expect(title(page)).toBeFocused();
  await expect(health(page)).toContainText('Fleet répond.');

  const reading = holdRequest('snapshot');
  await choose(page, 'Ce poste');
  await expect(page.getByRole('heading', { name: 'Connexion à Ce poste…' })).toBeVisible();
  await expect(page.locator('main')).toContainText('Si l’attente dure, choisis une autre machine dans le menu.');
  await expect(source(page)).toBeFocused();
  reading.pass();
  await expect(title(page)).toHaveText('Ce poste');
  await expect(title(page)).toBeFocused();
});

test('A machine is never asked about what waits on the other one', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page);
  await expect(today(page).getByRole('radio').first()).toBeVisible();
  const asks = await page.evaluateHandle(() => {
    type Invoke = (name: string, query: { target?: string; request?: object }) => Promise<unknown>;
    const native = (window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } }).__TAURI_INTERNALS__;
    const { invoke } = native;
    const asks: string[] = [];
    native.invoke = (name, query) => {
      if (query.target === 'macbook-work') asks.push(name === 'exchange' ? Object.keys(query.request!)[0] : name);
      return invoke(name, query);
    };
    return asks;
  });
  const reading = holdRequest('snapshot');
  await choose(page, 'macbook-work');
  await expect.poll(reading.waiting).toBe(true);
  expect(await asks.jsonValue(), 'its board comes first').toEqual(['snapshot']);
});

test('The window stays on the page of a machine whose Fleet starts again, and on the day too', { tag: '@flow' }, async ({ page }) => {
  const { state } = await start(page);
  const restarts = async (epoch: string) => {
    await page.locator('[data-part=workspace]').evaluate((el) => (el.id = 'before'));
    state.epoch = epoch;
    await poll(page);
    await expect(page.locator('#before')).toHaveCount(0);
  };
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  await restarts('second');
  await expect(title(page)).toHaveText('Ce poste');
  await expect(title(page)).toBeFocused();
  await source(page).focus();
  await restarts('third');
  await expect(title(page)).toBeVisible();
  await expect(source(page), 'its owner was about to choose there').toBeFocused();
  await visit(page, 'Aujourd’hui');
  await restarts('fourth');
  await expect(today(page)).toBeVisible();
});

test('A page says which reading is late, which one never came, and what the last one leaves out', { tag: '@flow' }, async ({ page }) => {
  let change = (_: Reading) => {};
  await start(page, { ...nothing, orders: [], adjust: (board) => (read(board), change(board)) });
  await machine(page);
  await expect(part(page, 'Travaux')).toHaveText('TravauxAucun travail dans ce relevé. En lancer un');
  const sources = part(page, 'Lectures').getByRole('listitem');
  change = (board) => void Object.assign(board.sources[0], { readAt: at(33), stale: true });
  await poll(page);
  await expect(sources).toHaveText(['Travaux et agents08:45', 'GitHub08:12, plus rien depuis', 'Linear08:43']);
  await expect(part(page, 'Lectures')).not.toContainText('complet');

  change = (board) => {
    board.sources = [{ name: 'github', readAt: at(33), stale: true }, { name: 'linear', readAt: null, stale: false }];
    board.threads.more = 2;
  };
  await poll(page);
  await expect(sources).toHaveText(['Travaux et agents08:45', 'GitHub08:12, plus rien depuis', 'Linearaucune lecture']);
  await expect(sources.locator('[data-tone=warning]')).toHaveCount(2);
  await expect(part(page, 'Lectures')).toContainText('Première lecture non confirmée · Linear. 2 autres sujets hors du relevé.');
  await expect(part(page, 'Lectures')).not.toContainText('complet');

  change = (board) => void (board.paused = true);
  await poll(page);
  await expect(health(page)).toContainText('Fleet répond. Pendant la pause, vérifie l’heure de chaque lecture.');
  await expect(pane(page).locator('[data-part=strip]')).toHaveText(/^Fleet est en pause, rien ne part\.Pour reprendre, lance fleet resume sur ce poste\./);
  await expect(part(page, 'Lectures')).toContainText('État relevé pendant la pause.');
  await expect((await menu(page)).getByRole('menuitem', { name: 'Ce poste' })).toHaveText('Ce posteen pause');
  await page.keyboard.press('Escape');

  change = (board) => {
    board.threads.items = [];
    board.prs = { total: 0, read: 0, readAt: at(0), groups: [], requests: [] };
  };
  await poll(page);
  await expect(part(page, 'Lectures')).toContainText('Repos confirmé · toutes les sources sont à jour et aucune décision ni vérification n’est en attente.');
  await part(page, 'Travaux').getByRole('button', { name: 'En lancer un' }).click();
  await expect(here(page)).toHaveText(/^Nouveau travail/);
});

test('A page whose orders could not be read says that they lack', { tag: '@flow' }, async ({ page }) => {
  let answers!: () => void;
  const asked = new Promise<void>((done) => (answers = done));
  const { chat, state } = await start(page, {
    ...nothing,
    prepare(chat) {
      const { handle } = chat.factory;
      chat.factory.handle = async (query) => (await asked, handle(query));
    },
  });
  await machine(page);
  await expect(part(page, 'Travaux').locator('[data-part=ghost]')).toBeVisible();
  await expect(part(page, 'Lectures')).not.toContainText(/Repos|complet/);
  await expect(part(page, 'Travaux')).not.toContainText('Aucun');
  chat.factory.failure = 'timeout';
  answers();
  await expect(part(page, 'Travaux')).toContainText(/Aucun travail dans ce relevé\..*Il manque les ordres à cette page\./);
  await expect(part(page, 'Lectures')).not.toContainText(/Repos|complet/);
  state.offline = true;
  await poll(page);
  await expect(health(page).getByRole('status')).toHaveText('Ne répond plus depuis 08:45');
  await expect(part(page, 'Travaux')).toHaveText('TravauxAucun travail dans ce relevé. Il manque les ordres à cette page.');
});

test('A machine is said at rest once its orders are read, and none is there', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, {
    ...nothing, orders: [theme()],
    adjust(board) {
      read(board);
      board.threads.items = [];
      board.prs = { total: 0, read: 0, readAt: at(0), groups: [], requests: [] };
    },
  });
  await machine(page);
  const readings = part(page, 'Lectures');
  await expect.poll(() => names(page)).toEqual(['Thème sombre du site']);
  await expect(readings).toContainText('Relevé complet.');
  await expect(readings).not.toContainText('Repos');
  chat.factory.orders = [];
  await expect(readings).toContainText('Repos confirmé');
  chat.factory.failure = 'timeout';
  chat.factory.orders = [theme()];
  await expect(part(page, 'Travaux')).toContainText('Les ordres de cette page datent de 08:45.');
  await expect(readings).not.toContainText(/Repos|complet/);
});

test('A machine that refuses its orders is not said at rest', { tag: '@flow' }, async ({ page }) => {
  await start(page, {
    ...nothing,
    adjust(board) {
      read(board);
      board.threads.items = [];
      board.prs = { total: 0, read: 0, readAt: at(0), groups: [], requests: [] };
    },
    prepare: (chat) => void (chat.factory.failure = 'refused'),
  });
  await machine(page);
  await expect(pane(page).locator('[data-part=strip]')).toContainText('Lecture seule');
  await expect(part(page, 'Travaux')).toContainText('Aucun travail dans ce relevé.');
  await expect(part(page, 'Lectures')).not.toContainText(/Repos|complet/);
});

test('The keys go from a work to the next one, to the field and back to the day', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  const goes: [key: string, to: number][] = [['j', 0], ['j', 1], ['ArrowDown', 2], ['ArrowUp', 1], ['k', 0], ['End', 4], ['Home', 0]];
  for (const [key, to] of goes) {
    await page.keyboard.press(key);
    await expect(work(page, all[to]), key).toBeFocused();
  }
  await page.keyboard.press('/');
  await expect(field(page)).toBeFocused();
  await expect(pane(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(field(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(today(page)).toBeVisible();
  await machine(page);
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('0');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await machine(page);
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('n');
  await expect(factory(page).getByRole('form', { name: 'Nouveau travail' }).getByRole('textbox', { name: 'Demande' })).toBeFocused();
});

test('The search finds both machines, and leads to their pages', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  for (const name of ['Ce poste', 'macbook-work']) {
    await find(page, name);
    await expect(title(page)).toHaveText(name);
    await expect(title(page)).toBeFocused();
  }
});

test('Under a hand no work moves, and what comes goes after them, until who left for half an hour is back', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  await work(page, 'Navigation au clavier').hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  await expect(rows(page).locator('.work > span').first(), 'longer words would not run over the next row').toHaveCSS('overflow', 'hidden');
  const before = await places(page);
  chat.factory.orders = [theme(), one('tva', 'building', 'Arrondir la TVA')];
  await expect.poll(() => names(page)).toEqual([all[0], `(${all[1]})`, ...all.slice(2), 'Arrondir la TVA']);
  expect((await places(page)).slice(0, all.length)).toEqual(before);
  await title(page).hover();
  await expect.poll(() => names(page)).toEqual([all[0], all[2], all[3], 'Arrondir la TVA', all[4]]);

  await work(page, 'Navigation au clavier').hover();
  chat.factory.orders = [];
  await expect.poll(() => names(page)).toEqual([all[0], all[2], `(${all[3]})`, '(Arrondir la TVA)', all[4]]);
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(30 * minute);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
  await expect.poll(() => names(page)).toEqual([all[0], all[2], all[4]]);
});

test('Under a hand a work that asks something is still there, and a second one of the same PR comes after', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  await work(page, 'Navigation au clavier').hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  const pr = { number: 247, url, weakened: [] };
  const closed = { who: 'owner', action: 'PR #12 is closed: reopen it or abandon the order' } as const;
  chat.factory.orders = [session(), { ...theme(), ...closed }, one('suite', 'building', 'Suite de la session', { pr })];
  await expect.poll(() => names(page)).toEqual([...all, 'Suite de la session']);
  await expect(work(page, 'Thème sombre du site').locator('[data-part=says]')).toHaveText('Sa PR a été fermée sans être fusionnée.');
});

/** This many agents blocked in a terminal, and repositories that Claude Code does not trust. */
const lists = (blocked: number, refused: number): Setup['prepare'] => ({ access, blockages }) => {
  Object.assign(blockages, { enabled: true, sessions: sessions('iris', now - 60 * minute, ...Array<'blocked'>(blocked).fill('blocked')) });
  Object.assign(access, { enabled: true, items: repositories('api', ...Array<boolean>(refused).fill(false)) });
};

/** Two agents wait in their terminal: one of the works, and one that no work has. A repository waits to be trusted. */
const stuck = (board: Reading) => {
  read(board);
  board.needsYou.blocked = { items: [{ name: 'navigation-au-clavier', session: 'session-t5' }, { name: 'iris' }], more: 0 };
  board.needsYou.trust = { items: [{ project: 'api' }], more: 0 };
};
const said = (page: Page, words: string) => work(page, words).locator('[data-part=says]');
/** How far the name of a private list stands under the top of the page. */
const under = async (page: Page, name: 'Terminaux' | 'Accès') =>
  Math.round((await part(page, name).getByRole('heading').boundingBox())!.y - (await pane(page).boundingBox())!.y);

test('A work that waits in its terminal leads to the terminals of the page, and what no work has is only there', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { prepare: lists(9, 30), adjust: stuck });
  await expect(today(page).locator('[data-work]').filter({ hasText: /Iris|api/ })).toHaveCount(2);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  await expect(said(page, 'Navigation au clavier')).toHaveText('Cet agent est bloqué.');
  const terminals = part(page, 'Terminaux');
  await expect(terminals.getByRole('listitem')).toHaveCount(9);
  expect(chat.blockages.calls).toHaveLength(1);
  await work(page, 'Navigation au clavier').click();
  await expect(terminals.getByRole('heading')).toBeFocused();
  await expect(title(page)).toHaveText('Ce poste');
  await expect.poll(() => chat.blockages.calls.length, 'it is read again').toBe(2);
  await expect(terminals.getByRole('listitem')).toHaveCount(9);
  await expect.poll(() => under(page, 'Terminaux'), 'it stands at the top').toBeLessThan(24);
});

test('A work that waits in its terminal leads there although the reading leaves out what it asks', { tag: '@flow' }, async ({ page }) => {
  const { subjects } = morning();
  subjects[1].state = 'blocked';
  const { chat } = await start(page, { prepare: lists(2, 0), subjects });
  await machine(page);
  const terminals = part(page, 'Terminaux');
  await expect(terminals.getByRole('listitem')).toHaveCount(2);
  await expect(said(page, 'Filtres de recherche')).toHaveText('Bloqué');
  await work(page, 'Filtres de recherche').click();
  await expect(terminals.getByRole('heading')).toBeFocused();
  await expect(title(page)).toHaveText('Ce poste');
  await expect.poll(() => chat.blockages.calls.length).toBe(2);
});

test('Without the list of the terminals, a work that waits in its own opens its request', { tag: '@flow' }, async ({ page }) => {
  await start(page, { adjust: stuck });
  await machine(page);
  await expect(said(page, 'Navigation au clavier')).toHaveText('Cet agent est bloqué.');
  await expect(part(page, 'Terminaux')).toHaveCount(0);
  await work(page, 'Navigation au clavier').click();
  await expect(pane(page)).toBeHidden();
  await expect(page.getByText('Pour savoir pourquoi, ouvre sa session.')).toBeVisible();
});

test('Under a hand on a private list the works go on over it, and none of its lines moves', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { prepare: lists(2, 3) });
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  const row = part(page, 'Accès').getByRole('button', { name: 'api · dépôt 2 sur 3' });
  const place = async () => Math.round((await row.boundingBox())!.y);
  await row.hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  const before = await place();
  for (const orders of [[session(), theme(), one('tva', 'building', 'Arrondir la TVA')], [], [theme()]]) {
    chat.factory.orders = orders;
    await expect.poll(() => names(page), 'they are the ones of now').toHaveLength(3 + orders.length);
    await expect.poll(place).toBe(before);
  }
  const room = async () => Math.round((await part(page, 'Travaux').boundingBox())!.height);
  const kept = await room();
  await title(page).hover();
  await expect(pane(page)).not.toHaveAttribute('data-hand');
  await expect.poll(room, 'without a hand they take the room that they need').toBeLessThan(kept);
});

test('Under a hand on a private list, none of its lines moves while the one over it is read again', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, { prepare: lists(2, 30) });
  await machine(page);
  const [terminals, access] = [part(page, 'Terminaux'), part(page, 'Accès')];
  const row = access.getByRole('button', { name: 'api · dépôt 9 sur 30' });
  const place = async () => Math.round((await row.boundingBox())!.y);
  await expect(row).toBeVisible();
  for (const blocked of [9, 1]) {
    const again = holdRequest('blockages');
    await terminals.getByRole('button', { name: 'Relever à nouveau' }).click();
    await expect.poll(again.waiting).toBe(true);
    await row.hover();
    const before = await place();
    chat.blockages.sessions = sessions('iris', now - 60 * minute, ...Array<'blocked'>(blocked).fill('blocked'));
    again.pass();
    await expect(terminals.getByRole('listitem')).toHaveCount(blocked);
    await expect.poll(place, `${blocked} lines over it`).toBe(before);
  }
});

for (const [initial, ...changes] of [[2, 4, 5], [9, 1]] as const) {
  test(`A short access list stays under the pointer through ${[initial, ...changes].join(' then ')} blocked sessions`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await start(page, { prepare: lists(initial, 1) });
    await machine(page);
    const terminals = part(page, 'Terminaux');
    const row = part(page, 'Accès').getByRole('listitem');
    const place = async () => Math.round((await row.boundingBox())!.y);
    await expect(terminals.getByRole('listitem')).toHaveCount(initial);
    await expect(row).toBeVisible();
    await scrolls(pane(page), 10_000);
    await expect(row).toBeInViewport({ ratio: 1 });
    await row.hover();
    await expect(pane(page)).toHaveAttribute('data-hand');
    const before = await place();
    const seen = await row.evaluateHandle((el) => {
      const positions: number[] = [];
      const observer = new ResizeObserver(() => requestAnimationFrame(() => positions.push(Math.round(el.getBoundingClientRect().top))));
      observer.observe(el.closest('[data-part=lists]')!);
      return positions;
    });
    const expected = [before];
    await expect.poll(() => seen.jsonValue()).toEqual(expected);
    for (const blocked of changes) {
      const again = holdRequest('blockages');
      await terminals.getByRole('button', { name: 'Relever à nouveau' }).dispatchEvent('click');
      await expect.poll(again.waiting).toBe(true);
      chat.blockages.sessions = sessions('iris', now - 60 * minute, ...Array<'blocked'>(blocked).fill('blocked'));
      again.pass();
      await expect(terminals.getByRole('listitem')).toHaveCount(blocked);
      await expect.poll(place).toBe(before);
      expected.push(before);
      await expect.poll(() => seen.jsonValue()).toEqual(expected);
    }
  });
}

test('A short list that was asked for stays whole at the end of the page as the list above it grows', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page, { prepare: lists(9, 1) });
  const over = holdRequest('blockages');
  await find(page, 'Accès par dépôt');
  const access = part(page, 'Accès');
  await expect(access.getByRole('listitem')).toHaveCount(1);
  const atEnd = () => pane(page).evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
  await expect(access.getByRole('heading')).toBeFocused();
  await expect(access).toBeInViewport({ ratio: 1 });
  await expect.poll(atEnd).toBeLessThan(1);
  over.pass();
  await expect(part(page, 'Terminaux').getByRole('listitem')).toHaveCount(9);
  await expect.poll(atEnd).toBeLessThan(1);
  await expect(access).toBeInViewport({ ratio: 1 });
  await expect(access.getByRole('heading')).toBeFocused();
});

test('The list that was asked for comes to the top at once, and stays there while the one over it is read', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, { prepare: lists(9, 30) });
  const over = holdRequest('blockages');
  await find(page, 'Accès par dépôt');
  const name = part(page, 'Accès').getByRole('heading');
  await expect(name).toBeFocused();
  await expect(part(page, 'Accès').getByRole('listitem')).toHaveCount(30);
  await expect(part(page, 'Terminaux')).toHaveText('TerminauxRelevé des agents…');
  await expect.poll(() => under(page, 'Accès')).toBeLessThan(24);
  await part(page, 'Accès').getByRole('listitem').nth(1).hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  const before = await under(page, 'Accès');
  over.pass();
  await expect(part(page, 'Terminaux').getByRole('listitem')).toHaveCount(9);
  await expect.poll(() => under(page, 'Accès')).toBe(before);
  // Who goes elsewhere in the page is not brought back.
  await page.mouse.move(0, 0);
  await expect(pane(page)).not.toHaveAttribute('data-hand');
  await scrolls(pane(page), 0);
  chat.factory.orders = [];
  await expect.poll(() => names(page)).toHaveLength(3);
  const drawn = (el: Element) => new Promise<number>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(el.scrollTop))));
  await expect.poll(() => pane(page).evaluate(drawn)).toBe(0);
});

test('The next rows of a private list take nothing from who writes by then', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page, { prepare: lists(130, 0) });
  await machine(page);
  const agents = part(page, 'Terminaux');
  await expect(agents.getByRole('listitem')).toHaveCount(100);
  const next = holdRequest('blockages');
  await agents.getByRole('button', { name: 'Afficher la suite' }).press('Enter');
  await expect.poll(next.waiting).toBe(true);
  await field(page).fill('Qui est');
  next.pass();
  await expect(agents.getByRole('listitem')).toHaveCount(130);
  await page.keyboard.type(' bloqué ?');
  await expect(field(page)).toHaveValue('Qui est bloqué ?');
});

test('Read from its title, the page shows a list once the one over it is there', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, { prepare: lists(2, 3) });
  const over = holdRequest('blockages');
  await machine(page);
  await expect.poll(() => chat.access.calls.length).toBe(1);
  // The board is read again, then once more: its first answer has reached the page.
  for (let i = 0; i < 2; i++) await poll(page);
  await expect(part(page, 'Terminaux')).toHaveText('TerminauxRelevé des agents…');
  await expect(part(page, 'Accès')).toHaveText('AccèsVérification des accès…');
  over.pass();
  await expect(part(page, 'Terminaux').getByRole('listitem')).toHaveCount(2);
  await expect(part(page, 'Accès').getByRole('listitem')).toHaveCount(3);
  await expect(title(page)).toBeFocused();
});

test('Why a list could not be read also waits for the one over it', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page, { prepare: lists(2, 3) });
  const [over, own] = [holdRequest('blockages'), holdRequest('access')];
  await machine(page);
  await expect.poll(own.waiting).toBe(true);
  own.release('unavailable');
  for (let i = 0; i < 2; i++) await poll(page);
  await expect(part(page, 'Accès')).toHaveText('AccèsVérification des accès…');
  over.pass();
  await expect(part(page, 'Terminaux').getByRole('listitem')).toHaveCount(2);
  await expect(part(page, 'Accès')).toContainText('Relevé indisponible.');
});

test('Escape closes the detail of an access wherever the keyboard is on the page, then leads to the day', { tag: '@flow' }, async ({ page }) => {
  await start(page, { prepare: lists(2, 3) });
  await machine(page);
  const access = part(page, 'Accès');
  const [row, detail] = [access.getByRole('button', { name: 'api · dépôt 2 sur 3' }), access.getByRole('group', { name: 'Détail exact' })];
  const aside = {
    'on nothing': () => detail.getByText('Cette fenêtre n’approuve rien.').click(),
    'in the other list': () => part(page, 'Terminaux').getByRole('button', { name: 'Relever à nouveau' }).focus(),
    'on a work': () => work(page, 'Reparer la ci').focus(),
    'in the bar': () => source(page).focus(),
  };
  for (const [where, goes] of Object.entries(aside)) {
    await row.click();
    await expect(detail.getByRole('heading')).toBeFocused();
    await goes();
    await expect(detail.getByRole('heading'), where).not.toBeFocused();
    await page.keyboard.press('Escape');
    await expect(detail, where).toHaveCount(0);
    await expect(row, where).toBeVisible();
  }
  await row.click();
  await field(page).focus();
  await page.keyboard.press('Escape');
  await expect(title(page), 'from the field it leads to the title first').toBeFocused();
  await expect(detail).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(today(page)).toBeVisible();
});

test('Closing an access from a work keeps that work in view', { tag: '@flow' }, async ({ page }) => {
  await start(page, { prepare: lists(2, 30) });
  await machine(page);
  const access = part(page, 'Accès');
  await access.getByRole('button', { name: 'api · dépôt 25 sur 30' }).click();
  const detail = access.getByRole('group', { name: 'Détail exact' });
  await expect(detail.getByRole('heading')).toBeFocused();
  const other = work(page, 'Reparer la ci');
  await other.focus();
  await expect(other).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);
  await expect(other).toBeFocused();
  await expect(other).toBeInViewport({ ratio: 1 });
});

test('An access that was pressed opens nothing behind what was opened since', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await start(page, { prepare: lists(2, 3) });
  await machine(page);
  const access = part(page, 'Accès');
  const row = access.getByRole('button', { name: 'api · dépôt 2 sur 3' });
  await expect(row).toBeVisible();
  const exact = holdRequest('access');
  await row.click();
  await expect.poll(exact.waiting).toBe(true);
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(search).toBeVisible();
  exact.pass();
  // What stands behind a dialog has no role.
  await expect(pane(page).locator('[data-part=access] [data-reference]').nth(1), 'its answer is there').toHaveAttribute('aria-disabled', 'false');
  await page.keyboard.press('Escape');
  await expect(search).toHaveCount(0);
  await expect(row).toBeVisible();
  await expect(access.getByRole('group', { name: 'Détail exact' })).toHaveCount(0);
});

test('The arrows of the works pass over the rows that a detail hides', { tag: '@flow' }, async ({ page }) => {
  await start(page, { prepare: lists(2, 3) });
  await machine(page);
  const access = part(page, 'Accès');
  await access.getByRole('button', { name: 'api · dépôt 2 sur 3' }).click();
  await expect(access.getByRole('group', { name: 'Détail exact' }).getByRole('heading')).toBeFocused();
  await work(page, 'Reparer la ci').focus();
  await page.keyboard.press('End');
  await expect(work(page, 'Filtres de recherche')).toBeFocused();
});

test('A private list that is read again keeps its rows, and its act waits', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, { prepare: lists(2, 3) });
  await machine(page);
  const agents = part(page, 'Terminaux');
  await expect(agents.getByRole('listitem')).toHaveCount(2);
  const again = holdRequest('blockages');
  await agents.getByRole('button', { name: 'Relever à nouveau' }).press('Enter');
  await expect(agents.getByRole('button', { name: 'Relevé…' })).toBeFocused();
  await expect(agents.getByRole('listitem')).toHaveCount(2);
  chat.blockages.sessions.length = 1;
  again.pass();
  await expect(agents.getByRole('listitem')).toHaveCount(1);
  await expect(agents.getByRole('button', { name: 'Relever à nouveau' })).toBeFocused();
  expect([chat.blockages.calls.length, chat.access.calls.length]).toEqual([2, 1]);
});

test('Who comes back after half an hour finds the page of a machine from its title', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 480 });
  await page.clock.install({ time: now });
  await start(page);
  await machine(page);
  await expect.poll(() => names(page)).toEqual(all);
  await scrolls(pane(page), 200);
  await work(page, 'Filtres de recherche').focus();
  await expect(title(page)).not.toBeInViewport();
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(30 * minute);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
  await expect(title(page)).toBeFocused();
  await expect(title(page)).toBeInViewport({ ratio: 1 });
});

/** This many orders at work. */
const crowd = (n: number) => Array.from({ length: n }, (_, i) => one('o' + i, 'building', 'Travail ' + i));

test('A tenth work that comes under a hand takes the place of none', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { ...nothing, orders: crowd(9) });
  await machine(page);
  await expect.poll(() => names(page)).toHaveLength(9);
  const [nine, before] = [await names(page), await places(page)];
  await work(page, nine[8]).hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  chat.factory.orders = [...crowd(9), one('tva', 'building', 'Arrondir la TVA')];
  await expect.poll(() => names(page)).toEqual([...nine, 'Arrondir la TVA']);
  expect((await places(page)).slice(0, 9)).toEqual(before);
  await title(page).hover();
  await expect.poll(() => names(page)).toHaveLength(8);
});

test('After eight works the others are asked for', { tag: '@flow' }, async ({ page }) => {
  await start(page, { ...nothing, orders: crowd(11) });
  await machine(page);
  await expect.poll(() => names(page)).toHaveLength(8);
  await part(page, 'Travaux').getByRole('button', { name: '3 autres' }).click();
  await expect.poll(() => names(page)).toHaveLength(11);
  await expect(rows(page).locator('[data-item]').nth(8)).toBeFocused();
});

test('The page comes from the right of the bar and its rows glide, or all is at once for who asked for stillness', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await still(page);
  const { chat } = await start(page);
  await expect(today(page).locator('[data-work]')).not.toHaveCount(0);
  await finish(page);
  await machine(page);
  await expect.poll(() => moves(page)).toEqual(['day-pane from 16px in 240 ms']);
  await finish(page);
  chat.factory.orders = [theme()];
  await expect.poll(() => moves(page)).toEqual([
    'Filtres de recherche glides in 180 ms',
    'Garder la session ouverte leaves in 120 ms',
    'Navigation au clavier glides in 180 ms',
    'Thème sombre du site glides in 180 ms',
  ]);
  await finish(page);
  await visit(page, 'Aujourd’hui');
  await expect.poll(() => moves(page)).toEqual(['day-pane from -16px in 240 ms']);
  await finish(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await machine(page);
  await expect(title(page)).toBeFocused();
  expect(await moves(page)).toEqual([]);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`The page of a machine keeps the shapes, the contrasts and the words of the app in ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    let stale = false;
    const { state } = await start(page, { adjust: (board) => (read(board), void (stale && Object.assign(board.sources[0], { stale, readAt: at(33) }))) });
    await pressTool(page, 'Ce poste');
    await expect.poll(() => names(page)).toEqual(all);
    const clean = async (where: string) => {
      expect.soft(await faint(page, 'texts'), where).toEqual([]);
      expect.soft(await faint(page), where).toEqual([]);
      expect.soft(await shapes(page), where).toEqual([]);
      expect.soft(await tinted(page), where).toEqual([]);
      expect.soft(await unmarked(page), where).toEqual([]);
      expect.soft(await raw(page), where).toEqual([]);
    };
    await clean('it answers');
    stale = true;
    await poll(page);
    await expect(part(page, 'Lectures')).toContainText('plus rien depuis');
    await clean('a reading is late');
    state.offline = true;
    await poll(page);
    await expect(retry(page)).toBeVisible();
    await clean('it gives no sign');
  });

test('A Fleet too old for this page says how old its readings are under its board', { tag: '@flow' }, async ({ page }) => {
  const { options } = await open(page, (board) => void (board.sources = [{ name: 'github', readAt: at(33), stale: true }]), false, false, { now, today: true });
  options.legacy = true;
  await page.reload();
  const board = page.locator('[data-part=board]');
  await expect(board.getByRole('heading', { name: 'Lectures' })).toBeVisible();
  await expect(board.getByRole('listitem')).toHaveText(['Travaux et agents08:45', 'GitHub08:12, plus rien depuis']);
  await expect((await menu(page)).getByRole('menuitem', { name: 'Ce poste' })).toHaveAttribute('aria-disabled', 'true');
  await page.keyboard.press('Escape');
  await expect(board).not.toContainText('limite');
  options.failure = 'tooLarge';
  await poll(page);
  await expect(board.getByRole('paragraph').last()).toHaveText('La réponse dépasse la limite de 16 Mio. Consulte le tableau avec le CLI Fleet.');
});

test.describe('on a phone', () => {
  test.use(small);

  /** Paired with a computer whose name is the one of no repository. */
  const attic = { phone_status: () => ({ paired: true, name: 'grenier' }) };

  /** How far a title goes past what it stands over. */
  const over = async (title: Locator, below: Locator) => {
    const [one, other] = await Promise.all([title.boundingBox(), below.boundingBox()]);
    return one!.y + one!.height - other!.y;
  };

  for (const width of [360, 390, 430])
    test(`At ${width} px the page of a machine is one column, where a finger fits`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await pocket(page);
      const { state } = await start(page);
      await machine(page, 'atelier');
      await expect(title(page)).toHaveText('atelier');
      await expect.poll(() => names(page)).toEqual(all);
      for (const by of [1, 2]) {
        if (by > 1) await enlarge(page, by);
        for (const name of ['Travaux', 'Lectures'] as const)
          expect(await over(part(page, name).getByRole('heading'), part(page, name).getByRole('listitem').first()), name).toBeLessThanOrEqual(0);
        expect(await unfit(page), `text x ${by}`).toEqual([]);
        await expect(page.locator('#main-pane [data-part=composer]')).toBeInViewport({ ratio: 1 });
      }
      state.offline = true;
      await poll(page);
      await expect(health(page)).toContainText('atelier doit être allumé, et Tailscale actif sur ce téléphone.');
      expect(await unfit(page), 'it gives no sign').toEqual([]);
      const wide = async (box: Locator) => (await box.boundingBox())!.width;
      expect(await wide(retry(page)), 'the act has the whole width').toBe(await wide(health(page)));
      await visit(page, 'Aujourd’hui');
      await expect(source(page).getByText('ne répond plus'), 'the bar has room for its name alone').toBeHidden();
      await expect(source(page)).toHaveAccessibleName(/^Machine : atelier ne répond plus/);
    });

  test('On its side, the page of a machine shows its title and its state, and scrolls', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await pocket(page);
    const { state } = await start(page);
    await machine(page, 'atelier');
    await expect(title(page)).toBeInViewport({ ratio: 1 });
    expect(await unfit(page)).toEqual([]);
    const last = part(page, 'Lectures').getByRole('listitem').last();
    await last.scrollIntoViewIfNeeded();
    await expect(last).toBeInViewport({ ratio: 1 });
    state.offline = true;
    await poll(page);
    await title(page).scrollIntoViewIfNeeded();
    await expect(health(page).getByRole('status')).toBeInViewport({ ratio: 1 });
    await expect(retry(page)).toBeInViewport({ ratio: 1 });
    const [act, aside] = await Promise.all([retry(page), health(page).getByText('Sinon, nouvel essai automatique.')].map((one) => one.boundingBox()));
    expect(act!.x + act!.width, 'one line for the act and what comes without it').toBeLessThan(aside!.x);
  });

  for (const [width, height] of [[360, 780], [430, 932], [844, 390]])
    test(`At ${width} × ${height} the lists of a machine fit a finger, and the back button leads out of one step at a time`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await pocket(page);
      await start(page, { prepare: lists(2, 3) });
      await visit(page, 'Usine');
      await find(page, 'Accès par dépôt');
      const access = part(page, 'Accès');
      await expect(access.getByRole('heading')).toBeInViewport({ ratio: 1 });
      await expect(part(page, 'Terminaux').getByRole('listitem')).toHaveCount(2);
      const row = access.getByRole('button', { name: 'api · dépôt 2 sur 3' });
      expect(await unfit(page)).toEqual([]);
      await row.tap();
      const detail = access.getByRole('group', { name: 'Détail exact' });
      await expect(detail).toContainText('Pour identifier le dépôt, lance sur atelier :');
      await expect(detail.getByRole('heading')).toBeInViewport({ ratio: 1 });
      expect(await unfit(page), 'its detail').toEqual([]);
      await goBack(page);
      await expect(detail).toHaveCount(0);
      await expect(row).toBeFocused();
      await goBack(page);
      await expect(factory(page)).toBeVisible();
      await goBack(page);
      await expect(today(page)).toBeVisible();
    });

  test('A private list that leaves under a finger takes its place with it', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { prepare: lists(9, 30) });
    await machine(page, 'atelier');
    const row = part(page, 'Accès').getByRole('button', { name: 'api · dépôt 9 sur 30' });
    await row.scrollIntoViewIfNeeded();
    const height = async () => Math.round((await part(page, 'Travaux').boundingBox())!.height);
    const before = await height();
    const { x, y } = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: x + 60, y: y + 12 });
    await expect(pane(page)).toHaveAttribute('data-hand');
    chat.access.enabled = false;
    await poll(page);
    await expect(part(page, 'Accès')).toHaveCount(0);
    await expect(pane(page), 'the finger is still down').toHaveAttribute('data-hand');
    expect(await height()).toBe(before);
    await hand.up();
  });

  test('A list that the keys of the phone did not sign for is asked for again in its place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { holdRequest } = await start(page, { prepare: lists(2, 3) });
    const held = (['blockages', 'access'] as const).map((what) => holdRequest(what));
    await machine(page, 'atelier');
    for (const one of held) await expect.poll(one.waiting).toBe(true);
    for (const one of held) one.release('locked');
    for (const [name, act, count] of [['Terminaux', 'Relever à nouveau', 2], ['Accès', 'Vérifier à nouveau', 3]] as const) {
      const list = part(page, name);
      await expect(list.getByText('Téléphone verrouillé, rien n’est parti. Déverrouille-le, puis recommence.')).toBeVisible();
      await list.getByRole('button', { name: act }).tap();
      await expect(list.getByRole('listitem')).toHaveCount(count);
      await expect(list).not.toContainText('Téléphone verrouillé');
    }
  });

  test('Under a finger too, a work that waits in its terminal brings the terminals to the top', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { prepare: lists(9, 30), adjust: stuck });
    await machine(page, 'atelier');
    const terminals = part(page, 'Terminaux');
    await expect(terminals.getByRole('listitem')).toHaveCount(9);
    await work(page, 'Navigation au clavier').tap();
    await expect(terminals.getByRole('heading')).toBeFocused();
    await expect(terminals.getByRole('listitem')).toHaveCount(9);
    await expect.poll(() => under(page, 'Terminaux')).toBeLessThan(24);
  });

  test('A finger that stays on a work of a machine opens its menu, which leads to that work and back', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await machine(page, 'atelier');
    const row = work(page, 'Garder la session ouverte');
    await expect(row).toBeInViewport({ ratio: 1 });
    const { x, y } = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: x + 60, y: y + 12 });
    const sheet = page.getByRole('menu', { name: 'Garder la session ouverte' });
    await expect(sheet).toBeVisible();
    await hand.up();
    await expect(sheet.getByRole('menuitem')).toHaveText(['Lire et fusionner', 'Ouvrir la PR#247', 'Abandonner…']);
    await sheet.getByRole('menuitem').first().tap();
    await expect(sheet).toHaveCount(0);
    await expect(pane(page)).toHaveCount(0);
    await expect(opened(page)).toHaveText('Garder la session ouverte');
    await goBack(page);
    await expect(row).toBeFocused();
  });

  test('A work of a machine is suspended from its menu, over that page, and says so before it leaves', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { orders: [session(), { ...theme(), acts: ['suspend'] }] });
    await machine(page, 'atelier');
    const row = work(page, 'Thème sombre du site');
    await expect(row).toBeInViewport({ ratio: 1 });
    const { x, y } = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: x + 60, y: y + 12 });
    const lines = page.getByRole('menu', { name: 'Thème sombre du site' }).getByRole('menuitem');
    await expect(lines).toHaveText(['Ouvrir', 'Suspendre…', 'Abandonner…']);
    await hand.up();
    await lines.nth(1).tap();
    const ask = page.getByRole('alertdialog', { name: 'Suspendre « Thème sombre du site » ?' });
    await ask.getByLabel('Pourquoi').fill('Plus tard.');
    await ask.getByRole('button', { name: 'Suspendre', exact: true }).tap();
    await expect(ask).toHaveCount(0);
    await expect(row).toContainText('Suspendu');
    await expect(row).toHaveCount(0);
    await expect(title(page)).toBeFocused();
    expect(chat.factory.acted).toEqual([{ act: 'suspend', id: 'theme', reason: 'Plus tard.' }]);
  });

  test('The back button leads from a work to its machine, then to the day, then out of the app', { tag: '@flow' }, async ({ page }) => {
    await pocket(page, attic);
    await start(page);
    await visit(page, 'Usine');
    await find(page, 'grenier');
    await expect(title(page)).toBeFocused();
    for (const [words, , shows] of opens) {
      await work(page, words).tap();
      await shows(page);
      await goBack(page);
      await expect(work(page, words)).toBeFocused();
      await expect(work(page, words)).toBeInViewport({ ratio: 1 });
    }
    await goBack(page);
    await expect(today(page)).toBeVisible();
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
  });

  test('The back button leads from a machine to where its owner was, and not to it again', { tag: '@flow' }, async ({ page }) => {
    await pocket(page, attic);
    await start(page);
    await visit(page, 'Usine');
    await expect(factory(page)).toBeVisible();
    await find(page, 'grenier');
    await expect(title(page)).toBeFocused();
    await goBack(page);
    await expect(factory(page)).toBeVisible();
    await goBack(page);
    await expect(today(page)).toBeVisible();
  });

  test('A work deep in a long list is there on the way back', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { ...nothing, orders: crowd(11) });
    await machine(page, 'atelier');
    await part(page, 'Travaux').getByRole('button', { name: '3 autres' }).tap();
    await expect.poll(() => names(page)).toHaveLength(11);
    const last = work(page, (await names(page))[10]);
    await last.tap();
    await expect(opened(page)).toBeVisible();
    await goBack(page);
    await expect(last).toBeFocused();
    await expect(last).toBeInViewport({ ratio: 1 });
  });

  test('The ninth work, opened while a tenth one comes, is there on the way back', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, { ...nothing, orders: crowd(9) });
    await machine(page, 'atelier');
    await expect.poll(() => names(page)).toHaveLength(9);
    const ninth = work(page, (await names(page))[8]);
    await ninth.hover();
    await expect(pane(page)).toHaveAttribute('data-hand');
    chat.factory.orders = [...crowd(9), one('tva', 'building', 'Arrondir la TVA')];
    await expect.poll(() => names(page)).toHaveLength(10);
    await ninth.tap();
    await expect(opened(page)).toBeVisible();
    await goBack(page);
    await expect(ninth).toBeFocused();
    await expect(ninth).toBeInViewport({ ratio: 1 });
  });

  test('A message sent from the day that arrives late takes nobody away from the page of a machine', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { holdRequest } = await start(page);
    await field(page).fill('Où en est la vitrine ?');
    const sent = holdRequest('message');
    await page.locator('#main-pane [data-part=composer]').getByRole('button', { name: /^Envoyer/ }).tap();
    await expect.poll(sent.waiting).toBe(true);
    await machine(page, 'atelier');
    await expect(title(page)).toBeFocused();
    await field(page).focus();
    sent.pass();
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.endsWith(':pending')))).toBe(false);
    await expect(field(page)).toHaveValue('');
    await expect(pane(page)).toBeVisible();
  });

  test('A phone of macbook-work itself has one page for that name', { tag: '@flow' }, async ({ page }) => {
    await pocket(page, { phone_status: () => ({ paired: true, name: 'macbook-work' }) });
    await start(page);
    await expect((await menu(page)).getByRole('menuitem', { name: 'macbook-work' })).toHaveText(['macbook-workrépond']);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+k');
    const search = page.getByRole('dialog', { name: 'Rechercher' });
    await search.getByRole('searchbox').fill('macbook-work');
    await expect(search.getByRole('option', { name: 'macbook-work' })).toHaveCount(1);
  });

  test('From the page of another machine, the back button leads to its day', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await choose(page, 'macbook-work');
    await expect(title(page)).toHaveText('macbook-work');
    await goBack(page);
    await expect(today(page)).toBeVisible();
  });

  test('A machine is read again from its page, which says so', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { holdRequest } = await start(page);
    await machine(page, 'atelier');
    const reading = holdRequest('snapshot');
    await health(page).getByRole('button', { name: 'Lire à nouveau' }).tap();
    await expect(health(page).getByRole('button', { name: 'Lecture…' })).toBeVisible();
    reading.pass();
    await expect(health(page).getByRole('button', { name: 'Lire à nouveau' })).toBeVisible();
    await expect(page.locator('header [aria-live]')).toHaveText('Relevé actualisé');
  });

  test('A phone menu never offers to pair another phone', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    const lines = (await menu(page)).getByRole('menuitem');
    await expect(lines.filter({ hasText: 'Appairer un téléphone' })).toHaveCount(0);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Rechercher' });
    await dialog.getByRole('searchbox').fill('Appairer');
    await expect(dialog.getByRole('option', { name: 'Appairer un téléphone' })).toHaveCount(0);
  });
});

test('The menu of a machine offers to pair a phone on a computer, with the command and its guards', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const copied: string[] = [];
    (window as unknown as { copied: string[] }).copied = copied;
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: async (text: string) => void copied.push(text) },
    });
  });
  await start(page);
  await (await menu(page)).getByRole('menuitem', { name: 'Appairer un téléphone' }).click();
  const dialog = page.getByRole('dialog', { name: 'Appairer un téléphone' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('sur ce poste');
  await expect(dialog).toContainText('fleet phone pair');
  await expect(dialog).toContainText('une seule fois');
  await expect(dialog).toContainText('deux minutes');
  await expect(dialog).toContainText('même nombre');
  await dialog.getByRole('button', { name: 'Copier' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual(['fleet phone pair']);
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(source(page)).toBeFocused();

  await choose(page, 'macbook-work');
  await expect(title(page)).toHaveText('macbook-work');
  await (await menu(page)).getByRole('menuitem', { name: 'Appairer un téléphone' }).click();
  await expect(dialog).toContainText('sur macbook-work');
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);

  await page.keyboard.press('Control+k');
  const finder = page.getByRole('dialog', { name: 'Rechercher' });
  await finder.getByRole('searchbox').fill('Appairer');
  await finder.getByRole('option', { name: 'Appairer un téléphone' }).click();
  await expect(dialog).toBeVisible();
});
