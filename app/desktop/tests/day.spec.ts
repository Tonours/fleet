import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { FullOrder, OrderPhase } from '../src/factory';
import { beside, cause, day, every, guests, name, now, place, portal, put, renders, rule, search, subjects, type Subject } from './beside';
import { evidence, halts, order } from './factory';
import { enlarge, finger, goBack, large, pocket, small, unfit } from './phone';
import { about, afterWorkspaceResize, appWindow, awake, faint, finish, headline, here, moves, offered, poll, raw, request, scrolls, seedMessages, shapes, source, still, stopped, tinted, today, unmarked, viewSays, visit, type View } from './rig';
import { act, sheet } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const pane = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });
const title = (page: Page) => pane(page).getByRole('heading', { level: 1 });
const lead = (page: Page) => pane(page).locator('[data-part=lead]');
const group = (page: Page, name: string) => pane(page).getByRole('region', { name, exact: true });
/** A row, by the words that it holds. */
const work = (page: Page, words: string | RegExp) => pane(page).locator('[data-item]').filter({ hasText: words });
const factory = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });
/** The order whose sheet shows. */
const chosen = (page: Page) => sheet(page).getByRole('heading', { level: 1 });
/** The names of the rows, in their order. One that has left is between brackets. */
const names = (within: Locator) =>
  within.locator('[data-work]').evaluateAll((rows) =>
    rows.map((row) => {
      const name = row.querySelector('.font-medium')!.firstChild!.textContent!;
      return row.hasAttribute('data-left') ? `(${name})` : name;
    }),
  );
const heights = (within: Locator) => within.locator('[data-work]').evaluateAll((rows) => rows.map((row) => Math.round(row.getBoundingClientRect().top)));

/** How far each mark stands from the middle of the first line of its name. */
const offLine = (page: Page) =>
  pane(page).locator('.work > svg').evaluateAll((marks) =>
    marks.map((mark) => {
      const words = document.createRange();
      words.selectNodeContents(mark.nextElementSibling!.firstElementChild!);
      const [one, line] = [mark.getBoundingClientRect(), words.getClientRects()[0]];
      return Math.abs(one.top + one.height / 2 - (line.top + line.height / 2));
    }),
  );

const minute = 60_000;
const url = (repo: string, number: number) => `https://github.com/atelier/${repo}/pull/${number}`;
const pr = (repo: string, number: number, own = {}) => ({ number, url: url(repo, number), weakened: [] as string[], ...own });
const one = (id: string, phase: OrderPhase, title: string, project: string, own: Partial<FullOrder> = {}) => order(id, phase, now, { title, project, ...own });
const ready = (id: string, title: string, minutes: number, number: number, own: Partial<FullOrder> = {}) =>
  one(id, 'ready', title, 'portail', {
    who: 'owner', action: `merge ${url('portail', number)} on GitHub`, waitsSince: now - minutes * minute, pr: pr('portail', number), ...own,
  });
const stalled = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`';
const redirection = () => ready('redirection', 'Corriger la redirection après la connexion', 50, 251, { remarks: 1 });
const session = () => ready('session', 'Garder la session ouverte au changement d’onglet', 30, 247);
const contacts = () => one('contacts', 'checking', 'Importer les contacts', 'clients', { who: 'owner', action: stalled, hold: stalled, waitsSince: now - 20 * minute, pr: pr('clients', 88) });
const invoices = () => one('csv', 'reviewing', 'Exporter les factures en CSV', 'factures', { who: 'fleet', action: 'review.logic: round 2 runs', evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 2 runs' } }), pr: pr('factures', 93) });
const theme = () => one('theme', 'building', 'Thème sombre du site vitrine', 'vitrine');
const starting = () => one('double', 'building', 'Factures en double', 'factures', { who: 'owner', action: 'its agent is starting; if this lasts, look for a dialog in the pane of web-1' });

/** What three agents ask, one agent whose terminal says nothing any more, a PR that comes back and one to read. */
function morning() {
  const keyboard: Subject = { id: 't5', agent: 'navigation-au-clavier', project: 'portail', slug: 'navigation-au-clavier', said: 'Je lance les tests.' };
  const subjects = [{ ...portal, state: 'working' as const }, { ...guests, state: 'working' as const }, { ...search }, keyboard];
  put('silent', keyboard);
  return {
    subjects,
    // The daemon does not say them in the order of the wait.
    asks: [{ ...rule, minutes: 25 }, { ...cause, minutes: 45 }, { ...place, minutes: 3 }],
    adjust(board: Reading) {
      board.prs = {
        total: 1, read: 1, readAt: new Date(now).toISOString(),
        groups: [{ key: 'feedback', items: [{ repo: 'atelier/portail', number: 239, title: 'feat(droits): affiner les droits', fact: 'Changes requested', head: null, updatedAt: null, forYou: true }] }],
        requests: [{ repo: 'atelier/docs', number: 17, title: 'docs: corriger les exemples', author: 'camille', url: url('docs', 17), updatedAt: null }],
      } as never;
    },
  };
}
const nothing = {
  subjects: [] as Subject[],
  adjust: (board: Reading) => void (board.prs = { total: 0, read: 0, readAt: new Date(now).toISOString(), groups: [], requests: [] }),
};
type Setup = Partial<Parameters<typeof day>[1]>;
/** The window on its first page, with these orders. */
const start = (page: Page, orders: FullOrder[], { prepare, ...setup }: Setup = morning()) =>
  day(page, {
    ...nothing, ...setup, today: true,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail', 'clients', 'factures', 'vitrine'], orders });
      prepare?.(chat);
    },
  });
const all = () => [session(), contacts(), redirection(), invoices(), theme(), starting()];

const asked = 'On corrige la cause de la panne, ou on retire le test ?';

test('The window opens on what waits for its owner, sorted by what they do of it', { tag: '@flow' }, async ({ page }) => {
  await start(page, all());
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  await expect(title(page)).toBeFocused();
  await expect(title(page)).toHaveAccessibleDescription(asked);
  await expect(pane(page).locator('header')).toContainText('Mercredi 16 décembre, 08:45');
  await expect(pane(page).locator('header')).toContainText('Trois autres avancent sans toi');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 9 pour toi');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');

  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await expect(pane(page).getByRole('heading', { level: 2 }).filter({ hasNotText: asked })).toHaveText(['Répondre', 'Fusionner', 'Débloquer', 'Relectures', 'Sans toi']);
  expect(await names(group(page, 'Répondre'))).toEqual(['Droits des invites', 'Filtres de recherche']);
  expect(await names(group(page, 'Fusionner'))).toEqual(['Corriger la redirection après la connexion', 'Garder la session ouverte au changement d’onglet']);
  expect(await names(group(page, 'Débloquer'))).toEqual(['Importer les contacts', 'Navigation au clavier']);
  expect(await names(group(page, 'Relectures'))).toEqual(['Affiner les droits', 'Corriger les exemples']);
  expect(await names(group(page, 'Sans toi'))).toEqual(['Exporter les factures en CSV', 'Thème sombre du site vitrine', 'Factures en double']);
  await expect(work(page, 'Corriger la redirection')).toHaveText(/portail\u00a0#251depuis 50 minIl ne manque que ta fusion\. 1 remarque à lire\./);
});

test('A row opens the page of its work, and leaving that page gives it back', { tag: '@flow' }, async ({ page }) => {
  // On macOS, WebKit does not give the focus to a button that is pressed.
  await page.addInitScript(() => addEventListener('mousedown', (e) => e.preventDefault()));
  await start(page, all());
  const opens: [string, () => Promise<void>][] = [
    ['Importer les contacts', async () => {
      await expect(chosen(page)).toHaveText(/Importer les contacts/);
      await expect(sheet(page)).toContainText(/Fleet a réveillé .* trois fois.*rien de nouveau/);
    }],
    ['Navigation au clavier', () => expect(name(page)).toHaveText('Navigation au clavier')],
    ['Affiner les droits', () => expect(page.locator('main :focus')).toContainText('affiner les droits')],
    ['Corriger les exemples', () => expect(page.locator('main :focus')).toContainText('corriger les exemples')],
    ['Thème sombre du site vitrine', () => expect(chosen(page)).toHaveText(/Thème sombre du site vitrine/)],
  ];
  for (const [words, shows] of opens) {
    await work(page, words).click();
    await expect(here(page)).toHaveText(new RegExp(`^${words}`));
    await shows();
    await expect(pane(page)).toBeHidden();
    // The sheet of an order is left at once. Elsewhere, one press closes what a page has opened, the next one leaves it.
    if (await sheet(page).count()) await page.keyboard.press('Escape');
    else
      await expect(async () => {
        await page.keyboard.press('Escape');
        await expect(pane(page)).toBeVisible({ timeout: 100 });
      }).toPass();
    await expect(work(page, words)).toBeFocused();
  }
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
});

test('Another question opens in the day, and the one that was open takes its row back', { tag: '@flow' }, async ({ page }) => {
  await start(page, all());
  await work(page, 'Droits des invites').click();
  await expect(pane(page)).toBeVisible();
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  await expect(title(page)).toBeFocused();
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  expect(await names(group(page, 'Répondre'))).toEqual(['Reparer la ci', 'Filtres de recherche']);

  await awake(page);
  await lead(page).getByRole('radio').first().check();
  await work(page, 'Reparer la ci').click();
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await work(page, 'Droits des invites').click();
  await expect(lead(page).getByRole('radio').first()).toBeChecked();
});

test('A question whose deadline is near stands open before a longer wait', { tag: '@flow' }, async ({ page }) => {
  const { adjust, ...setup } = morning();
  await start(page, all(), {
    ...setup,
    adjust(board) {
      adjust(board);
      Object.assign(board.needsYou.questions.items.find(({ id }) => id === place.id)!, { priority: 0, priorityReason: 'deadline', deadline: now + 30 * minute });
    },
  });
  await expect(title(page)).toHaveAccessibleDescription('On met les filtres au-dessus de la liste, ou à gauche ?');
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  await expect.poll(() => names(group(page, 'Répondre'))).toEqual(['Reparer la ci', 'Droits des invites']);
});

test('What waits next opens once the owner has answered, and the counts follow', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, all());
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('1');
  await expect(lead(page).getByRole('radio').first()).toBeChecked();
  expect(chat.decisions.calls).toHaveLength(0);
  const reading = holdRequest('snapshot');
  await page.keyboard.press('Enter');
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  expect(chat.decisions.calls).toHaveLength(1);
  await expect(title(page)).toHaveText('Huit travaux t’attendent, dont deux questions');
  await expect(title(page)).toBeFocused();
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 8 pour toi');
  expect(await names(group(page, 'Répondre'))).toEqual(['Filtres de recherche']);
  await expect(work(page, 'Reparer la ci')).toContainText('Ta réponse est partie');
  await expect(lead(page).getByRole('radio', { checked: true })).toHaveCount(0);
  reading.release('timeout');
  await poll(page);
  await expect(work(page, 'Reparer la ci')).toContainText('En cours');
  await expect(title(page)).toHaveText('Huit travaux t’attendent, dont deux questions');
  expect(await names(group(page, 'Sans toi'))).toEqual(['Exporter les factures en CSV', 'Thème sombre du site vitrine', 'Factures en double', 'Reparer la ci']);
});

test('Without a question, the longest wait stands at the top with what its owner does of it', { tag: '@flow' }, async ({ page }) => {
  await start(page, all(), nothing);
  await expect(title(page)).toHaveText('Trois travaux t’attendent');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  const named = lead(page).getByRole('heading', { level: 2 });
  await expect(named).toContainText('Corriger la redirection après la connexion');
  await expect(named, 'as in its row').toHaveCSS('font-size', '14px');
  await expect(lead(page)).toContainText('Il ne manque que ta fusion. 1 remarque à lire.');
  await expect(lead(page)).toContainText('Puis Garder la session ouverte au changement d’onglet et Importer les contacts');
  await expect(work(page, 'Corriger la redirection')).toHaveCount(0);
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(chosen(page)).toHaveText(/Corriger la redirection/);
  await page.keyboard.press('0');
  await lead(page).getByRole('button', { name: 'Lire et fusionner' }).click();
  await expect(act(page).getByRole('heading')).toHaveText('Prêt à fusionner');
});

test('An outage comes before all, and holds the works that start again by themselves', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const gone = { ...halts(), waitsSince: now - 8 * minute };
  const { chat } = await start(page, [session(), contacts(), invoices(), { ...theme(), ...gone }, { ...starting(), ...gone }]);
  await expect(title(page)).toHaveText('Une panne et huit travaux t’attendent');
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  await expect(lead(page)).toContainText(/La commande de Fleetdepuis 8 minElle ne se lance plus\u00a0: deux travaux l’attendent\./);
  expect(await names(group(page, 'Répondre'))).toEqual(['Reparer la ci', 'Droits des invites', 'Filtres de recherche']);
  const halted = group(page, 'À l’arrêt');
  await expect(halted).toContainText('Deux travaux attendent la commande de Fleet et repartiront seuls avec elle.');
  expect(await names(halted)).toEqual(['Thème sombre du site vitrine', 'Factures en double']);

  await work(page, 'Droits des invites').click();
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  await expect(title(page)).toHaveText('Une panne et huit travaux t’attendent');
  await work(page, 'Thème sombre').click();
  await expect(act(page)).toContainText('Cet ordre attend la commande de Fleet.');

  chat.factory.orders = [session(), contacts(), invoices(), theme(), starting()];
  await visit(page, 'Aujourd’hui');
  await page.clock.runFor(21_000);
  await expect(title(page)).toHaveText('Huit travaux t’attendent, dont trois questions');
  await expect(halted).toHaveCount(0);
});

test('From an outage, Enter leads to what puts the command of Fleet back', { tag: '@flow' }, async ({ page }) => {
  await start(page, [{ ...theme(), ...halts() }], nothing);
  await expect(title(page)).toHaveText('Une panne t’attend');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 1 pour toi');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(factory(page).getByRole('heading', { level: 2, name: 'La commande de Fleet ne se lance plus' })).toBeVisible();
});

test('From an outage, the digits lead to the spaces, never to an answer that does not show', { tag: '@flow' }, async ({ page }) => {
  await start(page, [{ ...theme(), ...halts() }]);
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('2');
  await expect(here(page)).toHaveText(/^Usine/);
  await page.keyboard.press('0');
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^Fleet/);
  await expect(request(page).getByRole('radio').first()).toBeVisible();
  await expect(request(page).getByRole('radio', { checked: true })).toHaveCount(0);
});

test('A question that leaves while an outage comes first takes nothing from it, nor from the next one', { tag: '@flow' }, async ({ page }) => {
  const { asks, chat } = await start(page, [{ ...theme(), ...halts() }], told());
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  expect(await names(group(page, 'Répondre'))).toEqual(['Reparer la ci', 'Droits des invites', 'Filtres de recherche']);
  asks.splice(asks.findIndex(({ id }) => id === cause.id), 1);
  await poll(page);
  await expect.poll(() => names(group(page, 'Répondre'))).toEqual(['Droits des invites', 'Filtres de recherche']);
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  // Its owner never had it before them: there is no answer to tell lost.
  chat.factory.orders = [theme()];
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
});

test('An outage that comes leaves the answer that its owner has begun', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told());
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('2');
  await expect(lead(page).getByRole('radio').nth(1)).toBeChecked();
  chat.factory.orders = gone();
  await expect(title(page)).toHaveText(/^Une panne et /);
  await expect(page.locator('#notices')).toContainText('La commande de Fleet ne se lance plus');
  await expect(lead(page).getByRole('radio').nth(1)).toBeChecked();
  // Once they come back to it, the day opens on what holds the others.
  await page.keyboard.press('Escape');
  await page.keyboard.press('p');
  await page.keyboard.press('0');
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  await expect(page.locator('#notices')).toHaveText('');
});

test('While a question stands open under a hand, an outage is told once', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told());
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  chat.factory.orders = gone();
  await expect(title(page)).toHaveText(/^Une panne et /);
  await expect(page.locator('#notices')).toContainText('La commande de Fleet ne se lance plus');
  await expect(more(page)).toHaveCount(0);
});

test('An owner who comes back to the app after half an hour finds the outage first', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, all(), told());
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  chat.factory.orders = gone();
  await expect(page.locator('#notices')).toContainText('La commande de Fleet ne se lance plus');
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(30 * minute);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
  await expect(lead(page)).toHaveAccessibleName('À réparer');
  await expect(page.locator('#notices')).toHaveText('');
});

test('With nothing that waits, the day says so and offers to write a work', { tag: '@flow' }, async ({ page }) => {
  await start(page, [invoices(), theme(), starting()], nothing);
  await expect(title(page)).toHaveText('Rien ne t’attend');
  await expect(pane(page).locator('header')).toContainText('Trois travaux avancent sans toi');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui rien pour toi');
  expect(await names(pane(page))).toEqual(['Exporter les factures en CSV', 'Thème sombre du site vitrine', 'Factures en double']);
  await lead(page).getByRole('button', { name: 'Nouveau travail' }).click();
  await expect(factory(page).getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
});

test('Every key of the day leads somewhere, and Escape comes back from it', { tag: '@flow' }, async ({ page }) => {
  await start(page, all());
  const focus = page.locator(':focus');
  const row = pane(page).locator('[data-item]');
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('2');
  await expect(lead(page).getByRole('radio').nth(1)).toBeChecked();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();

  await page.keyboard.press('j');
  await expect(row.first()).toBeFocused();
  await page.keyboard.press('j');
  await page.keyboard.press('ArrowDown');
  await expect(row.nth(2)).toBeFocused();
  await page.keyboard.press('k');
  await expect(row.nth(1)).toBeFocused();
  await page.keyboard.press('End');
  await expect(row.last()).toBeFocused();
  await page.keyboard.press('Home');
  await expect(row.first()).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();

  await page.keyboard.press('/');
  await expect(page.locator('[data-part=composer] textarea')).toBeFocused();
  await expect(pane(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();

  await page.keyboard.press('f');
  await expect(here(page)).toHaveText(/^Fleet/);
  await expect(headline(page)).toBeFocused();
  await expect(request(page).getByRole('radio').nth(1)).toBeChecked();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
  for (const [key, name] of [['p', 'Mes PR'], ['r', 'Reviews'], ['u', 'Usine']]) {
    await page.keyboard.press(key);
    await expect(here(page)).toHaveText(new RegExp(`^${name}`));
    await expect(focus).toHaveCount(1);
    await page.keyboard.press(key === 'r' ? 'a' : '0');
    await expect(pane(page)).toBeVisible();
    await expect(title(page)).toBeFocused();
  }
});

test('A row deep in the day is where it was once its page is left', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 560 });
  await start(page, all());
  await expect(title(page)).toBeFocused();
  // The question takes its height once it is read.
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  const deep = work(page, 'Factures en double');
  await deep.scrollIntoViewIfNeeded();
  const at = (await deep.boundingBox())!.y;
  await deep.click();
  await expect(chosen(page)).toHaveText(/Factures en double/);
  await page.keyboard.press('Escape');
  await expect(deep).toBeFocused();
  await expect.poll(async () => (await deep.boundingBox())?.y).toBe(at);
  for (const key of ['0', 'Escape']) {
    await page.keyboard.press('j');
    await page.keyboard.press('End');
    await expect(deep).toBeFocused();
    await expect(title(page)).not.toBeInViewport();
    await page.keyboard.press(key);
    await expect(title(page)).toBeFocused();
    await expect(title(page)).toBeInViewport({ ratio: 1 });
  }
});

const more = (page: Page) => pane(page).locator('[data-part=more]');
/** The orders come at once, as soon as the daemon has them. */
const told = ({ prepare, ...setup }: Setup = morning()): Setup => ({
  ...setup,
  prepare(chat) {
    chat.factory.follows = true;
    prepare?.(chat);
  },
});
const drawn = (page: Page) => page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
/** The orders come once the test lets them. */
function late({ prepare, ...setup }: Setup = morning()) {
  let answers!: () => void;
  const read = new Promise<void>((done) => (answers = done));
  return {
    answers,
    setup: {
      ...setup,
      prepare(chat) {
        const { handle } = chat.factory;
        chat.factory.handle = async (asked) => (await read, handle(asked));
        prepare?.(chat);
      },
    } satisfies Setup,
  };
}
/** One order was merged, and another one can be. */
const later = () => [session(), contacts(), invoices(), { ...theme(), ...ready('theme', theme().title!, 0, 260), project: 'vitrine' }, starting()];

test('A row that moved while its page was read comes into view, and without it the day is back at its title', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 560 });
  const { chat } = await start(page, all(), told());
  const comesBack = async (words: string, orders: FullOrder[], waits: number) => {
    await work(page, words).click();
    await expect(chosen(page)).toHaveText(new RegExp(words));
    chat.factory.orders = orders;
    await expect(today(page)).toHaveAccessibleName(`Aujourd’hui ${waits} pour toi`);
    await page.keyboard.press('0');
    await expect(pane(page)).toBeVisible();
  };
  const mergeable = ready('double', 'Factures en double', 90, 94);
  await comesBack('Factures en double', [...all().slice(0, -1), mergeable], 10);
  await expect(work(page, 'Factures en double')).toBeFocused();
  await expect(work(page, 'Factures en double')).toBeInViewport({ ratio: 1 });
  await comesBack('Thème sombre', [session(), contacts(), invoices(), mergeable], 9);
  await expect(title(page)).toBeFocused();
  await expect(title(page)).toBeInViewport({ ratio: 1 });
});

test('Nothing is counted until the orders are read, and a day that lacks them says so', { tag: '@flow' }, async ({ page }) => {
  const { answers, setup } = late();
  const { chat } = await start(page, all(), setup);
  await expect(title(page)).toHaveText('Lecture de la journée…');
  await expect(pane(page).locator('[data-part=ghost]')).toBeVisible();
  await expect(pane(page).locator('[data-work], [data-part=lead], [data-part=alone]')).toHaveCount(0);
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui lecture…');
  chat.factory.failure = 'timeout';
  answers();
  await expect(title(page)).toHaveText('Six travaux t’attendent, dont trois questions');
  await expect(pane(page)).toContainText('Il manque les ordres à cette page.');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 6 pour toi');
});

test('Until the day is read, no key acts on what does not show yet', { tag: '@flow' }, async ({ page }) => {
  const { answers, setup } = late();
  await start(page, all(), setup);
  // The question is there long before the orders.
  await page.keyboard.press('f');
  await expect(request(page).getByRole('radio').first()).toBeVisible();
  await page.keyboard.press('0');
  await expect(title(page)).toHaveText('Lecture de la journée…');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^Fleet/);
  await expect(request(page).getByRole('radio').first()).toBeVisible();
  await expect(request(page).getByRole('radio', { checked: true })).toHaveCount(0);
  answers();
  await page.keyboard.press('0');
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
});

test('Until the day is read, Enter opens no work that does not show yet', { tag: '@flow' }, async ({ page }) => {
  await start(page, all(), late({ ...morning(), asks: [] }).setup);
  await expect(title(page)).toHaveText('Lecture de la journée…');
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=composer] textarea')).toBeFocused();
  await expect(pane(page)).toBeVisible();
});

test('Without its orders nor anything else, the day says it of this reading alone', { tag: '@flow' }, async ({ page }) => {
  await start(page, all(), { ...nothing, prepare: ({ factory }) => void (factory.failure = 'timeout') });
  await expect(title(page)).toHaveText('Rien ne t’attend dans ce relevé');
});

test('A day whose orders could not be read again does not promise that nothing waits', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, [invoices()], told(nothing));
  await expect(title(page)).toHaveText('Rien ne t’attend');
  Object.assign(chat.factory, { failure: 'timeout', orders: [theme()] });
  await expect(title(page)).toHaveText('Rien ne t’attend dans ce relevé');
  expect(await names(pane(page))).toEqual(['Exporter les factures en CSV']);
});

test('An outage stays where it stands, with the hour of its list, when that list could not be read again', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, [{ ...theme(), ...halts(), waitsSince: now - 8 * minute }], told(nothing));
  await expect(title(page)).toHaveText('Une panne t’attend');
  Object.assign(chat.factory, { failure: 'timeout', orders: [theme()] });
  await expect(pane(page)).toContainText('Les ordres de cette page datent de 08:45.');
  await expect(title(page)).toHaveText('Une panne t’attend');
  await expect(lead(page)).toHaveAccessibleName('À réparer');
});

test('Orders that Fleet no longer gives are not counted, nor told', { tag: '@flow' }, async ({ page }) => {
  const { chat, options } = await start(page, all(), told());
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  Object.assign(chat.factory, { failure: 'timeout', orders: [theme()] });
  await expect(pane(page)).toContainText('Les ordres de cette page datent');
  options.refuse = true;
  await poll(page);
  await offered(page, ['Fleet', 'Mes PR', 'Reviews']);
  await expect(title(page)).toHaveText('Six travaux t’attendent, dont trois questions');
  await expect(work(page, 'Corriger la redirection')).toHaveCount(0);
  await expect(pane(page)).not.toContainText('Les ordres de cette page');
});

test('The hour of the day is the one of its last reading, even when nothing has changed', { tag: '@flow' }, async ({ page }) => {
  // Its conversation is not on the page: nothing there has scrolled.
  await page.setViewportSize({ width: 900, height: 900 });
  await page.clock.install({ time: now });
  const { adjust, ...setup } = morning();
  let at = now;
  await start(page, all(), { ...setup, adjust: (board) => (adjust(board), void (board.at = new Date(at).toISOString())) });
  await expect(pane(page).locator('header')).toContainText('Mercredi 16 décembre, 08:45');
  at += 15 * minute;
  await page.clock.runFor(6_000);
  await expect(pane(page).locator('header')).toContainText('Mercredi 16 décembre, 09:00');
});

test('Without orders too, how long a work waits is told by the clock of Fleet', { tag: '@flow' }, async ({ page }) => {
  const { adjust, ...setup } = morning();
  await start(page, [], {
    ...setup,
    prepare: ({ factory }) => void (factory.enabled = false),
    // Ten minutes ahead of this window.
    adjust: (board) => (adjust(board), void (board.at = new Date(now + 10 * minute).toISOString())),
  });
  await expect(work(page, 'Droits des invites')).toContainText('depuis 35 min');
});

test('Once Fleet takes no orders any more, its clock still tells how long a work waits', { tag: '@flow' }, async ({ page }) => {
  const { adjust, ...setup } = morning();
  let ahead = 0;
  const { options } = await start(page, all(), { ...setup, adjust: (board) => (adjust(board), void (board.at = new Date(now + ahead * minute).toISOString())) });
  await expect(work(page, 'Droits des invites')).toContainText('depuis 25 min');
  options.refuse = true;
  await poll(page);
  await offered(page, ['Fleet', 'Mes PR', 'Reviews']);
  ahead = 10;
  await poll(page);
  await expect(work(page, 'Droits des invites')).toContainText('depuis 35 min');
});

test('A Fleet that takes no orders lacks none of them', { tag: '@flow' }, async ({ page }) => {
  await start(page, [], { ...morning(), prepare: ({ factory }) => void (factory.enabled = false) });
  await expect(title(page)).toHaveText('Six travaux t’attendent, dont trois questions');
  await offered(page, ['Fleet', 'Mes PR', 'Reviews']);
  await expect(pane(page).locator('[data-part=top]')).not.toContainText(/Connexion|ordres/);
});

test('An enlarged picture gives the focus back in sight, when a line came over the day meanwhile', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 560 });
  const { adjust, ...setup } = morning();
  let paused = false;
  await start(page, all(), {
    ...setup,
    asks: [{ ...place, renders: await renders(page) }],
    adjust: (board) => (adjust(board), void (board.paused = paused)),
  });
  const picture = lead(page).getByRole('button', { name: 'Agrandir · À gauche de la liste' });
  await picture.evaluate((el) => el.scrollIntoView({ block: 'end' }));
  await picture.click();
  await expect(page.getByRole('dialog', { name: 'À gauche de la liste' })).toBeVisible();
  paused = true;
  await poll(page);
  await expect(page.locator('[data-part=strip]')).toContainText('Fleet est en pause');
  await page.keyboard.press('Escape');
  await expect(picture).toBeFocused();
  await expect(picture).toBeInViewport({ ratio: 1 });
});

test('A question that stands open in the day takes nothing from the conversation', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1254, height: 776 });
  await start(page, all(), { ...morning(), asks: [{ ...rule, minutes: 45 }] });
  await expect(lead(page)).toContainText('Seulement son équipe');
  const side = async (part: string) => (await page.locator(`#main-pane [data-part=${part}]:visible`).boundingBox())!;
  /** From what stands over the conversation to the field. */
  const room = async () => (await side('composer')).y - (await side('opening').then(({ y, height }) => y + height));
  await expect.poll(room).toBeGreaterThan(500);
});

test('Under the pointer no row moves, and what comes is counted until it leaves', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told());
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  const before = await names(pane(page));
  await work(page, 'Importer les contacts').hover();
  await expect(work(page, 'Importer les contacts')).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await drawn(page);
  const places = await heights(pane(page));
  chat.factory.orders = later();
  await expect(more(page)).toHaveText('1 travail de plus');
  await expect(more(page).locator('[data-tone]')).toHaveAttribute('data-tone', 'attention');
  await expect(pane(page).locator('[data-part=alone]')).toHaveText('Deux autres avancent sans toi');
  const left = ['Corriger la redirection après la connexion', 'Thème sombre du site vitrine'];
  await expect.poll(() => names(pane(page))).toEqual(before.map((name) => (left.includes(name) ? `(${name})` : name)));
  expect(await heights(pane(page))).toEqual(places);
  await expect(work(page, 'Corriger la redirection')).toContainText('N’attend plus');
  await expect(work(page, 'Corriger la redirection')).toHaveCSS('opacity', '0.55');
  await expect(work(page, 'Garder la session')).toHaveCSS('opacity', '1');
  await expect(work(page, 'Thème sombre')).toContainText('Il ne manque que ta fusion.');
  // The count is the one of the rows that still wait, with the one that has none yet.
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  await title(page).hover();
  await expect.poll(() => names(group(page, 'Fusionner'))).toEqual(['Garder la session ouverte au changement d’onglet', 'Thème sombre du site vitrine']);
  await expect(more(page)).toHaveCount(0);
});

test('A pen over the list holds it as the pointer does', { tag: '@flow' }, async ({ page }) => {
  // A page that scrolls under a pen moves the pointer of a mouse too.
  await page.setViewportSize({ width: 1280, height: 1100 });
  const { chat } = await start(page, all(), told());
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
  const pen = await page.context().newCDPSession(page);
  const over = async (what: Locator) => {
    const { x, y } = (await what.boundingBox())!;
    await pen.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: x + 40, y: y + 10, pointerType: 'pen' });
  };
  await over(work(page, 'Importer les contacts'));
  await drawn(page);
  const places = await heights(pane(page));
  chat.factory.orders = later();
  await expect(more(page)).toHaveText('1 travail de plus');
  expect(await heights(pane(page))).toEqual(places);
  await over(title(page));
  await expect(more(page)).toHaveCount(0);
});

test('A press on what came since makes the list again, and the focus stays on the day', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, all(), told());
  await expect(work(page, 'Droits des invites')).toBeVisible();
  await page.keyboard.press('j');
  await expect(work(page, 'Droits des invites')).toBeFocused();
  chat.factory.orders = later();
  await expect(more(page)).toBeVisible();
  // The press does it by itself: no time goes by any more.
  await page.clock.pauseAt(now + minute);
  await more(page).click();
  await expect.poll(() => names(group(page, 'Fusionner'))).toEqual(['Garder la session ouverte au changement d’onglet', 'Thème sombre du site vitrine']);
  await expect(title(page)).toBeFocused();
});

test('A mouse that stays on a row opens its page, and its right button has the menu of the browser', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await start(page, all());
  const row = work(page, 'Importer les contacts');
  const leaves = (pointerType: string) =>
    row.evaluate((el, pointerType) => el.dispatchEvent(new PointerEvent('contextmenu', { pointerType, bubbles: true, cancelable: true })), pointerType);
  expect(await leaves('mouse')).toBe(true);
  expect(await leaves('touch')).toBe(false);
  await row.hover();
  await page.mouse.down();
  await page.clock.runFor(2_000);
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.mouse.up();
  await expect(chosen(page)).toHaveText(/Importer les contacts/);
});

test('The keyboard holds the list too, until it leaves it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told());
  await expect(work(page, 'Droits des invites')).toBeVisible();
  await page.keyboard.press('j');
  chat.factory.orders = later();
  await expect(more(page)).toBeVisible();
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  await expect(work(page, 'Corriger la redirection')).toBeFocused();
  // It is pale since it left, its ring is not.
  await expect(work(page, 'Corriger la redirection')).toContainText('N’attend plus');
  expect(await unmarked(page)).toEqual([]);
  await expect(work(page, 'Corriger la redirection')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
  await expect.poll(() => names(group(page, 'Fusionner'))).toEqual(['Garder la session ouverte au changement d’onglet', 'Thème sombre du site vitrine']);
});

test('The question that comes next opens over its own row, which stays under the hand', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, all());
  await expect(lead(page).getByRole('radio').first()).toBeVisible();
  await expect(title(page)).toBeFocused();
  const sent = holdRequest('answer');
  await page.keyboard.press('1');
  await page.keyboard.press('Enter');
  await expect.poll(sent.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await page.keyboard.press('j');
  const row = work(page, 'Droits des invites');
  await expect(row).toBeFocused();
  await drawn(page);
  const [rows, places] = [await names(pane(page)), await heights(pane(page))];
  sent.pass();
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  expect(chat.decisions.calls).toHaveLength(1);
  await expect(row).toBeFocused();
  expect(await names(pane(page))).toEqual(rows);
  expect(await heights(pane(page))).toEqual(places);
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
  await expect.poll(() => names(group(page, 'Répondre'))).toEqual(['Filtres de recherche']);
});

test('An agent that asks something else once it has its answer adds no row under a hand', { tag: '@flow' }, async ({ page }) => {
  const again = { ...cause, id: 'again', text: 'On garde aussi l’ancienne page des tarifs ?', minutes: 40 };
  const { holdRequest } = await start(page, all(), { ...morning(), asks: [{ ...cause, minutes: 45 }, again, { ...rule, minutes: 25 }] });
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  const sent = holdRequest('answer');
  await page.keyboard.press('1');
  await page.keyboard.press('Enter');
  await expect.poll(sent.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await page.keyboard.press('j');
  await expect(work(page, 'Droits des invites')).toBeFocused();
  await drawn(page);
  const [rows, places] = [await names(pane(page)), await heights(pane(page))];
  sent.pass();
  await expect(lead(page)).toContainText(again.text);
  expect(await names(pane(page))).toEqual(rows);
  expect(await heights(pane(page))).toEqual(places);
  await expect(work(page, 'Droits des invites')).toBeFocused();
});

test('A question that comes under a hand is counted, and takes the top once the hand has left', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [] });
  await expect(title(page)).toHaveText('Six travaux t’attendent');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  const places = await heights(pane(page));
  asks.push({ ...cause, minutes: 1 });
  await poll(page);
  await expect(title(page)).toHaveText('Sept travaux t’attendent, dont une question');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  expect(await heights(pane(page))).toEqual(places);
  await title(page).hover();
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
});

test('A question that comes and leaves under a hand is not told lost: its owner never had it before them', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [] });
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  asks.push({ ...cause, minutes: 1 });
  await poll(page);
  await expect(title(page)).toHaveText('Sept travaux t’attendent, dont une question');
  asks.pop();
  await poll(page);
  await expect(title(page)).toHaveText('Six travaux t’attendent');
  await title(page).hover();
  await expect(pane(page)).not.toHaveAttribute('data-hand');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
});

test('A question that comes under a hand does not go before an outage that follows it', { tag: '@flow' }, async ({ page }) => {
  const { asks, chat } = await start(page, all(), told({ ...morning(), asks: [] }));
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  asks.push({ ...cause, minutes: 1 });
  await poll(page);
  await expect(more(page)).toHaveText('1 travail de plus');
  chat.factory.orders = gone();
  await expect(more(page)).toHaveText('1 panne et 1 travail de plus');
  await expect(page.locator('#notices')).toHaveText('');
  await title(page).hover();
  await expect(lead(page)).toHaveAccessibleName('À réparer');
});

test('While the list holds a question back, the digits lead to the spaces', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [] });
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await expect(title(page)).toBeFocused();
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  asks.push({ ...cause, minutes: 1 });
  await poll(page);
  await expect(more(page)).toBeVisible();
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^Fleet/);
  await expect(request(page).getByRole('radio').first()).toBeVisible();
  await expect(request(page).getByRole('radio', { checked: true })).toHaveCount(0);
});

test('A hand on the list shows no digit of the answers, and stays there when a press slides off its row', { tag: '@flow' }, async ({ page }) => {
  await start(page, all());
  const digit = lead(page).locator('[data-part=choice-key]').first();
  await expect(digit).toBeVisible();
  await page.keyboard.press('/');
  await expect(digit).toBeHidden();
  await work(page, 'Importer les contacts').hover();
  await expect(pane(page)).toHaveAttribute('data-hand');
  await expect(digit).toBeHidden();
  await page.mouse.down();
  await work(page, 'Navigation au clavier').hover();
  await page.mouse.up();
  await expect(pane(page)).toHaveAttribute('data-hand');
});

test('A question that leaves before its answer makes way for what comes next', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [] });
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await title(page).hover();
  asks.push({ ...cause, minutes: 1 });
  await poll(page);
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  asks.pop();
  await poll(page);
  await expect(title(page)).toHaveText('Six travaux t’attendent');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await expect(page.getByText('Cette question n’attend plus ta réponse', { exact: false })).toHaveCount(0);
});

test('A question that leaves under the pointer says so, then goes once the pointer has', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [{ ...cause, minutes: 1 }] });
  await lead(page).getByRole('heading', { name: asked }).hover();
  asks.pop();
  await poll(page);
  await expect(lead(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(lead(page).getByRole('button', { name: 'Fermer' })).toBeVisible();
  await title(page).hover();
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
});

test('A question that left before its owner opens it is told, and no other one takes its place', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [{ ...cause, minutes: 45 }, { ...rule, minutes: 1 }] });
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('besoin de la même règle');
  await expect(page.getByRole('option')).toHaveCount(1);
  asks.pop();
  await poll(page);
  // The search stands over it: only what it says can be read.
  await expect(page.locator('nav[aria-label="Travaux ouverts"] [data-tab=day]')).toContainText('7');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('option')).toHaveCount(0);
  await expect(lead(page).getByRole('heading', { name: asked })).toHaveCount(0);
  await expect(lead(page)).toContainText('Cette question n’attend plus ta réponse');
});

test('A question that leaves with an answer half written keeps it in sight', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [{ ...cause, minutes: 1 }] });
  await lead(page).getByRole('radio').first().check();
  await title(page).hover();
  await title(page).focus();
  asks.pop();
  await poll(page);
  await poll(page);
  await expect(lead(page)).toContainText('Cette question n’attend plus ta réponse');
  await expect(lead(page)).toContainText('Brouillon conservé');
  await awake(page);
  await lead(page).getByRole('button', { name: 'Fermer' }).click();
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
});

test('A question that its owner opens from the search takes the top at once, even under a hand', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await start(page, all());
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  // The hand has no time to leave.
  await page.clock.pauseAt(now + minute);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('besoin de la même règle');
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  await expect(pane(page)).toHaveAttribute('data-hand');
  await expect.poll(() => names(group(page, 'Répondre'))).toEqual(['Reparer la ci', 'Filtres de recherche']);
});

test('A question that came under a hand is no longer counted once its owner opens it', { tag: '@flow' }, async ({ page }) => {
  const { asks } = await start(page, all(), { ...morning(), asks: [{ ...cause, minutes: 45 }] });
  await expect(lead(page).getByRole('heading', { name: asked })).toBeVisible();
  await page.clock.install({ time: now });
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  asks.push({ ...rule, minutes: 1 });
  await poll(page);
  await expect(more(page)).toHaveText('1 travail de plus');
  await page.clock.pauseAt(now + 10 * minute);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('besoin de la même règle');
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  await expect(pane(page)).toHaveAttribute('data-hand');
  await expect(more(page)).toHaveCount(0);
});

test('Under a hand, what comes next is a work that still waits', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told(nothing));
  await expect(lead(page)).toContainText('Puis Garder la session ouverte au changement d’onglet et Importer les contacts');
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  chat.factory.orders = all().slice(1);
  await expect.poll(() => names(group(page, 'Fusionner'))).toEqual(['(Garder la session ouverte au changement d’onglet)']);
  await expect(lead(page).getByText(/^Puis /)).toHaveText('Puis Importer les contacts');
});

test('An outage that comes under a hand is counted, and one that ends keeps its place', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, all(), told(nothing));
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  const places = await heights(pane(page));
  chat.factory.orders = [session(), contacts(), redirection(), invoices(), { ...theme(), ...halts(), waitsSince: now - 8 * minute }, starting()];
  await expect(title(page)).toHaveText('Une panne et trois travaux t’attendent');
  await expect(more(page)).toHaveText('1 panne de plus');
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
  expect(await heights(pane(page))).toEqual(places);
  await more(page).click();
  await expect(lead(page)).toHaveAccessibleName('À réparer');

  await work(page, 'Importer les contacts').hover();
  await drawn(page);
  const then = await heights(pane(page));
  chat.factory.orders = all();
  await expect(lead(page)).toContainText('Elle se lance de nouveau.');
  await expect(lead(page)).not.toContainText('depuis');
  await expect(lead(page).locator('[data-tone]')).toHaveAttribute('data-tone', 'resting');
  await expect(lead(page).getByRole('button', { name: 'Voir ce qui bloque' })).toBeDisabled();
  for (const said of [lead(page).getByRole('heading', { level: 2 }), group(page, 'À l’arrêt').getByRole('paragraph')]) await expect(said).toHaveCSS('opacity', '0.55');
  await expect(work(page, 'Thème sombre')).toHaveCount(1);
  expect(await heights(pane(page))).toEqual(then);
  // Nothing is left to repair: Enter goes to the field.
  await title(page).press('Enter');
  await expect(page.locator('[data-part=composer] textarea')).toBeFocused();
  await expect(pane(page)).toBeVisible();
  await title(page).hover();
  await expect(lead(page)).toHaveAccessibleName('Fusionner');
});

test('A check that leaves under a hand opens nothing in its place', { tag: '@flow' }, async ({ page }) => {
  const { adjust, ...setup } = morning();
  let checks = [{ agent: 'slack', summary: 'Envoi Slack incertain' }];
  await start(page, all(), { ...setup, adjust: (board) => (adjust(board), void (board.needsYou.unknown = { items: checks, more: 0 } as never)) });
  await work(page, 'Droits des invites').click();
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  const check = group(page, 'Débloquer').locator('[data-work^="ask:"] [data-item]');
  await check.hover();
  await drawn(page);
  checks = [];
  await poll(page);
  await expect(group(page, 'Débloquer').locator('[data-work^="ask:"][data-left]')).toHaveCount(1);
  await check.click();
  await expect(page.locator('#notices')).toContainText('Vérification · Absent du dernier relevé');
  await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
  await expect(title(page)).toBeFocused();
});

test('The pointer finds the list where it is, once another question has taken its place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  await start(page, all());
  const tall = await lead(page).evaluate((el) => el.clientHeight);
  await work(page, 'Droits des invites').click();
  await expect.poll(() => lead(page).evaluate((el) => el.clientHeight), 'the request that is read has its own height').not.toBe(tall);
  const places = await heights(pane(page));
  await work(page, 'Reparer la ci').hover();
  await drawn(page);
  expect(await heights(pane(page))).toEqual(places);
});

for (const [how, orders, size] of [['long', all(), { width: 900, height: 560 }], ['short', [session(), contacts()], { width: 1280, height: 1100 }]] as const)
  test(`A ${how} list stays under the pointer when a line comes over it, in the page or over it`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(size);
    let sources: Reading['sources'];
    const { adjust, ...setup } = how === 'long' ? morning() : nothing;
    const { state } = await start(page, [...orders], { ...setup, adjust: (board) => (adjust(board), void (sources && (board.sources = sources))) });
    await expect(lead(page).getByRole(how === 'long' ? 'radio' : 'button').first()).toBeVisible();
    await work(page, 'Importer les contacts').hover();
    await drawn(page);
    const places = await heights(pane(page));
    for (const offline of [true, false]) {
      state.offline = offline;
      await poll(page);
      await expect(stopped(page)).toHaveCount(offline ? 1 : 0);
      await drawn(page);
      expect(await heights(pane(page))).toEqual(places);
    }
    for (const stale of [true, false]) {
      sources = [{ name: 'github', stale, readAt: '2026-12-16T07:10:00Z' }];
      await poll(page);
      await expect(page.locator('[data-part=late]')).toHaveText(stale ? /^GitHub ne répond plus/ : '');
      await drawn(page);
      expect(await heights(pane(page)), 'a line over the page').toEqual(places);
    }
  });

test('The rows that a hand unfolds keep their height under it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 900 });
  const many = (own: Partial<FullOrder> = {}) => Array.from({ length: 8 }, (_, i) => ready(`pr-${i}`, `Travail ${i}`, 60 - i, 300 + i, i === 6 ? own : {}));
  const { chat } = await start(page, many(), told(nothing));
  await work(page, 'Travail 5').focus();
  await page.keyboard.press('Tab');
  await expect(group(page, 'Fusionner').getByRole('button', { name: '2 autres' })).toBeFocused();
  await expect(pane(page)).toHaveAttribute('data-hand');
  await page.keyboard.press('Enter');
  await expect(work(page, 'Travail 6')).toBeFocused();
  await drawn(page);
  const places = await heights(pane(page));
  const optional = { failed: ['compare', 'visuel'], more: 0, running: true, whole: true };
  chat.factory.orders = many({ remarks: 12, pr: pr('portail', 306, { weakened: ['tests/connexion.test.ts', '.github/workflows/ci.yml (CI)'], optional }) });
  const says = work(page, 'Travail 6').locator('[data-part=says]');
  await expect(says).toContainText('12 remarques à lire.');
  expect(await heights(pane(page))).toEqual(places);
  expect(await says.evaluate((el) => el.scrollHeight > el.clientHeight), 'it has more lines than its place').toBe(true);
  await expect(says, 'none of them runs over the next row').toHaveCSS('overflow', 'hidden');
});

test('What was unfolded stays so while another page shows', { tag: '@flow' }, async ({ page }) => {
  const many = Array.from({ length: 8 }, (_, i) => ready(`pr-${i}`, `Travail ${i}`, 60 - i, 300 + i));
  await start(page, many, nothing);
  const merge = group(page, 'Fusionner');
  await expect.poll(() => names(merge)).toHaveLength(5);
  await merge.getByRole('button', { name: '2 autres' }).click();
  await expect.poll(() => names(merge)).toHaveLength(7);
  await expect(work(page, 'Travail 6')).toBeFocused();
  await work(page, 'Travail 7').click();
  await expect(chosen(page)).toHaveText(/Travail 7/);
  await page.keyboard.press('Escape');
  await expect(work(page, 'Travail 7')).toBeFocused();
  await expect.poll(() => names(merge)).toHaveLength(7);
});

for (const talks of [true, false])
  test(`What stops Fleet is said over the day, once, ${talks ? 'beside' : 'without'} the conversation`, { tag: '@flow' }, async ({ page }) => {
    const { adjust, ...setup } = morning();
    const { state } = await start(page, all(), {
      ...setup,
      adjust(board) {
        adjust(board);
        if (!talks) board.desktop!.dialogue = false;
      },
    });
    await expect(page.locator('#main-pane [data-part=composer]')).toHaveCount(talks ? 1 : 0);
    await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
    state.offline = true;
    await poll(page);
    await expect(strip(page)).toHaveText('Hors connexion depuis 08:45.Réessayer');
    await expect(stopped(page)).toHaveCount(1);
    await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
    await expect(pane(page).locator('header')).toContainText('Mercredi 16 décembre, 08:45');
    // How long they wait is not known any more, nor what goes on.
    await expect(work(page, 'Corriger la redirection')).not.toContainText('depuis');
    await expect(pane(page).locator('header')).not.toContainText('avancent');
    await page.keyboard.press('f');
    await expect(page.locator('#main-pane [data-part=stopped]')).toBeVisible();
    await page.keyboard.press('0');
    await strip(page).getByRole('button', { name: 'Réessayer' }).focus();
    state.offline = false;
    await page.keyboard.press('Enter');
    await expect(strip(page)).toHaveText(talks ? [] : ['La conversation n’est pas activée sur ce poste.']);
    await expect(title(page)).toBeFocused();
  });

const strip = (page: Page) => pane(page).locator('[data-part=strip]');

test('A line under the bar begins where the day does, at every width', { tag: '@component' }, async ({ page }) => {
  const { adjust, ...setup } = morning();
  await start(page, all(), {
    ...setup,
    adjust(board) {
      adjust(board);
      board.sources = [{ name: 'github', stale: true, readAt: '2026-12-16T07:10:00Z' }];
    },
  });
  const line = page.locator('[data-part=late]');
  await expect(line).toHaveText('GitHub ne répond plus depuis 08:10. L’état des PR peut dater.');
  const left = async (el: Locator) => Math.round((await el.boundingBox())!.x);
  for (const [width, height] of [[1440, 900], [1024, 768], [844, 390], [700, 800], [390, 844]] as const) {
    await page.setViewportSize({ width, height });
    await expect.poll(async () => (await left(line.locator('svg'))) - (await left(title(page))), `${width} px`).toBe(0);
  }
});

test('Offline nothing turns, not even the work that has left the top under a hand', { tag: '@flow' }, async ({ page }) => {
  const { chat, state } = await start(page, [session()], told(nothing));
  const mark = lead(page).locator('svg').first();
  await expect(mark).toHaveAttribute('data-tone', 'attention');
  await lead(page).getByRole('paragraph').hover();
  chat.factory.orders = [one('session', 'building', 'Garder la session ouverte au changement d’onglet', 'portail')];
  await expect(mark).toHaveAttribute('data-tone', 'running');
  state.offline = true;
  await poll(page);
  await expect(mark).toHaveAttribute('data-tone', 'resting');
  await expect(lead(page), 'it stays under the hand').toHaveAttribute('data-left');
});

test('A line that leaves with the last press takes no focus from where its owner writes', { tag: '@flow' }, async ({ page }) => {
  const { state } = await start(page, all());
  state.offline = true;
  await poll(page);
  await strip(page).getByRole('button', { name: 'Réessayer' }).focus();
  const field = page.locator('#main-pane [data-part=composer] textarea');
  await field.focus();
  state.offline = false;
  await poll(page);
  await expect(strip(page)).toHaveCount(0);
  await expect(field).toBeFocused();
});

test('What stops Fleet comes with the command that takes it up again', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const copied: string[] = [];
    Object.defineProperty(window, 'copied', { value: copied });
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: async (text: string) => void copied.push(text) } });
  });
  let paused = true;
  const { options } = await start(page, all(), { ...morning(), adjust: (board) => void (board.paused = paused) });
  await expect(strip(page)).toHaveText('Fleet est en pause, rien ne part.Pour reprendre, lance fleet resume sur ce poste.');
  await strip(page).getByRole('button', { name: 'Copier fleet resume' }).click();
  await expect(strip(page)).toContainText('Copié');
  options.failure = 'tooLarge';
  await poll(page);
  await expect(strip(page)).toHaveText('Relevé trop volumineux depuis 08:45.RéessayerPour lire la suite, lance fleet topo sur ce poste.');
  await strip(page).getByRole('button', { name: 'Copier fleet topo' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual(['fleet resume', 'fleet topo']);
  paused = false;
  options.failure = '';
  await poll(page);
  await expect(strip(page)).toHaveCount(0);
});

test('What stays glides from where it was, what leaves fades and what comes rises', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await still(page);
  const { chat } = await start(page, [session(), contacts(), redirection()], { ...told(nothing) });
  await expect.poll(() => names(pane(page))).toEqual(['Garder la session ouverte au changement d’onglet', 'Importer les contacts']);
  await finish(page);
  const [, stays] = await heights(pane(page));
  chat.factory.orders = [contacts(), redirection(), ready('tva', 'Arrondir la TVA', 0, 261), ready('menu', 'Ouvrir le menu', 0, 262)];
  await expect.poll(() => moves(page)).toEqual([
    'Arrondir la TVA comes in 180 ms',
    'Garder la session ouverte au changement d’onglet leaves in 120 ms',
    'Importer les contacts glides in 180 ms',
    'Ouvrir le menu comes in 180 ms',
  ]);
  expect((await heights(group(page, 'Débloquer')))[0], 'it starts from where it was').toBe(stays);
  // What fades is no row any more: the keys pass it by.
  for (const key of ['k', 'Home', 'End']) await page.keyboard.press(key);
  await expect(work(page, 'Importer les contacts')).toBeFocused();
  await page.keyboard.press('Escape');
  await finish(page);
  await expect(pane(page).locator('[inert] > *')).toHaveCount(0);
  expect((await heights(group(page, 'Débloquer')))[0]).toBeGreaterThan(stays);

  await page.emulateMedia({ reducedMotion: 'reduce' });
  chat.factory.orders = [contacts(), redirection()];
  await expect.poll(() => names(pane(page))).toEqual(['Importer les contacts']);
  expect(await moves(page)).toEqual([]);
});

test('A page comes from its side of the bar, and at once for who asked for stillness', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await still(page);
  await start(page, all());
  await finish(page);
  await visit(page, 'Usine');
  await expect.poll(() => moves(page)).toEqual(['factory-pane from 16px in 240 ms']);
  await finish(page);
  /** A page as wide as the window does not widen it while it comes. */
  await visit(page, 'Mes PR');
  await expect.poll(() => page.locator('[data-part=split]').evaluate((el) => el.getAnimations().length)).toBe(1);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBe(0);
  await finish(page);
  await visit(page, 'Aujourd’hui');
  await expect.poll(() => moves(page)).toEqual(['day-pane from -16px in 240 ms']);
  await finish(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await visit(page, 'Usine');
  await expect(factory(page)).toBeVisible();
  expect(await moves(page)).toEqual([]);
});

const gone = () => [session(), contacts(), { ...theme(), ...halts(), waitsSince: now - 8 * minute }, invoices()];

for (const colorScheme of ['light', 'dark'] as const)
  test(`The day keeps the shapes, the contrasts and the words of the app in ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const { chat } = await start(page, all(), told());
    await expect(lead(page).getByRole('radio').first()).toBeVisible();
    const clean = async (where: string) => {
      expect.soft(await faint(page, 'texts'), where).toEqual([]);
      expect.soft(await faint(page), where).toEqual([]);
      expect.soft(await shapes(page), where).toEqual([]);
      expect.soft(await tinted(page), where).toEqual([]);
      expect.soft(await unmarked(page), where).toEqual([]);
      expect.soft(await raw(page), where).toEqual([]);
    };
    await clean('sorted');
    await work(page, 'Corriger la redirection').hover();
    await expect.soft.poll(() => faint(page, 'texts'), 'under the pointer').toEqual([]);
    await title(page).hover();
    chat.factory.orders = gone();
    await expect(page.locator('#notices')).toContainText('La commande de Fleet');
    await clean('an outage that came');
    await page.keyboard.press('p');
    await page.keyboard.press('0');
    await expect(lead(page)).toHaveAccessibleName('À réparer');
    await clean('an outage');
  });

test.describe('on a phone', () => {
  test.use(small);

  for (const width of [360, 390, 430])
    test(`At ${width} px the day is one column, each gesture over its rows, where a finger fits`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 844 });
      await pocket(page);
      await start(page, all());
      await expect(title(page)).toHaveText('Neuf travaux t’attendent, dont trois questions');
      await expect(pane(page).getByText('Trois autres avancent sans toi')).toBeInViewport({ ratio: 1 });
      await expect(lead(page).getByRole('radio').first()).toBeVisible();
      await viewSays(page, 'Mes PR', 'du nouveau');
      await viewSays(page, 'Reviews', 'nouvelle demande');
      for (const by of [1, 2]) {
        if (by > 1) await enlarge(page, by);
        for (const name of ['Répondre', 'Fusionner', 'Débloquer', 'Relectures', 'Sans toi']) {
          const [over, row] = await Promise.all([group(page, name).getByRole('heading').boundingBox(), group(page, name).locator('.font-medium').first().boundingBox()]);
          expect(over!.y + over!.height, name).toBeLessThanOrEqual(row!.y);
          expect(over!.x, name).toBeLessThanOrEqual(row!.x);
        }
        expect(Math.max(...await offLine(page)), `the marks, text x ${by}`).toBeLessThan(2);
        expect(await unfit(page), `text x ${by}`).toEqual([]);
        await expect(page.locator('#main-pane [data-part=composer]')).toBeInViewport({ ratio: 1 });
      }
    });

  for (const viewport of [{ width: 844, height: 390 }, { width: 780, height: 360 }])
    test(`On its side, ${viewport.width} px wide, the day shows its title and its request, and scrolls`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(viewport);
      await pocket(page);
      await start(page, all());
      await expect(title(page)).toBeInViewport({ ratio: 1 });
      await expect(lead(page).getByRole('heading', { name: asked })).toBeInViewport({ ratio: 1 });
      expect(await unfit(page)).toEqual([]);
      const last = work(page, 'Factures en double');
      await last.scrollIntoViewIfNeeded();
      await expect(last).toBeInViewport({ ratio: 1 });
      await last.tap();
      await expect(chosen(page)).toHaveText(/Factures en double/);
    });

  for (const { from, go } of [
    { from: 'Fleet', go: (page: Page, home: boolean) => visit(page, home ? 'Aujourd’hui' : 'Fleet') },
    { from: 'its own page on the side', go: (page: Page, home: boolean) => page.setViewportSize(home ? small.viewport : { width: 844, height: 390 }) },
  ])
    test(`Its field shows whole after a long conversation read in ${from}, which is found again where it was`, { tag: '@flow' }, async ({ page }) => {
      await pocket(page);
      await start(page, all(), { ...morning(), prepare: (chat) => seedMessages(chat, 12) });
      await go(page, false);
      const read = page.locator('main article').nth(5);
      // The app keeps the place that the browser has told it.
      await read.evaluate(async (el) => {
        el.scrollIntoView();
        await new Promise((told) => el.closest('main')!.addEventListener('scroll', told, { once: true }));
      });
      const top = () => read.evaluate((el) => Math.round(el.getBoundingClientRect().top));
      const stands = await top();
      await go(page, true);
      await expect(page.locator('#main-pane [data-part=composer]')).toBeInViewport({ ratio: 1 });
      await expect(read).toBeHidden();
      await go(page, false);
      await expect(read).toBeVisible();
      await expect.poll(top).toBe(stands);
    });

  test('The command that takes Fleet up again is for the computer: a phone only shows it', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all(), { ...morning(), adjust: (board) => void (board.paused = true) });
    await expect(strip(page)).toHaveText('Fleet est en pause, rien ne part.Pour reprendre, lance fleet resume sur atelier.');
    await expect(strip(page).getByRole('button')).toHaveCount(0);
    await enlarge(page, 2);
    expect(await unfit(page)).toEqual([]);
  });

  test('The back button comes back to the day, then leaves the app', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all());
    await work(page, 'Thème sombre').tap();
    await expect(chosen(page)).toHaveText(/Thème sombre/);
    await goBack(page);
    await expect(work(page, 'Thème sombre')).toBeInViewport();
    await visit(page, 'Mes PR');
    await expect(pane(page)).toBeHidden();
    await goBack(page);
    await expect(title(page)).toBeVisible();
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
  });

  test('From a new work begun on the day, the back button returns to the day at once', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, [invoices()], nothing);
    await lead(page).getByRole('button', { name: 'Nouveau travail' }).tap();
    const form = factory(page).getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Réparer la redirection');
    await goBack(page);
    await expect(title(page)).toBeVisible();
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
    await visit(page, 'Usine');
    await expect(form.getByLabel('Demande')).toHaveValue('Réparer la redirection');
  });

  test('An alert opens the day of an app that was left on another page', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all());
    await expect(title(page)).toBeVisible();
    await work(page, 'Factures en double').tap();
    await expect(chosen(page)).toHaveText(/Factures en double/);
    await page.evaluate(() => void window.dispatchEvent(new Event('fleet:day')));
    await expect(title(page)).toBeFocused();
    await expect(title(page)).toBeInViewport({ ratio: 1 });
  });

  test('An alert leaves an agent behind it, and the back button then leaves the app', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all());
    await work(page, 'Navigation au clavier').tap();
    await expect(name(page)).toHaveText('Navigation au clavier');
    await page.evaluate(() => void window.dispatchEvent(new Event('fleet:day')));
    await expect(title(page)).toBeFocused();
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
    await visit(page, 'Fleet');
    await expect(name(page)).toHaveText('Navigation au clavier');
  });

  test('An alert closes what covers the page', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all(), { ...nothing, adjust: (board) => void (board.desktop!.proofs = true) });
    await expect(title(page)).toBeVisible();
    const alert = () => page.evaluate(() => void window.dispatchEvent(new Event('fleet:day')));
    await visit(page, 'Mes PR');
    await page.getByText('Affiner les droits').tap();
    await page.getByRole('button', { name: 'Voir le résultat' }).tap();
    await expect(page.getByRole('dialog', { name: 'Résultat de la PR' })).toBeVisible();
    await alert();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(title(page)).toBeFocused();
    for (const [line, over] of [
      ['atelier', page.getByRole('region', { name: 'atelier', exact: true })],
      ['Oublier cet ordinateur', page.getByRole('alertdialog')],
    ] as const) {
      await source(page).tap();
      await page.getByRole('menuitem', { name: line }).tap();
      await expect(over).toBeVisible();
      await alert();
      await expect(over).toHaveCount(0);
      await expect(title(page)).toBeFocused();
    }
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
  });

  /** Puts a finger on the list, beside its rows: on one of them it would ask for its menu. What it gives back lifts it. */
  async function touch(page: Page, title: string) {
    const beside = group(page, title).getByRole('heading', { level: 2 });
    await beside.scrollIntoViewIfNeeded();
    const { x, y } = (await beside.boundingBox())!;
    const finger = await page.context().newCDPSession(page);
    await finger.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: x + 40, y: y + 10 }] });
    await drawn(page);
    return () => finger.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
  }

  test('A finger holds the list until a moment after it has left', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await start(page, all(), told());
    const lift = await touch(page, 'Débloquer');
    const places = await heights(pane(page));
    chat.factory.orders = later();
    await expect(work(page, 'Corriger la redirection')).toContainText('N’attend plus');
    expect(await heights(pane(page))).toEqual(places);
    await lift();
    await expect(work(page, 'Corriger la redirection')).toHaveCount(0);
  });

  /** The menu that a finger asks for by staying on a work. */
  const menu = (page: Page) => page.getByRole('menu');
  /** The page is at rest there: no hand holds its list any more, and a finger that stops one that scrolls asks for nothing. */
  const within = async (part: Locator) => {
    const page = part.page();
    await page.clock.runFor(1_200);
    await expect(pane(page)).not.toHaveAttribute('data-hand');
    await part.scrollIntoViewIfNeeded();
    await afterWorkspaceResize(page);
    await page.clock.runFor(200);
    const { x, y } = (await part.boundingBox())!;
    return { x: x + 60, y: y + 12 };
  };
  /** Its clock is the one of the test: a finger that stays takes no time. */
  async function touched(page: Page, setup?: Setup) {
    await pocket(page);
    await page.clock.install({ time: now });
    const rig = await start(page, all(), setup);
    await expect(title(page)).toBeFocused();
    const hand = await finger(page);
    return {
      ...rig, hand,
      async stays(part: Locator) {
        await hand.down(await within(part));
        await page.clock.runFor(450);
        await expect(menu(page)).toBeVisible();
        await hand.up();
      },
    };
  }

  test('A finger that stays 450 ms on a work opens its menu there, and lifting it chooses nothing', { tag: '@flow' }, async ({ page }) => {
    const { chat, hand } = await touched(page, told());
    await page.clock.pauseAt(now + minute);
    const row = work(page, 'Importer les contacts');
    const at = await within(row);
    // An answer that comes elsewhere scrolls its own page, and a list that keeps its place moves once.
    for (const part of ['#main-pane textarea', '#main-pane textarea', '[data-part=day]']) await page.locator(part).dispatchEvent('scroll');
    await hand.down(at);
    await page.clock.runFor(449);
    await expect(menu(page)).toHaveCount(0);
    await page.clock.runFor(1);
    await expect(menu(page)).toHaveAccessibleName('Importer les contacts');
    await page.clock.resume();
    const from = (await row.boundingBox())!;
    await expect.poll(async () => (await menu(page).boundingBox())!.y - from.y - from.height).toBeCloseTo(4, 0);
    expect((await menu(page).boundingBox())!.x).toBeCloseTo(from.x, 0);
    await expect(row).toHaveAttribute('data-popup-open');
    await hand.up();
    await page.clock.runFor(5_000);

    // It holds the list as the finger did.
    const places = await heights(pane(page));
    chat.factory.orders = later();
    await expect(work(page, 'Corriger la redirection')).toContainText('N’attend plus');
    expect(await heights(pane(page))).toEqual(places);
    await expect(menu(page)).toBeVisible();

    // A press beside it, on the row itself, only closes it. The list stays there as long as after a finger.
    await page.clock.pauseAt(now + 2 * minute);
    await page.touchscreen.tap(from.x + from.width - 10, from.y + 12);
    let left = 1_200;
    const gone = async () => {
      await page.clock.runFor(20);
      left -= 20;
      return menu(page).count();
    };
    await expect.poll(gone, { intervals: [20] }).toBe(0);
    await expect(row).toBeFocused();
    await page.clock.runFor(left - 1);
    await expect(pane(page)).toHaveAttribute('data-hand');
    expect(await heights(pane(page))).toEqual(places);
    await page.clock.runFor(1);
    await expect(work(page, 'Corriger la redirection')).toHaveCount(0);
    await expect(pane(page)).toBeVisible();
  });

  test('The menu of a work opens its page, and its PR where it is read', { tag: '@flow' }, async ({ page }) => {
    const { stays } = await touched(page, nothing);
    const opened: string[] = [];
    await page.exposeFunction('opens', (url: string) => {
      if (opened.push(url) > 1) throw new Error('no browser');
    });
    await page.evaluate(() => {
      type Invoke = (name: string, args: { url: string }) => Promise<unknown>;
      const host = window as unknown as { opens(url: string): Promise<void>; __TAURI_INTERNALS__: { invoke: Invoke } };
      const { invoke } = host.__TAURI_INTERNALS__;
      host.__TAURI_INTERNALS__.invoke = (name, args) => (name === 'open_web_link' ? host.opens(args.url) : invoke(name, args));
    });
    const lines = menu(page).getByRole('menuitem');
    // The one at the top has it from its title, with the words of its button.
    const top = lead(page).getByRole('heading', { level: 2, name: /^Corriger la redirection/ });
    await stays(top);
    await expect(lines).toHaveText(['Lire et fusionner', 'Ouvrir la PR#251']);
    await lines.nth(1).tap();
    await expect.poll(() => opened).toEqual([url('portail', 251)]);
    await expect(menu(page)).toHaveCount(0);
    await expect(title(page)).toBeVisible();
    for (const [part, where, link] of [[top, lead(page), url('portail', 251)], [work(page, 'Importer les contacts'), group(page, 'Débloquer'), url('clients', 88)]] as const) {
      await stays(part);
      await lines.nth(1).tap();
      await expect(where.getByRole('status')).toHaveText(`Ouverture impossible · ${link}`);
    }
    await stays(work(page, 'Thème sombre'));
    await expect(lines).toHaveText(['Ouvrir']);
    await goBack(page);
    await expect(menu(page)).toHaveCount(0);
    await expect(title(page)).toBeVisible();
    await stays(work(page, 'Importer les contacts'));
    await lines.filter({ hasText: 'Voir ce qui bloque' }).tap();
    await expect(chosen(page)).toHaveText(/Importer les contacts/);
  });

  test('The menu of a work tells what that work has become', { tag: '@flow' }, async ({ page }) => {
    const { chat, stays } = await touched(page, told());
    const row = work(page, 'Corriger la redirection');
    const lines = menu(page).getByRole('menuitem');
    await stays(row);
    await expect(lines).toHaveText(['Lire et fusionner', 'Ouvrir la PR#251']);
    chat.factory.orders = [session(), contacts(), { ...invoices(), ...redirection(), title: 'Corriger la redirection à la connexion', phase: 'reviewing', who: 'fleet', pr: pr('portail', 300) }];
    await expect(row).toContainText('#300');
    await expect(lines).toHaveText(['Ouvrir', 'Ouvrir la PR#300']);
    await expect(menu(page)).toHaveAccessibleName('Corriger la redirection à la connexion');
  });

  test('A finger is heard of to its end when the words under it leave', { tag: '@flow' }, async ({ page }) => {
    const { chat, hand } = await touched(page, told());
    await page.clock.pauseAt(now + minute);
    const since = work(page, 'Corriger la redirection').getByText('depuis');
    await hand.down(await within(since));
    await expect(pane(page)).toHaveAttribute('data-hand');
    chat.factory.orders = later();
    await expect(since).toHaveCount(0);
    // The page scrolls.
    await hand.lost();
    await page.clock.runFor(5_000);
    await expect(menu(page)).toHaveCount(0);
    await expect(pane(page)).not.toHaveAttribute('data-hand');
  });

  test('A finger that moves or lifts sooner opens no menu', { tag: '@flow' }, async ({ page }) => {
    const { hand } = await touched(page);
    await page.clock.pauseAt(now + minute);
    const row = work(page, 'Importer les contacts');
    await hand.down(await within(row));
    await page.clock.runFor(200);
    await hand.by(0, 2, 20);
    await page.clock.runFor(2_000);
    await expect(menu(page)).toHaveCount(0);
    await hand.lost();
    await hand.down(await within(row));
    await page.clock.runFor(440);
    await hand.up();
    await page.clock.resume();
    await expect(chosen(page)).toHaveText(/Importer les contacts/);
    await expect(menu(page)).toHaveCount(0);
  });

  test('A window that was busy hears that a finger has left before it opens a menu', { tag: '@flow' }, async ({ page }) => {
    const { hand } = await touched(page);
    await page.clock.pauseAt(now + minute);
    const row = work(page, 'Importer les contacts');
    // Nothing ran for a second: the time of the finger is over before the window hears that it has left.
    await hand.down(await within(row));
    await page.clock.fastForward(1_000);
    await hand.lost();
    await page.clock.runFor(5_000);
    await expect(menu(page)).toHaveCount(0);
    // This one is still there.
    await hand.down(await within(row));
    await page.clock.fastForward(1_000);
    await page.clock.runFor(100);
    await expect(menu(page)).toHaveAccessibleName('Importer les contacts');
    await hand.up();
    await page.clock.resume();
    await page.keyboard.press('Escape');
    await expect(menu(page)).toHaveCount(0);
    // And this one was a tap, that the window hears of just after the time of a finger that stays.
    await page.clock.pauseAt(now + 5 * minute);
    await hand.down(await within(row));
    await page.clock.fastForward(480);
    await hand.up();
    await page.clock.resume();
    await expect(chosen(page)).toHaveText(/Importer les contacts/);
    await expect(menu(page)).toHaveCount(0);
  });

  test('A finger that stops a list thrown by another one opens no menu, however late the page hears of it', { tag: '@flow' }, async ({ page }) => {
    const { hand } = await touched(page);
    await page.clock.pauseAt(now + minute);
    const row = work(page, 'Importer les contacts');
    const top = () => pane(page).evaluate((el) => el.scrollTop);
    /** The page hears of a scroll so long after the first finger, then of the second one so long after that, or before, and that one had landed so long before. */
    const told = {
      'the list moved 99 ms before': { hears: 2_900, comes: 99, menus: 0 },
      'the list moved 100 ms before': { hears: 2_900, comes: 100, menus: 1 },
      'the page is late to hear of the finger': { hears: 1_000, comes: 150, landed: 60, menus: 0 },
      'the page is late to hear of the scroll': { hears: 1_000, comes: -200, menus: 0 },
      'the list moves by itself, 3 s after': { hears: 3_000, comes: 0, menus: 1 },
      'something else scrolls': { hears: 1_000, comes: 0, menus: 1, part: '#main-pane textarea' },
    };
    for (const [what, { hears, comes, menus, ...own }] of Object.entries(told)) {
      const { landed = 0, part = '[data-part=day]' } = own as { landed?: number; part?: string };
      await hand.down(await within(row));
      const from = await top();
      await hand.by(-40, 4);
      hand.rest(200);
      await hand.up();
      await expect.poll(top).toBeGreaterThan(from);
      const { x, y } = (await row.boundingBox())!;
      const scroll = () => page.locator(part).dispatchEvent('scroll');
      const land = async () => {
        await page.evaluate((landed) => {
          const old = (e: Event) => Object.defineProperty(e, 'timeStamp', { value: performance.now() - landed });
          addEventListener('touchstart', old, { capture: true, once: true });
        }, landed);
        await hand.down({ x: x + 60, y: y + 12 });
      };
      const [first, then] = comes < 0 ? [land, scroll] : [scroll, land];
      await page.clock.runFor(hears);
      await first();
      await page.clock.runFor(Math.abs(comes));
      await then();
      await page.clock.runFor(450 + Math.min(0, comes));
      await expect(menu(page), what).toHaveCount(menus);
      await hand.lost();
      if (menus) await page.keyboard.press('Escape');
      await expect.poll(() => page.clock.runFor(20).then(() => menu(page).count()), { intervals: [20] }).toBe(0);
    }
  });

  test('The list is held until the last finger has left it', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await page.clock.install({ time: now });
    const { chat } = await start(page, all(), told());
    const row = work(page, 'Corriger la redirection');
    await row.scrollIntoViewIfNeeded();
    const { x, y } = (await row.boundingBox())!;
    const since = row.getByText('depuis');
    const right = (await since.boundingBox())!.x;
    const hand = await page.context().newCDPSession(page);
    const fingers = (type: 'touchStart' | 'touchEnd', ...ids: number[]) =>
      hand.send('Input.dispatchTouchEvent', { type, touchPoints: ids.map((id) => ({ x: (id ? right : x) + 40, y: y + 12, id })) });
    await fingers('touchStart', 0, 1);
    // The words under the second one leave.
    chat.factory.orders = later();
    await expect(since).toHaveCount(0);
    await fingers('touchEnd', 0);
    await page.clock.runFor(2_000);
    await expect(pane(page)).toHaveAttribute('data-hand');
    await fingers('touchEnd', 1);
    await page.clock.runFor(2_000);
    await expect(pane(page)).not.toHaveAttribute('data-hand');
  });

  test('What waited for Fleet and starts again under a finger says so, and moves nothing', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const held = (...ids: string[]) => [session(), contacts(), ...[theme(), starting(), invoices()].map((one) => (ids.includes(one.id) ? { ...one, ...halts() } : one))];
    const { chat } = await start(page, held('theme', 'double'), told(nothing));
    const why = group(page, 'À l’arrêt').getByRole('paragraph');
    await expect(why).toHaveText('Deux travaux attendent la commande de Fleet et repartiront seuls avec elle.');
    await touch(page, 'À l’arrêt');
    const places = await heights(pane(page));
    chat.factory.orders = held('double');
    await expect(why).toHaveText('Un travail attend la commande de Fleet et repartira seul avec elle.');
    expect(await heights(pane(page))).toEqual(places);
    // The command is back, and Fleet is paused.
    chat.factory.orders = held().map((one) => (one.id === 'double' ? { ...one, action: 'Fleet is paused: `fleet resume` starts its agent' } : one));
    await expect(why).toHaveText('Un travail attend que tu reprennes Fleet et repartira seul avec lui.');
    expect(await heights(pane(page))).toEqual(places);
    chat.factory.orders = held();
    await expect(why).toHaveText('Deux travaux sont repartis.');
    expect(await heights(pane(page))).toEqual(places);
  });

  test('A line that the window draws over the page, without the day, moves nothing under a finger', { tag: '@flow' }, async ({ page }) => {
    let refuses!: () => void;
    const asked = new Promise<void>((done) => (refuses = done));
    await pocket(page, {
      phone_forget: async () => {
        await asked;
        throw 'unreachable';
      },
    });
    await start(page, all());
    await expect(title(page)).toBeVisible();
    await source(page).tap();
    await page.getByRole('menuitem', { name: 'Oublier cet ordinateur' }).tap();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Oublier' }).tap();
    await expect(page.getByRole('alertdialog')).toHaveCount(0);
    await touch(page, 'Débloquer');
    const places = await heights(pane(page));
    refuses();
    await expect(page.locator('[data-part=late]')).toHaveText('Ce téléphone n’a pas pu oublier atelier. Réessaie.');
    await drawn(page);
    expect(await heights(pane(page))).toEqual(places);
  });

  test('What the owner writes from the day opens the conversation, on what they sent', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all());
    const field = page.locator('#main-pane [data-part=composer] textarea');
    await field.fill('Où en est la vitrine ?');
    await page.locator('#main-pane [data-part=composer]').getByRole('button', { name: /^Envoyer/ }).tap();
    await expect(here(page)).toHaveText(/^Fleet/);
    await expect(page.locator('main')).toContainText('Où en est la vitrine ?');
    await goBack(page);
    await expect(title(page)).toBeVisible();
  });

  test('What the owner writes from the day shows, over an agent that was left open', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, all());
    await work(page, 'Navigation au clavier').tap();
    await expect(name(page)).toHaveText('Navigation au clavier');
    await page.evaluate(() => void window.dispatchEvent(new Event('fleet:day')));
    await expect(title(page)).toBeFocused();
    const composer = page.locator('#main-pane [data-part=composer]');
    await composer.locator('textarea').fill('Où en est la vitrine ?');
    await composer.getByRole('button', { name: /^Envoyer/ }).tap();
    await expect(here(page)).toHaveText(/^Fleet/);
    await expect(name(page)).toBeHidden();
    await expect(page.locator('main').getByText('Où en est la vitrine ?')).toBeInViewport();
  });

  /** Sends a message from this page. Its receipt comes once the test lets it. */
  async function sends(page: Page, from: View | 'Aujourd’hui') {
    await pocket(page);
    const { holdRequest } = await start(page, all());
    await visit(page, from);
    const composer = page.locator('#main-pane [data-part=composer]');
    await composer.locator('textarea').fill('Où en est la vitrine ?');
    const sent = holdRequest('message');
    await composer.getByRole('button', { name: /^Envoyer/ }).tap();
    await expect.poll(sent.waiting).toBe(true);
    return async () => {
      sent.pass();
      await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.endsWith(':pending')))).toBe(false);
    };
  }

  for (const [from, ...then] of [['Aujourd’hui', 'Mes PR'], ['Fleet', 'Aujourd’hui'], ['Aujourd’hui', 'Mes PR', 'Aujourd’hui']] as const)
    test(`A message sent from ${from} that arrives late takes its owner nowhere${then.length > 1 ? ', once they are back' : ''}`, { tag: '@flow' }, async ({ page }) => {
      const arrives = await sends(page, from);
      for (const to of then) await visit(page, to);
      await arrives();
      await expect(here(page)).toHaveText(new RegExp(`^${then.at(-1)}`));
    });

  test('A message sent from Fleet that arrives late leaves open what its owner reads since', { tag: '@flow' }, async ({ page }) => {
    const arrives = await sends(page, 'Fleet');
    await every(page);
    await subjects(page).getByRole('listitem').getByRole('button').first().tap();
    await expect(name(page)).toBeVisible();
    await arrives();
    await expect(name(page)).toBeVisible();
  });

  const blur = (page: Page) => page.evaluate(() => (document.activeElement as HTMLElement).blur());

  test('A message that arrives late opens Fleet for an owner who has turned to nothing else', { tag: '@flow' }, async ({ page }) => {
    const arrives = await sends(page, 'Aujourd’hui');
    await blur(page);
    await arrives();
    await expect(here(page)).toHaveText(/^Fleet/);
  });

  for (const [from, to] of [['Aujourd’hui', 'Mes PR'], ['Fleet', 'Aujourd’hui']] as const)
    test(`A message sent from ${from} that arrives late leaves its owner on a page where nothing has the focus`, { tag: '@flow' }, async ({ page }) => {
      const arrives = await sends(page, from);
      await visit(page, to);
      await blur(page);
      await arrives();
      await expect(here(page)).toHaveText(new RegExp(`^${to}`));
    });

  test('A message that arrives late leaves its owner on the question that they have opened since', { tag: '@flow' }, async ({ page }) => {
    const arrives = await sends(page, 'Aujourd’hui');
    await work(page, 'Droits des invites').tap();
    await expect(lead(page)).toContainText('Deux agents ont besoin de la même règle avant de continuer.');
    await arrives();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(title(page)).toBeFocused();
  });

  test('A draft that this phone refuses to keep is told beside the field', { tag: '@flow' }, async ({ page }) => {
    await page.addInitScript(() => {
      const { setItem } = Storage.prototype;
      Storage.prototype.setItem = function (key, value) {
        if (key.endsWith(':draft')) throw new DOMException('full', 'QuotaExceededError');
        setItem.call(this, key, value);
      };
    });
    await pocket(page);
    await start(page, all());
    const composer = page.locator('#main-pane [data-part=composer]');
    await composer.locator('textarea').fill('Où en est la vitrine ?');
    await expect(composer.getByRole('alert')).toHaveText('Stockage local indisponible. Le brouillon ne sera pas conservé.');
    await expect(composer).toBeInViewport({ ratio: 1 });
  });

  test('Its field is there whatever the conversation shows, and so is what it lacks', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat, holdRequest } = await start(page, all(), { ...morning(), prepare: (chat) => seedMessages(chat, 60) });
    const composer = page.locator('#main-pane [data-part=composer]');
    const again = composer.getByRole('button', { name: 'Recharger' });
    const { handle } = chat;
    let lost = false;
    chat.handle = (asked) => (lost && 'conversation' in asked ? 'timeout' : handle(asked));
    const before = async () => {
      await visit(page, 'Fleet');
      await page.getByRole('button', { name: 'Messages précédents' }).tap();
      await expect(page.locator('[data-part=transcript]').getByText('Tour 39', { exact: true })).toBeAttached();
    };
    await before();
    await visit(page, 'Aujourd’hui');
    await expect(composer.locator('textarea')).toBeVisible();

    const fails = async (goes: () => Promise<unknown>) => {
      lost = true;
      await goes();
      await expect(title(page)).toBeVisible();
      await expect(again).toBeVisible();
      // A reading that nobody asked for would take the button away before the finger.
      const reading = holdRequest('conversation');
      lost = false;
      await again.tap();
      await expect.poll(reading.waiting).toBe(true);
      reading.pass();
      await expect(composer.locator('textarea')).toBeVisible();
      await expect(again).toHaveCount(0);
    };
    await before();
    await fails(() => visit(page, 'Aujourd’hui'));
    // The page goes back in its history a moment after it left Fleet, which would stop the reload.
    await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
    await fails(() => page.reload());

    // What it has can be answered: a later reading that fails says nothing over it.
    lost = true;
    await poll(page);
    await expect(page.locator('[data-part=transcript]').getByText('Lecture à vérifier')).toBeAttached();
    await expect(again).toHaveCount(0);
    await expect(composer.locator('textarea')).toBeVisible();
  });
});
