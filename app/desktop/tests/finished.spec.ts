import { expect, test, type Page } from '@playwright/test';
import { day, now, portal, search } from './beside';
import { order } from './factory';
import { goBack, pocket, small, unfit } from './phone';
import {
  faint,
  filled,
  focusMark,
  journal,
  scrolls,
  seedMessages,
  shapes,
  tinted,
  unmarked,
  visit,
} from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const minute = 60_000;
const hour = 60 * minute;
const dayMs = 24 * hour;
const finishedPage = (page: Page) => page.locator('[data-part=finished]');

async function start(
  page: Page,
  {
    orders: extraOrders,
    pageSize = 25,
    failOrders = false,
    seeded = 4,
    adjust,
  }: {
    orders?: ReturnType<typeof order>[];
    pageSize?: number;
    failOrders?: boolean;
    seeded?: number;
    adjust?: Parameters<typeof day>[1]['adjust'];
  } = {},
) {
  const closed = extraOrders ?? [
    order('photo', 'delivered', now - 4 * hour, {
      project: 'portail',
      title: 'Photo de profil',
      threadId: 't-photo',
      pr: { number: 249, url: 'https://github.com/atelier/portail/pull/249', weakened: [] },
      closedAt: now - 30 * minute,
    }),
    order('prices', 'delivered', now - 5 * hour, {
      project: 'factures',
      title: 'Historique des prix',
      threadId: 't-prices',
      pr: { number: 60, url: 'https://github.com/atelier/factures/pull/60', weakened: [] },
      closedAt: now - 2 * hour,
    }),
    order('err', 'abandoned', now - 30 * hour, {
      project: 'vitrine',
      title: 'Page d’erreur',
      threadId: 't-err',
      pr: { number: 41, url: 'https://github.com/atelier/vitrine/pull/41', weakened: [] },
      closedAt: now - dayMs - hour,
    }),
  ];

  return day(page, {
    subjects: [{ ...portal, state: 'working' }, { ...search }],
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
        size: pageSize,
        projects: ['portail', 'factures', 'vitrine'],
        orders: closed,
        ...(failOrders ? { failure: 'timeout' } : {}),
      });
      seedMessages(chat, seeded);
    },
  });
}

test('Travaux finis opens from Aujourd’hui and Ctrl+K, groups by day, filters by project, and opens order sheet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page);

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page)).toBeVisible();
  await expect(page.locator('[data-tab=apart]')).toContainText('Travaux finis');

  await expect.poll(async () => {
    const title = (await finishedPage(page).locator('h1').innerText()).trim();
    const count = await finishedPage(page).locator('[data-finished-order]').count();
    return { title, count };
  }).toEqual({
    title: 'Trois travaux finis',
    count: 3,
  });

  // Grouped by local calendar day.
  await expect(finishedPage(page).locator('section h2').nth(0)).toHaveText('Aujourd’hui');
  await expect(finishedPage(page).locator('section h2').nth(1)).toHaveText('Hier');

  // Filter by project.
  const filter = finishedPage(page).getByRole('group', { name: 'Projet' });
  await filter.getByRole('button', { name: 'factures' }).click();
  await expect(filter.getByRole('button', { name: 'factures' })).toHaveAttribute('aria-pressed', 'true');
  await expect(finishedPage(page).locator('h1')).toHaveText('Un travail fini dans factures');
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(1);
  await expect(finishedPage(page)).toContainText('Historique des prix');

  // Reset filter to Tous.
  await filter.getByRole('button', { name: 'Tous' }).click();
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(3);

  // Clicking a row opens the order sheet.
  await finishedPage(page).getByRole('button', { name: /Photo de profil/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Photo de profil' })).toBeVisible();

  // Ctrl+K opens Travaux finis directly.
  await page.keyboard.press('Control+k');
  await page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox').fill('Travaux finis');
  await page.keyboard.press('Enter');
  await expect(finishedPage(page)).toBeVisible();
});

test('Odd order: 200 closed items paginate truthfully with "Au moins", never double-load on rapid clicks, and survive daemon restart during slow more()', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  let daemonPid = 1001;
  const manyClosed = Array.from({ length: 200 }, (_, i) =>
    order(`done-${i}`, i % 5 === 0 ? 'abandoned' : 'delivered', now - (i + 2) * hour, {
      project: i % 2 === 0 ? 'portail' : 'factures',
      title: `Travail clos ${i + 1}`,
      threadId: `t-c-${i}`,
      pr: { number: 300 + i, url: `https://github.com/atelier/p/pull/${300 + i}`, weakened: [] },
      closedAt: now - (i + 1) * minute,
    }),
  );
  const rig = await start(page, {
    orders: manyClosed,
    pageSize: 25,
    adjust(board) {
      board.daemon = { pid: daemonPid, startedAt: new Date(now).toISOString() };
    },
  });

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page).locator('h1')).toHaveText('Au moins 25 travaux finis');
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(25);

  // Hold the `orders` call with `before` and click Charger plus twice rapidly: only ONE `before` call fires.
  const origHandle = rig.chat.factory.handle;
  let releaseMore!: () => void;
  const moreGate = new Promise<void>((resolve) => (releaseMore = resolve));
  let moreCalls = 0;
  rig.chat.factory.handle = (async (q) => {
    if ('before' in q) {
      moreCalls += 1;
      if (moreCalls === 1) await moreGate;
    }
    return origHandle(q);
  }) as typeof origHandle;

  const loadMore = finishedPage(page).locator('[data-part=load-more]');
  await loadMore.click();
  await expect.poll(() => moreCalls).toBe(1);
  await loadMore.click({ force: true });
  expect(moreCalls).toBe(1);

  // Daemon restarts while that slow `more()` is still in flight: page must not freeze and stale reply must not corrupt new connection.
  daemonPid = 99999;
  await rig.refresh();
  releaseMore();

  // After restart settles, `Charger plus` is usable again (not stuck busy) and loads the next 25 cleanly.
  await expect(loadMore).toBeEnabled();
  await loadMore.click();
  await expect(finishedPage(page).locator('h1')).toHaveText('Au moins 50 travaux finis');
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(50);
});

test('Odd order: slow more() reply arriving after navigating elsewhere does not steal focus', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyClosed = Array.from({ length: 40 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: 'portail',
      title: `Clos ${i + 1}`,
      threadId: `t-s-${i}`,
      closedAt: now - (i + 1) * minute,
    }),
  );
  const rig = await start(page, { orders: manyClosed, pageSize: 25 });
  const origHandle = rig.chat.factory.handle;
  let releaseMore!: () => void;
  const gate = new Promise<void>((r) => (releaseMore = r));
  let hit = false;
  rig.chat.factory.handle = (async (q) => {
    if ('before' in q && !hit) {
      hit = true;
      await gate;
    }
    return origHandle(q);
  }) as typeof origHandle;

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await finishedPage(page).locator('[data-part=load-more]').click();
  await expect.poll(() => hit).toBe(true);
  await visit(page, 'Aujourd’hui');
  await expect(page.locator('[data-part=day]')).toBeVisible();
  releaseMore();
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test('Odd order: empty list and failing orders source both stay clean and honest', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { orders: [] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page).locator('h1')).toHaveText('Aucun travail fini');
});

test('M3: failing orders source shows warning without claiming Aucun travail fini', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { failOrders: true });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page)).toBeVisible();
  await expect(finishedPage(page)).toContainText('Il manque les ordres à cette page.');
  await expect(finishedPage(page).locator('h1')).not.toHaveText('Aucun travail fini');
});

test('M4: rows appended by Charger plus show at once even while the pointer stays on the list', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyClosed = Array.from({ length: 60 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: i % 2 ? 'factures' : 'portail',
      title: `Clos ${i}`,
      threadId: `t-m4-${i}`,
      pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
      closedAt: now - (i + 1) * minute,
    }),
  );
  const rig = await start(page, { orders: manyClosed, pageSize: 25 });
  const { handle } = rig.chat.factory;
  let free!: () => void;
  const gate = new Promise<void>((done) => (free = done));
  rig.chat.factory.handle = (async (q: Parameters<typeof handle>[0]) => {
    if ('before' in q) await gate;
    return handle(q);
  }) as typeof handle;

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  const more = finishedPage(page).locator('[data-part=load-more]');
  await more.click();
  const box = (await more.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2 + 3, box.y + box.height / 2 + 1);
  free();
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(50);
});

test('M5: failed Charger plus reports the error beside its button without marking the whole list stale', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyClosed = Array.from({ length: 60 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: i % 2 ? 'factures' : 'portail',
      title: `Clos ${i}`,
      threadId: `t-m5-${i}`,
      closedAt: now - (i + 1) * minute,
    }),
  );
  const rig = await start(page, { orders: manyClosed, pageSize: 25 });
  const { handle } = rig.chat.factory;
  rig.chat.factory.handle = (async (q: Parameters<typeof handle>[0]) => ('before' in q ? 'timeout' : handle(q))) as typeof handle;

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await finishedPage(page).locator('[data-part=load-more]').click();
  const err = finishedPage(page).locator('[data-part=more-error]');
  await expect(err).toBeVisible();
  await expect(err).toBeInViewport();
  await expect(finishedPage(page).locator('[data-part=top]')).not.toContainText('datent de');
});

test('L6: loading the last page via keyboard moves focus to the first newly loaded row, not h1', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyClosed = Array.from({ length: 40 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: 'portail',
      title: `Clos ${i}`,
      threadId: `t-l6-${i}`,
      closedAt: now - (i + 1) * minute,
    }),
  );
  await start(page, { orders: manyClosed, pageSize: 25 });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(25);
  await expect(finishedPage(page).locator('h1')).toBeFocused();
  const more = finishedPage(page).locator('[data-part=load-more]');
  await more.focus();
  await expect(more).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(finishedPage(page).locator('[data-finished-order]')).toHaveCount(40);
  await expect(finishedPage(page).locator('h1')).not.toBeFocused();
  await expect(finishedPage(page).getByRole('button', { name: /Clos 25/ })).toBeFocused();
});

test('Failed Plus anciens in Usine reports the error beside its button in the same words as Travaux finis', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyClosed = Array.from({ length: 60 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: i % 2 ? 'factures' : 'portail',
      title: `Clos ${i}`,
      threadId: `t-u-${i}`,
      closedAt: now - (i + 1) * minute,
    }),
  );
  const rig = await start(page, { orders: manyClosed, pageSize: 25 });
  const { handle } = rig.chat.factory;
  rig.chat.factory.handle = (async (q: Parameters<typeof handle>[0]) => ('before' in q ? 'timeout' : handle(q))) as typeof handle;

  await visit(page, 'Usine');
  await page.getByRole('button', { name: 'Terminés' }).click();
  await page.getByRole('button', { name: 'Plus anciens' }).click();
  const err = page.locator('[data-part=more-error]');
  await expect(err).toBeVisible();
  await expect(err).toContainText('Impossible de charger les ordres plus anciens');
});

test('Chief conversation stays mounted beside Travaux finis with draft, caret, and scroll place intact', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const rig = await start(page, { seeded: 24 });
  const calls = journal(rig.chat);
  const field = page.locator('#main-pane [data-part=composer] textarea');
  const main = page.locator('#main-pane main');
  await expect(main).toContainText('Tour 23');

  await field.fill('Bonjour le Chief');
  await field.evaluate((el: HTMLTextAreaElement) => {
    el.focus();
    el.setSelectionRange(7, 7);
    el.dispatchEvent(new Event('select'));
  });
  await scrolls(main, 360);
  const savedTop = await main.evaluate((el) => el.scrollTop);
  expect(savedTop).toBeGreaterThan(250);
  const convReadsBefore = calls.filter((q) => q.conversation).length;

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page)).toBeVisible();
  await expect(field).toHaveValue('Bonjour le Chief');
  expect(await field.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
  expect(Math.abs((await main.evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(4);
  expect(calls.filter((q) => q.conversation).length).toBe(convReadsBefore);
});

test('Desk Back from an order opened from Travaux finis restores project filter, row focus, and scroll place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 520 });
  const manyClosed = Array.from({ length: 40 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: i % 2 ? 'factures' : 'portail',
      title: `Clos ${i}`,
      threadId: `t-db-${i}`,
      pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
      closedAt: now - (i + 1) * minute,
    }),
  );
  await start(page, { orders: manyClosed, pageSize: 25 });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await finishedPage(page).getByRole('group', { name: 'Projet' }).getByRole('button', { name: 'factures' }).click();
  await expect(finishedPage(page).locator('h1')).toHaveText(/dans factures/);

  const target = finishedPage(page).getByRole('button', { name: /Clos 23/ });
  await target.scrollIntoViewIfNeeded();
  const savedTop = await finishedPage(page).evaluate((el) => el.scrollTop);
  expect(savedTop).toBeGreaterThan(0);
  await target.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Clos 23' })).toBeVisible();

  await page.keyboard.press('Escape');
  await expect(finishedPage(page)).toBeVisible();
  await expect(finishedPage(page).locator('h1')).toHaveText(/dans factures/);
  await expect(finishedPage(page).getByRole('button', { name: /Clos 23/ })).toBeFocused();
  expect(Math.abs((await finishedPage(page).evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(4);
});

test('Responsive, both themes, keyboard, reduced motion and rig checks hold on Travaux finis', { tag: '@component' }, async ({ page }) => {
  await start(page);
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finishedPage(page)).toBeVisible();

  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    for (const size of [
      { width: 1440, height: 900 },
      { width: 1024, height: 768 },
      { width: 844, height: 390 },
      { width: 390, height: 844 },
    ]) {
      await page.setViewportSize(size);
      await expect(finishedPage(page)).toBeVisible();
      expect(await shapes(page), `${scheme} shapes`).toEqual([]);
      expect(await faint(page), `${scheme} faint`).toEqual([]);
      expect(await tinted(page), `${scheme} tinted`).toEqual([]);
      expect(await filled(page), `${scheme} filled`).toEqual([]);
    }
  }

  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press('j');
  const firstRow = finishedPage(page).locator('[data-item]').first();
  await expect(firstRow).toBeFocused();
  const focus = await focusMark(page, firstRow);
  expect(focus.ring?.width).toBeGreaterThanOrEqual(2);
  expect(focus.asked?.ink).toBe(true);
  expect(await unmarked(page)).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test.describe('Phone touch targets and back gesture on Travaux finis', () => {
  test.use(small);
  test('44 px touch targets, scrollable project filter without page overflow, and phone back works', { tag: '@component' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).tap();
    await expect(finishedPage(page)).toBeVisible();
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      for (const size of [small.viewport, { width: 844, height: 390 }]) {
        await page.setViewportSize(size);
        await expect(finishedPage(page)).toBeVisible();
        expect(await unfit(page), `${scheme} ${size.width}x${size.height}`).toEqual([]);
      }
    }
    await page.setViewportSize(small.viewport);
    await goBack(page);
    await expect(page.locator('[data-part=day]')).toBeVisible();
  });

  test('M6 [P9]: phone back from an order sheet restores project filter, scroll position, and row focus', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const manyClosed = Array.from({ length: 40 }, (_, i) =>
      order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
        project: i % 2 ? 'factures' : 'portail',
        title: `Clos ${i}`,
        threadId: `t-p9-${i}`,
        pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
        closedAt: now - (i + 1) * minute,
      }),
    );
    await start(page, { orders: manyClosed, pageSize: 25 });
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).tap();
    await finishedPage(page).getByRole('group', { name: 'Projet' }).getByRole('button', { name: 'factures' }).tap();
    await expect(finishedPage(page).locator('h1')).toHaveText(/dans factures/);
    const target = finishedPage(page).getByRole('button', { name: /Clos 23/ });
    await target.tap();
    await expect(page.locator('[data-part=sheet]')).toBeVisible();
    await goBack(page);
    await expect(finishedPage(page)).toBeVisible();
    await expect(finishedPage(page).locator('h1')).toHaveText(/dans factures/);
    await expect(finishedPage(page).getByRole('button', { name: /Clos 23/ })).toBeInViewport();
    await expect(finishedPage(page).getByRole('button', { name: /Clos 23/ })).toBeFocused();
  });

  test('phone foot field and Échange cover Travaux finis, and Back returns to Travaux finis at its place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const manyClosed = Array.from({ length: 25 }, (_, i) =>
      order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
        project: i % 2 ? 'factures' : 'portail',
        title: `Clos ${i}`,
        threadId: `t-pe-${i}`,
        pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
        closedAt: now - (i + 1) * minute,
      }),
    );
    await start(page, { orders: manyClosed, pageSize: 25, seeded: 16 });
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).tap();
    await expect(finishedPage(page)).toBeVisible();
    await expect(page.locator('#main-pane [data-part=composer] textarea')).toBeVisible();
    const exchangeBtn = page.locator('#main-pane [data-part=open-exchange]');
    await expect(exchangeBtn).toBeVisible();

    await scrolls(finishedPage(page), 140);
    const savedTop = await finishedPage(page).evaluate((el) => el.scrollTop);
    expect(savedTop).toBeGreaterThan(0);

    await exchangeBtn.tap();
    await expect(page.locator('#main-pane [data-part=transcript]')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('#day-pane')).toHaveAttribute('inert', '');

    await goBack(page);
    await expect(finishedPage(page)).toBeVisible();
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    expect(Math.abs((await finishedPage(page).evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(2);
  });
});
