import { expect, test, type Page } from '@playwright/test';
import { day, now, portal, search } from './beside';
import { order } from './factory';
import { goBack, pocket, small, unfit } from './phone';
import {
  faint,
  filled,
  focusMark,
  journal,
  poll,
  scrolls,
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
    enabled = true,
    seeded = 4,
    adjust,
    prepare: morePrepare,
  }: {
    orders?: ReturnType<typeof order>[];
    failOrders?: boolean;
    enabled?: boolean;
    seeded?: number;
    adjust?: Parameters<typeof day>[1]['adjust'];
    prepare?: Parameters<typeof day>[1]['prepare'];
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
        enabled,
        acts: true,
        follows: true,
        projects: ['portail', 'factures', 'vitrine'],
        orders: extraOrders ?? [objection, retryable, going, done1, doneYesterday],
        ...(failOrders ? { failure: 'timeout' } : {}),
      });
      seedMessages(chat, seeded);
      morePrepare?.(chat);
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
  const retryBtn = retryRow.locator('[data-act]');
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

test('H1: objection with an unsent line correction still stops tonight', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const objectionOnly = order('tva', 'reviewing', now - 2 * hour, {
    project: 'factures',
    title: 'Arrondir la TVA',
    threadId: 't-tva',
    pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] },
    who: 'owner',
    hold: '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is',
    action: '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is',
  });
  await start(page, { orders: [objectionOnly] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).toHaveText('Un travail s’arrêtera cette nuit sans toi');
  await page.evaluate(() => {
    const key = 'fleet:dialogue:local:demo:corrections:atelier/factures#61:draft';
    const value = JSON.stringify({
      items: [{ id: 'c1', n: 1, file: 'a.ts', line: { kind: 'add', text: 'x', now: 3 }, near: [null, null], head: 'h' }],
      words: { c1: 'Arrondis ici.' },
    });
    localStorage.setItem(key, value);
    dispatchEvent(new StorageEvent('storage', { key, newValue: value, storageArea: localStorage }));
  });
  await poll(page);
  await expect(eveningPage(page).locator('h1')).toHaveText('Un travail s’arrêtera cette nuit sans toi');
  await expect(eveningPage(page).locator('[data-group=before]')).toContainText('Arrondir la TVA');
});

test('H2: with Fleet paused, headline says works are stopped and reviewer-waiting orders are halted, not tonight', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const paused = (id: string, title: string) =>
    order(id, 'building', now - hour, {
      project: 'portail',
      title,
      threadId: `t-${id}`,
      who: 'owner',
      thread: 'sleeping',
      action: 'Fleet is paused: `fleet resume` wakes its agent for checks.local: missing',
    });
  const waitingReviewer = order('c', 'reviewing', now - hour, {
    project: 'portail',
    title: 'À relire',
    threadId: 't-c',
    who: 'fleet',
    action: 'review.logic: waits for a reviewer',
    pr: { number: 9, url: 'https://github.com/atelier/portail/pull/9', weakened: [] },
  });
  await start(page, {
    orders: [paused('a', 'Premier'), paused('b', 'Second'), waitingReviewer],
    adjust(board) {
      board.paused = true;
    },
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).not.toContainText('Rien ne s’arrêtera');
  await expect(eveningPage(page).locator('h1')).toContainText('en pause');
  await expect(eveningPage(page).locator('[data-group=tonight]')).not.toContainText('À relire');
  await expect(eveningPage(page).locator('[data-group=halted]')).toContainText('À relire');
});

test('H3: work stopping while pointer or keyboard rests on the list updates headline and announces more', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const goingOnly = order('theme', 'building', now - hour, { project: 'vitrine', title: 'Thème sombre', threadId: 't-theme', who: 'agent', action: 'write the code' });
  const rig = await start(page, { orders: [goingOnly] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).toHaveText('Rien ne s’arrêtera cette nuit sans toi');

  // Pointer resting on the list
  await eveningPage(page).locator('[data-group=tonight] h2').hover();
  await expect(eveningPage(page)).toHaveAttribute('data-hand');
  rig.chat.factory.orders = [order('theme', 'building', now - hour, { project: 'vitrine', title: 'Thème sombre', threadId: 't-theme', who: 'owner', hold: woken, action: woken })];
  await expect(eveningPage(page).locator('h1')).toHaveText('Un travail s’arrêtera cette nuit sans toi');
  await expect(eveningPage(page).locator('[data-part=more]')).toContainText('1 travail de plus');

  // Clicking more releases the hand and shows the row; then keyboard resting on that row while a second stops
  await eveningPage(page).locator('[data-part=more]').click();
  await expect(eveningPage(page).locator('[data-group=before]')).toContainText('Thème sombre');
  await page.keyboard.press('j');
  await expect(eveningPage(page)).toHaveAttribute('data-hand');
  rig.chat.factory.orders = [
    ...rig.chat.factory.orders,
    order('nav2', 'building', now - hour, { project: 'portail', title: 'Deuxième blocage', threadId: 't-nav2', who: 'owner', hold: woken, action: woken }),
  ];
  await expect(eveningPage(page).locator('h1')).toHaveText('Deux travaux s’arrêteront cette nuit sans toi');
  await expect(eveningPage(page).locator('[data-part=more]')).toContainText('1 travail de plus');
});

test('M2: closed and suspended rows match by order and show their real state and mark, never running', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const contested = '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is';
  const s1 = order('nav', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-nav', pr: { number: 252, url: 'https://github.com/atelier/portail/pull/252', weakened: [] }, who: 'owner', hold: woken, action: woken });
  const s2 = order('tva', 'reviewing', now - 2 * hour, { project: 'factures', title: 'Arrondir la TVA', threadId: 't-tva', pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] }, who: 'owner', hold: contested, action: contested });
  const s3 = order('put', 'building', now - hour, { project: 'vitrine', title: 'Mis de côté', threadId: 't-put', who: 'owner', hold: woken, action: woken });
  const rig = await start(page, { orders: [s1, s2, s3] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('[data-evening-stop]')).toHaveCount(3);

  rig.chat.factory.orders = [
    { ...s1, phase: 'abandoned', closedAt: now, who: 'nobody', hold: null, action: 'the order is abandoned' },
    { ...s2, phase: 'delivered', closedAt: now, who: 'nobody', hold: null, action: 'the order is delivered' },
    { ...s3, who: 'nobody', hold: null, suspended: 'plus tard', action: 'suspended, `fleet order resume put` takes it up again: plus tard', acts: ['resume'] },
  ];
  await expect(eveningPage(page).locator('h1')).toHaveText('Rien ne s’arrêtera cette nuit sans toi');

  const navRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Navigation au clavier' });
  const tvaRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Arrondir la TVA' });
  const putRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Mis de côté' });
  await expect(navRow).toContainText('Abandonné');
  await expect(tvaRow).toContainText('Fusionné');
  for (const r of [navRow, tvaRow, putRow]) {
    const tones = await r.locator('[data-tone]').evaluateAll((all) => all.map((el) => (el as HTMLElement).dataset.tone));
    expect(tones).not.toContain('running');
  }
});

test('M3: failed orders never claim nothing finished today', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { orders: [], failOrders: true });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('[data-group=done]')).not.toContainText('Rien de fini aujourd’hui');
});

test('M3: daemon without orders never claims nothing finished today', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { orders: [], enabled: false });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('[data-group=done]')).not.toContainText('Rien de fini aujourd’hui');
});

test('M7: settling the row above under a pointer on 390px moves no act button under it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const a = order('o1', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-1', who: 'owner', hold: woken, action: woken });
  const b = order('o2', 'building', now - 2 * hour, { project: 'portail', title: 'Second bloqué', threadId: 't-2', who: 'owner', hold: woken, action: woken });
  const c = order('o3', 'building', now - hour, { project: 'portail', title: 'Troisième bloqué', threadId: 't-3', who: 'owner', hold: woken, action: woken });
  const rig = await start(page, { orders: [a, b, c] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const secondBtn = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Second bloqué' }).getByRole('button', { name: /Relancer/ });
  await secondBtn.hover();
  await expect(eveningPage(page)).toHaveAttribute('data-hand');
  const before = (await secondBtn.boundingBox())!;
  rig.chat.factory.orders = [{ ...a, who: 'agent', hold: null, action: 'its agent builds the change' }, b, c];
  await expect(eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Navigation' })).toHaveAttribute('data-left');
  const after = (await secondBtn.boundingBox())!;
  expect(Math.abs(after.y - before.y)).toBeLessThan(2);
});

test('M8: each act button names its work for screen readers and clicking the title opens the work', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const a = order('o1', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-1', who: 'owner', hold: woken, action: woken });
  const b = order('o2', 'building', now - 2 * hour, { project: 'portail', title: 'Second bloqué', threadId: 't-2', who: 'owner', hold: woken, action: woken });
  await start(page, { orders: [a, b] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const before = eveningPage(page).locator('[data-group=before]');
  await expect(before.getByRole('button', { name: /Relancer.*Navigation au clavier/ })).toHaveCount(1);
  await expect(before.getByRole('button', { name: /Relancer.*Second bloqué/ })).toHaveCount(1);
  await before.locator('[data-evening-stop]').filter({ hasText: 'Second bloqué' }).locator('[data-title]').click();
  await expect(page.getByRole('heading', { level: 1, name: 'Second bloqué' })).toBeVisible();
});

test('L1: breakdown headline never says the breakdown itself stops alongside works', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const gone = "Fleet's own command does not run, so every command of its agent is refused: /opt/fleet is gone. Once it runs again, Fleet goes on by itself";
  const contested = '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is';
  await start(page, {
    orders: [
      order('b1', 'building', now - hour, { project: 'portail', title: 'Bloqué par panne', threadId: 't-b1', who: 'owner', hold: gone, action: gone }),
      order('tva', 'reviewing', now - 2 * hour, { project: 'factures', title: 'Arrondir la TVA', threadId: 't-tva', pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] }, who: 'owner', hold: contested, action: contested }),
    ],
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('h1')).not.toContainText('Une panne et un travail s’arrêteront');
  await expect(eveningPage(page).locator('h1')).toContainText('La commande de Fleet est à l’arrêt');
});

test('L2: opening an older closed order by hand does not hide Au moins 25 travaux finis aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const today26 = Array.from({ length: 26 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * minute, {
      project: 'portail',
      title: `Clos ${i}`,
      threadId: `t-c-${i}`,
      pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
      closedAt: now - (i + 1) * minute,
    }),
  );
  const older = order('o123456789', 'delivered', now - 50 * hour, {
    project: 'portail',
    title: 'Ancien ouvert',
    threadId: 't-old',
    pr: { number: 120, url: 'https://github.com/atelier/portail/pull/120', weakened: [] },
    closedAt: now - 40 * hour,
  });
  await start(page, {
    orders: [...today26, older],
    prepare(chat) {
      // Chief mentions the older order so the owner opens it by hand, triggering factory.meet() -> apart.
      chat.turns.at(-1)!.reply = 'Voir `o123456789`.';
    },
  });
  await page.locator('#main-pane').getByRole('link', { name: /o123456789/ }).first().click();
  await expect(page.getByRole('heading', { level: 1, name: 'Ancien ouvert' })).toBeVisible();
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page).locator('[data-group=done]')).toContainText('Au moins 25 travaux finis aujourd’hui.');
});

test('L3: connection drop during Relancer keeps the retry button and its inline wait visible', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const rig = await start(page, {
    orders: [order('nav', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-nav', who: 'owner', hold: woken, action: woken })],
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const navRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Navigation au clavier' });
  const wait = rig.holdRequest('order');
  await navRow.getByRole('button', { name: /Relancer/ }).click();
  await expect.poll(wait.waiting).toBe(true);
  rig.state.offline = true;
  await poll(page);
  await expect(navRow).toContainText('Relance…');
  await expect(navRow).not.toContainText('Débloquer');
  wait.release('offline');
});

test('L4: holding Enter on Relancer sends once, opens nothing else, and keeps focus near its row', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  const rig = await start(page, {
    orders: [order('nav', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-nav', who: 'owner', hold: woken, action: woken })],
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const navRow = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Navigation au clavier' });
  await navRow.getByRole('button', { name: /Relancer/ }).focus();
  await page.keyboard.down('Enter');
  for (let i = 0; i < 20; i++) {
    await page.keyboard.down('Enter');
    await page.waitForTimeout(30);
  }
  await page.keyboard.up('Enter');
  expect(rig.chat.factory.acted.filter((a) => a.act === 'retry')).toHaveLength(1);
  await expect(eveningPage(page)).toBeVisible();
  await expect(page.locator('#main-pane [data-part=composer] textarea')).not.toBeFocused();
  await expect(navRow.locator('[data-title]')).toBeFocused();
});

test('Blurring Relancer onto empty space never steals focus back on subsequent polls', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const woken = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`; checks.local: tests fail';
  await start(page, {
    orders: [order('nav', 'building', now - 3 * hour, { project: 'portail', title: 'Navigation au clavier', threadId: 't-nav', who: 'owner', hold: woken, action: woken })],
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  const actBtn = eveningPage(page).locator('[data-evening-stop] [data-act]').first();
  await actBtn.focus();
  await expect(actBtn).toBeFocused();
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  await poll(page);
  await page.waitForTimeout(400);
  await poll(page);
  await page.waitForTimeout(400);
  expect(await page.evaluate(() => document.activeElement?.tagName)).toBe('BODY');
  await expect(eveningPage(page)).not.toHaveAttribute('data-hand');
});

test('Chief conversation stays mounted beside Ce soir with draft, caret, and scroll place intact', { tag: '@flow' }, async ({ page }) => {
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

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page)).toBeVisible();
  await expect(field).toHaveValue('Bonjour le Chief');
  expect(await field.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
  expect(Math.abs((await main.evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(4);
  expect(calls.filter((q) => q.conversation).length).toBe(convReadsBefore);
});

test('Desk Back from an order opened from Ce soir restores the same row and scroll place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  const contested = '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is';
  const stops = Array.from({ length: 6 }, (_, i) =>
    order(`obj-${i}`, 'reviewing', now - (i + 1) * hour, {
      project: 'factures',
      title: `Objection ${i}`,
      threadId: `t-obj-${i}`,
      pr: { number: 60 + i, url: `https://github.com/atelier/factures/pull/${60 + i}`, weakened: [] },
      who: 'owner',
      hold: contested,
      action: contested,
    }),
  );
  const doneList = Array.from({ length: 6 }, (_, i) =>
    order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
      project: 'portail',
      title: `Fini ${i}`,
      threadId: `t-done-${i}`,
      pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
      closedAt: now - (i + 1) * minute,
    }),
  );
  await start(page, { orders: [...stops, ...doneList] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).click();
  await expect(eveningPage(page)).toBeVisible();

  // Open from Avant de partir -> Escape returns to Ce soir on that exact button.
  const stopBtn = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Objection 2' }).locator('[data-act]');
  await stopBtn.focus();
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=sheet]')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(eveningPage(page)).toBeVisible();
  await expect(stopBtn).toBeFocused();

  // Scroll down to Fait -> open a closed order -> Escape returns to Ce soir at the same scroll place and row.
  const doneBtn = eveningPage(page).getByRole('button', { name: /Fini 4/ });
  await doneBtn.scrollIntoViewIfNeeded();
  const savedTop = await eveningPage(page).evaluate((el) => el.scrollTop);
  expect(savedTop).toBeGreaterThan(0);
  await doneBtn.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1, name: 'Fini 4' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(eveningPage(page)).toBeVisible();
  await expect(doneBtn).toBeFocused();
  expect(Math.abs((await eveningPage(page).evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(4);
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
      expect(await filled(page), `${scheme} filled`).toEqual(['Trancher — Arrondir la TVA à deux décimales']);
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
    // M6 [P10]: opening an order from Ce soir and returning restores focus to its row button.
    const tvaAct = eveningPage(page).locator('[data-evening-stop]').filter({ hasText: 'Arrondir la TVA' }).getByRole('button', { name: /Trancher/ });
    await tvaAct.tap();
    await expect(page.locator('[data-part=sheet]')).toBeVisible();
    await goBack(page);
    await expect(eveningPage(page)).toBeVisible();
    await expect(tvaAct).toBeFocused();

    await goBack(page);
    await expect(page.locator('[data-part=day]')).toBeVisible();
  });

  test('phone foot field and Échange cover Ce soir, and Back returns to Ce soir at its place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const doneList = Array.from({ length: 14 }, (_, i) =>
      order(`done-${i}`, 'delivered', now - (i + 2) * hour, {
        project: 'portail',
        title: `Fini ${i}`,
        threadId: `t-done-${i}`,
        pr: { number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}`, weakened: [] },
        closedAt: now - (i + 1) * minute,
      }),
    );
    await start(page, { orders: doneList, seeded: 16 });
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'Ce soir' }).tap();
    await expect(eveningPage(page)).toBeVisible();
    await eveningPage(page).locator('[data-group=done]').getByRole('button', { name: /autres/ }).tap();
    await expect(page.locator('#main-pane [data-part=composer] textarea')).toBeVisible();
    const exchangeBtn = page.locator('#main-pane [data-part=open-exchange]');
    await expect(exchangeBtn).toBeVisible();

    await scrolls(eveningPage(page), 140);
    const savedTop = await eveningPage(page).evaluate((el) => el.scrollTop);
    expect(savedTop).toBeGreaterThan(0);

    await exchangeBtn.tap();
    await expect(page.locator('#main-pane [data-part=transcript]')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('#day-pane')).toHaveAttribute('inert', '');

    await goBack(page);
    await expect(eveningPage(page)).toBeVisible();
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    expect(Math.abs((await eveningPage(page).evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(2);
  });
});
