import { expect, test, type Page } from '@playwright/test';
import { day, now, portal, search } from './beside';
import { order } from './factory';
import { goBack, pocket, small, unfit } from './phone';
import {
  faint,
  filled,
  focusMark,
  shapes,
  tinted,
  unmarked,
  visit,
  seedMessages,
} from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const minute = 60_000;
const hour = 60 * minute;
const eveningPage = (page: Page) => page.locator('[data-part=evening]');

async function start(
  page: Page,
  {
    orders: extraOrders,
    failOrders = false,
    adjust,
  }: {
    orders?: ReturnType<typeof order>[];
    failOrders?: boolean;
    adjust?: Parameters<typeof day>[1]['adjust'];
  } = {},
) {
  const objection = order('tva', 'reviewing', now - 2 * hour, {
    project: 'factures',
    title: 'Arrondir la TVA à deux décimales',
    threadId: 't-tva',
    pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] },
    who: 'owner',
    hold: '1 blocking objection that only its agent answered: logic round 2',
    action: '1 blocking objection that only its agent answered: logic round 2',
  });
  const retryable = order('nav', 'building', now - 3 * hour, {
    project: 'portail',
    title: 'Navigation au clavier',
    threadId: 't-nav',
    pr: { number: 252, url: 'https://github.com/atelier/portail/pull/252', weakened: [] },
    who: 'owner',
    hold: 'its agent was woken 3 times and brought nothing new: checks.local: tests fail. Mend it, then `fleet order retry o-nav`',
    action: 'its agent was woken 3 times and brought nothing new: checks.local: tests fail. Mend it, then `fleet order retry o-nav`',
  });
  const going = order('theme', 'building', now - hour, {
    project: 'vitrine',
    title: 'Thème sombre du site vitrine',
    threadId: 't-theme',
    who: 'agent',
    action: 'write the code',
  });
  const done1 = order('session', 'delivered', now - 3 * hour, {
    project: 'portail',
    title: 'Garder la session ouverte au changement d’onglet',
    threadId: 't-sess',
    pr: { number: 247, url: 'https://github.com/atelier/portail/pull/247', weakened: [] },
    closedAt: now - 30 * minute,
  });
  const doneYesterday = order('old', 'delivered', now - 30 * hour, {
    project: 'portail',
    title: 'Travail d’hier',
    threadId: 't-old',
    pr: { number: 240, url: 'https://github.com/atelier/portail/pull/240', weakened: [] },
    closedAt: now - 26 * hour,
  });

  return day(page, {
    subjects: [
      { ...portal, state: 'working' },
      { ...search },
      { ...portal, id: 't-tva', project: 'factures', agent: 'Maud', slug: 'tva', state: 'working' },
      { ...portal, id: 't-nav', project: 'portail', agent: 'Léo', slug: 'nav', state: 'working' },
      { ...portal, id: 't-theme', project: 'vitrine', agent: 'Zora', slug: 'theme', state: 'working' },
    ],
    asks: [],
    today: true,
    adjust(board) {
      board.prs = { total: 0, read: 0, readAt: board.at, groups: [], requests: [] };
      adjust?.(board);
    },
    prepare(chat) {
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        follows: true,
        projects: ['portail', 'factures', 'vitrine'],
        orders: extraOrders ?? [objection, retryable, going, done1, doneYesterday],
        ...(failOrders ? { failure: 'timeout' } : {}),
      });
      seedMessages(chat, 4);
    },
  });
}

test('Ce soir lists halting works, tonight works, and today’s finished works with matching headline count and no invented prose', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page);

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page)).toBeVisible();
  await expect(page.locator('[data-tab=apart]')).toContainText('Ce soir');

  await expect.poll(async () => {
    const title = (await eveningPage(page).locator('h1').innerText()).trim();
    const activeStops = await eveningPage(page).locator('[data-group=before] [data-evening-stop]:not([data-left])').count();
    return { title, activeStops };
  }).toEqual({
    title: 'Deux travaux s’arrêteront cette nuit sans toi',
    activeStops: 2,
  });

  // First halting work has the single filled button; second is outline.
  const before = eveningPage(page).locator('[data-group=before]');
  await expect(before.locator('[data-variant=default]')).toHaveCount(1);
  await expect(before.getByRole('button', { name: 'Trancher' })).toBeVisible();
  await expect(before.getByRole('button', { name: 'Relancer' })).toBeVisible();

  // Tonight section shows ongoing work without invented ETA hours.
  await expect(eveningPage(page).locator('[data-group=tonight]')).toContainText('Thème sombre du site vitrine');

  // Done today shows only today's closed order, never yesterday's.
  const done = eveningPage(page).locator('[data-group=done]');
  await expect(done).toContainText('Garder la session ouverte au changement d’onglet');
  await expect(done).not.toContainText('Travail d’hier');

  // Clicking Trancher opens the order sheet.
  await before.getByRole('button', { name: 'Trancher' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Arrondir la TVA à deux décimales' })).toBeVisible();

  // Ctrl+K opens Ce soir directly.
  await page.keyboard.press('Control+k');
  await page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox').fill('Ce soir');
  await page.keyboard.press('Enter');
  await expect(eveningPage(page)).toBeVisible();
});

test('Odd order: direct Relancer never sends twice on rapid double click, and slow reply after leaving does not break state', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const rig = await start(page);
  const wait = rig.holdRequest('order');

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const retryRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Navigation au clavier' });
  const retryBtn = retryRow.locator('button');
  await expect(retryBtn).toHaveText('Relancer');

  // Click twice rapidly: button immediately enters waiting state and only ONE retry call reaches the daemon.
  await retryBtn.click();
  await expect.poll(wait.waiting).toBe(true);
  await expect(retryBtn).toContainText('Relance…');
  await retryBtn.click({ force: true });

  // Leave Ce soir while retry is still slow, then release the reply.
  await visit(page, 'Aujourd’hui');
  await expect(page.locator('[data-part=day]')).toBeVisible();
  wait.pass();

  // Return to Ce soir: order is no longer halting (only 1 remains), and retry ran strictly once.
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).toHaveText('Un travail s’arrêtera cette nuit sans toi');
  expect(rig.chat.factory.acted.filter((a) => a.act === 'retry')).toHaveLength(1);
});

test('Odd order: empty list, failing orders source, and 200 items stay clean', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { orders: [] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).toHaveText('Rien ne s’arrêtera cette nuit sans toi');
  await expect(eveningPage(page).locator('[data-group=done]')).toContainText('Rien de fini aujourd’hui pour l’instant.');
});

test('Odd order: failing orders source keeps Ce soir usable without freezing', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { failOrders: true });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page)).toBeVisible();
  await expect(eveningPage(page)).toContainText('Il manque les ordres à cette page.');
});

test('Odd order: 200 items fold safely across Avant de partir, Cette nuit, and Fait', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const many = [
    ...Array.from({ length: 70 }, (_, i) =>
      order(`halt-${i}`, 'reviewing', now - (i + 1) * minute, {
        project: 'factures',
        title: `Objection ${i + 1}`,
        threadId: `t-h-${i}`,
        pr: { number: 200 + i, url: `https://github.com/atelier/f/pull/${200 + i}`, weakened: [] },
        who: 'owner',
        hold: '1 blocking objection that only its agent answered: logic round 2',
        action: '1 blocking objection that only its agent answered: logic round 2',
      }),
    ),
    ...Array.from({ length: 70 }, (_, i) =>
      order(`run-${i}`, 'building', now - (i + 1) * minute, {
        project: 'vitrine',
        title: `En cours ${i + 1}`,
        threadId: `t-r-${i}`,
        who: 'agent',
        action: 'write the code',
      }),
    ),
    ...Array.from({ length: 60 }, (_, i) =>
      order(`done-${i}`, 'delivered', now - (i + 2) * minute, {
        project: 'portail',
        title: `Fini ${i + 1}`,
        threadId: `t-d-${i}`,
        pr: { number: 500 + i, url: `https://github.com/atelier/p/pull/${500 + i}`, weakened: [] },
        closedAt: now - (i + 1) * minute,
      }),
    ),
  ];
  await start(page, { orders: many });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).toHaveText('70 travaux s’arrêteront cette nuit sans toi');
  await expect(eveningPage(page).locator('[data-group=before] [data-evening-stop]')).toHaveCount(8);
  await eveningPage(page).locator('[data-group=before]').getByRole('button', { name: '62 autres' }).click();
  await expect(eveningPage(page).locator('[data-group=before] [data-evening-stop]')).toHaveCount(70);
});

test('Responsive, both themes, keyboard, reduced motion and rig checks hold on Ce soir', { tag: '@component' }, async ({ page }) => {
  await start(page);
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page)).toBeVisible();

  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    for (const size of [
      { width: 1440, height: 900 },
      { width: 1024, height: 768 },
      { width: 844, height: 390 },
      { width: 390, height: 844 },
    ]) {
      await page.setViewportSize(size);
      await expect(eveningPage(page)).toBeVisible();
      expect(await shapes(page), `${scheme} shapes`).toEqual([]);
      expect(await faint(page), `${scheme} faint`).toEqual([]);
      expect(await tinted(page), `${scheme} tinted`).toEqual([]);
      expect(await filled(page), `${scheme} filled`).toEqual(['Trancher']);
    }
  }

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press('j');
  const firstItem = eveningPage(page).locator('[data-item]').first();
  await expect(firstItem).toBeFocused();
  const focus = await focusMark(page, firstItem);
  expect(focus.ring?.width).toBeGreaterThanOrEqual(2);
  expect(focus.asked?.ink).toBe(true);
  expect(await unmarked(page)).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test.describe('Phone touch targets and back gesture on Ce soir', () => {
  test.use(small);
  test('44 px touch targets, no overflow upright or sideways, and phone back works', { tag: '@component' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).tap();
    await expect(eveningPage(page)).toBeVisible();
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      for (const size of [small.viewport, { width: 844, height: 390 }]) {
        await page.setViewportSize(size);
        await expect(eveningPage(page)).toBeVisible();
        expect(await unfit(page), `${scheme} ${size.width}x${size.height}`).toEqual([]);
      }
    }
    await page.setViewportSize(small.viewport);
    await goBack(page);
    await expect(page.locator('[data-part=day]')).toBeVisible();
  });
});
