import { expect, test, type Page } from '@playwright/test';
import { evidence, order } from './factory';
import { menu, open, tool } from './rig';
import type { FullOrder } from '../src/factory';

const now = Date.parse('2026-12-15T10:00:00Z');
const pull = { number: 7, url: 'https://github.com/acme/web/pull/7', weakened: [] as string[] };
const view = (page: Page) => page.getByRole('dialog', { name: 'Usine' });
const list = (page: Page) => view(page).getByRole('navigation', { name: 'Ordres' });
const steps = (page: Page) => view(page).getByRole('list', { name: 'Étapes' }).locator(':scope > li');

test.use({ timezoneId: 'Europe/Paris' });

const merge = order('connexion', 'ready', now, {
  title: 'Corriger la redirection après la connexion', who: 'owner', pr: { ...pull, weakened: ['tests/login.test.ts (deleted)'] },
  action: `merge ${pull.url} on GitHub; look first at tests/login.test.ts (deleted)`,
});
const reading = order('export', 'reviewing', now, {
  title: 'Exporter les factures en CSV', who: 'fleet', action: 'review.threat: round 1 runs', pr: { ...pull, number: 9 },
  evidence: evidence({
    'checks.local': { state: 'declared', why: 'npm test: 212 passed' },
    'review.threat': { state: 'waiting', why: 'round 1 runs' },
    'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
  }),
  reviews: [{ axis: 'logic', round: 1, findings: [{ severity: 'medium', text: 'An empty list writes no header.' }], questions: [], notReviewed: ['package-lock.json'], omitted: 0 }],
});
const over = order('menu', 'delivered', now, { title: 'Garder le menu ouvert', missingAtMerge: ['review.logic'] });

const start = (page: Page, orders: FullOrder[], projects = ['web']) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.orders = orders;
      chat.factory.projects = projects;
    },
  });

test('The factory opens on what waits for the owner and shows the line of an order', { tag: '@flow' }, async ({ page }) => {
  await start(page, [reading, merge, over]);
  await tool(page, 'Usine');
  await expect(list(page).getByRole('region')).toHaveCount(3);
  await expect(list(page).getByRole('button')).toHaveText([/Corriger la redirection/, /Exporter les factures/, /Garder le menu/]);
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
  await expect(view(page)).toContainText('Fusionne la PR sur GitHub. Regarde d’abord tests/login.test.ts (deleted).');
  await expect(steps(page)).toHaveCount(5);

  await list(page).getByRole('button', { name: /Exporter/ }).click();
  await expect(view(page)).toContainText('Fleet · Relecture de sécurité : tour 1 en cours');
  const now = steps(page).and(page.locator('[aria-current=step]'));
  await expect(now).toContainText('Relecture');
  await expect(now).toContainText('L’agent n’a pas encore archivé le plan');
  await view(page).getByText('Logique, tour 1 · 1 remarque, 1 fichier non lu').click();
  await expect(view(page)).toContainText('Non lu : package-lock.json.');
  await expect(view(page).getByText('An empty list writes no header.')).toBeVisible();

  await list(page).getByRole('button', { name: /Garder/ }).click();
  await expect(view(page)).toContainText('il manquait encore ceci : relecture de la logique');
});

test('An order that moves shows by itself, and a reading that fails keeps the last one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, state } = await start(page, [reading]);
  await tool(page, 'Usine');
  await expect(list(page).getByRole('region', { name: 'En cours' })).toBeVisible();
  chat.factory.orders = [{ ...reading, movedAt: now, phase: 'ready', who: 'owner', action: `merge ${pull.url} on GitHub`, evidence: evidence() }];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('region', { name: 'T’attend' })).toBeVisible();
  await expect(view(page)).toContainText('Fusionne la PR sur GitHub.');
  chat.factory.failure = 'timeout';
  await page.clock.runFor(21_000);
  await expect(view(page)).toContainText('Fleet ne répond pas. Dernière lecture');
  await expect(list(page).getByRole('button')).toHaveCount(1);
  chat.factory.failure = undefined;
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(view(page)).toContainText('Connexion à Fleet interrompue. Dernière lecture');
});

test('The older orders come on demand', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(2);
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(3);
  await expect(list(page).getByRole('button', { name: 'Plus anciens' })).toHaveCount(0);
});

test('An order that closes while the older ones are shown leaves no gap', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(4);
  chat.factory.orders = [order('new', 'delivered', now), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/new/, /Ordre a/, /Ordre b/, /Ordre c/, /Ordre d/]);
});

test('More orders than one page that close at once start the list again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(4);
  chat.factory.orders = [...['x', 'y', 'z'].map((id) => order(id, 'delivered', now)), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/Ordre x/, /Ordre y/]);
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/Ordre x/, /Ordre y/, /Ordre z/, /Ordre a/]);
});

test('An order that is not read again says so while the list goes on', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, [merge]);
  await tool(page, 'Usine');
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
  chat.factory.lost = merge.id;
  await page.clock.runFor(41_000);
  await expect(view(page)).toContainText('Cet ordre a été lu');
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
});

test('Without an order the factory says how to start one', { tag: '@flow' }, async ({ page }) => {
  await start(page, []);
  await tool(page, 'Usine');
  await expect(view(page)).toContainText('fleet order start web');
});

test('A daemon without orders offers no factory', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { now });
  await expect((await menu(page)).getByRole('menuitem', { name: 'Usine' })).toHaveCount(0);
});
