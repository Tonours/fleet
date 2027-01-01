import { expect, test, type Page } from '@playwright/test';
import { cause, day, night, now, portal, search } from './beside';
import { order } from './factory';
import { goBack, pocket, small, unfit } from './phone';
import {
  faint,
  filled,
  focusMark,
  journal,
  poll,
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
const backPage = (page: Page) => page.locator('[data-part=back]');
const field = (page: Page) => page.locator('#main-pane [data-part=composer] textarea');

async function start(
  page: Page,
  {
    orders: extraOrders,
    moved = night().moved,
    decided = {
      proposals: 1,
      items: [
        {
          id: 'dec-1',
          at: new Date(now - 30 * minute).toISOString(),
          by: 'chief',
          thread: 't2',
          asker: 'portail/filtres-de-recherche',
          question: 'Garder l’ordre des colonnes ?',
          answer: 'Oui.',
          why: null,
        },
        {
          id: 'dec-2',
          at: new Date(now - 20 * minute).toISOString(),
          by: 'chief',
          thread: 't2',
          asker: 'portail/filtres-de-recherche',
          question: 'Utiliser un cache court ?',
          answer: 'Oui.',
          why: null,
        },
      ],
    },
    asks = [{ ...cause, minutes: 45 }],
    failRead = false,
    seeded = 4,
    adjust,
  }: {
    orders?: ReturnType<typeof order>[];
    moved?: ReturnType<typeof night>['moved'] | null;
    decided?: { proposals: number; items: Array<Record<string, unknown>> } | null;
    asks?: Array<Record<string, unknown>>;
    failRead?: boolean;
    seeded?: number;
    adjust?: Parameters<typeof day>[1]['adjust'];
  } = {},
) {
  const readyPortal = order('redir', 'ready', now - 2 * hour, {
    project: 'portail',
    title: 'Corriger la redirection après la connexion',
    threadId: 't-redir',
    pr: { number: 251, url: 'https://github.com/atelier/portail/pull/251', weakened: [] },
    action: 'merge PR #251 on GitHub',
    who: 'owner',
  });
  const readyFactures = order('export', 'ready', now - 3 * hour, {
    project: 'factures',
    title: 'Exporter les factures en CSV',
    threadId: 't-export',
    pr: { number: 64, url: 'https://github.com/atelier/factures/pull/64', weakened: [] },
    action: 'merge PR #64 on GitHub',
    who: 'owner',
  });
  const objectionFactures = order('tva', 'reviewing', now - 4 * hour, {
    project: 'factures',
    title: 'Arrondir la TVA à deux décimales',
    threadId: 't-tva',
    pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] },
    who: 'owner',
    hold: '1 blocking objection that only its agent answered: logic round 2',
    action: '1 blocking objection that only its agent answered: logic round 2',
  });
  const blockedClients = order('imports', 'building', now - 5 * hour, {
    project: 'clients',
    title: 'Importer les contacts',
    threadId: 't-imports',
    pr: { number: 88, url: 'https://github.com/atelier/clients/pull/88', weakened: [] },
    who: 'owner',
    hold: 'its agent was woken 3 times and brought nothing new: checks.local: tests fail',
    action: 'its agent was woken 3 times and brought nothing new: checks.local: tests fail',
  });

  const rig = await day(page, {
    subjects: [
      { ...portal, state: 'working' },
      { ...search },
      { ...portal, id: 't-redir', agent: 'Léo', slug: 'redir', state: 'working' },
      { ...portal, id: 't-export', project: 'factures', agent: 'Iris', slug: 'export', state: 'working' },
      { ...portal, id: 't-tva', project: 'factures', agent: 'Maud', slug: 'tva', state: 'working' },
      { ...portal, id: 't-imports', project: 'clients', agent: 'Noé', slug: 'imports', state: 'working' },
    ],
    asks: asks as never,
    moved: moved === null ? undefined : moved,
    decided: decided === null ? undefined : (decided as never),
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
        projects: ['portail', 'factures', 'clients'],
        orders: extraOrders ?? [readyPortal, readyFactures, objectionFactures, blockedClients],
      });
      seedMessages(chat, seeded);
      if (moved === null) {
        const orig = chat.handle;
        chat.handle = ((q: Parameters<typeof orig>[0]) => {
          if (q.read) {
            return Promise.resolve({
              from: 1153,
              summary: 'Depuis ta dernière lecture, 2 actions enregistrées.',
              archive: [],
            });
          }
          return orig(q);
        }) as typeof orig;
      }
      if (failRead) {
        const orig = chat.handle;
        chat.handle = ((q: Parameters<typeof orig>[0]) => {
          if (q.read) return Promise.reject('timeout');
          return orig(q);
        }) as typeof orig;
      }
    },
  });
  return { ...rig, calls: journal(rig.chat) };
}

test('À ton retour opens from Aujourd’hui and Ctrl+K, groups waiting works by project, shows moved and settled, and matches headline count to rows', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page);

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();
  await expect(page.locator('[data-tab=apart]')).toContainText('À ton retour');

  // Headline count matches the exact waiting rows shown, in one poll.
  await expect.poll(async () => {
    const title = (await backPage(page).locator('h1').innerText()).trim();
    const count = await backPage(page).locator('[data-group^="project:"] [data-work]').count();
    return { title, count };
  }).toEqual({
    title: 'Cinq travaux t’attendent, dont deux à fusionner',
    count: 5,
  });

  // Grouped by project with truthful summaries.
  await expect(backPage(page).locator('[data-group="project:portail"]')).toContainText('Une question, un prêt à fusionner');
  await expect(backPage(page).locator('[data-group="project:factures"]')).toContainText('Un prêt à fusionner, une objection à trancher');
  await expect(backPage(page).locator('[data-group="project:clients"]')).toContainText('Un travail bloqué');

  // What moved since last reading and what the Chief settled.
  await expect(backPage(page).locator('[data-group=moved]')).toBeVisible();
  await expect(backPage(page).locator('[data-group=settled]')).toContainText('Le Chief a tranché deux questions et trié une proposition pour toi.');

  // « Voir lesquelles » leads to « Ce qu’il fait pour toi ».
  await backPage(page).locator('[data-group=settled]').getByRole('button', { name: 'Voir lesquelles' }).click();
  await expect(page.locator('[data-part=chief-page] h1')).toHaveText('Ce qu’il fait pour toi');

  // Re-open via Ctrl+K search palette.
  await page.keyboard.press('Control+k');
  await page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox').fill('retour');
  await page.keyboard.press('Enter');
  await expect(backPage(page).locator('h1')).toContainText('Cinq travaux');

  // Clicking a work opens its order sheet.
  await backPage(page).getByRole('button', { name: /Exporter les factures en CSV/ }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures en CSV' })).toBeVisible();
});

test('Odd order: slow read response arriving after leaving À ton retour does not steal focus or corrupt state', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const rig = await start(page);
  const wait = rig.holdRequest('read');

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();
  await field(page).fill('Brouillon gardé');

  // Leave before the slow read resolves.
  await visit(page, 'Aujourd’hui');
  await expect(page.locator('[data-part=day]')).toBeVisible();
  if (wait.waiting()) wait.pass();

  // Stay on Aujourd’hui with draft intact.
  await expect(page.locator('[data-part=day]')).toBeVisible();
  await expect(field(page)).toHaveValue('Brouillon gardé');
});

test('Odd order: failing read source shows warning and Recharger while keeping waiting works usable', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { failRead: true });

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();
  await expect(backPage(page).locator('[data-group="project:factures"]')).toContainText('Exporter les factures en CSV');
  await expect(backPage(page).locator('[data-group=moved]')).toContainText('Reprise à vérifier.');
  await expect(backPage(page).locator('[data-group=moved]').getByRole('button', { name: 'Recharger' })).toBeVisible();
});

test('Odd order: empty list stays clean with no invented counts', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { orders: [], asks: [], decided: { proposals: 0, items: [] }, moved: { ...night().moved, threads: [], prs: 0, deleted: 0 } });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page).locator('h1')).toHaveText('Rien ne t’attend');
  await expect(backPage(page).locator('[data-group=settled]')).toHaveCount(0);
});

test('Odd order: 200 waiting items fold safely by project and unfold with focus', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const manyOrders = Array.from({ length: 200 }, (_, i) =>
    order(`ord-${i}`, 'ready', now - (i + 1) * minute, {
      project: i % 2 === 0 ? 'portail' : 'factures',
      title: `Travail numéro ${i + 1}`,
      threadId: `t-many-${i}`,
      pr: { number: 1000 + i, url: `https://github.com/atelier/p/pull/${1000 + i}`, weakened: [] },
      action: `merge PR #${1000 + i} on GitHub`,
      who: 'owner',
    }),
  );
  await start(page, { orders: manyOrders, asks: [] });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page).locator('h1')).toContainText('200 travaux');
  const portalGroup = backPage(page).locator('[data-group="project:portail"]');
  await expect(portalGroup.locator('[data-work]')).toHaveCount(5);
  await portalGroup.getByRole('button', { name: '95 autres' }).click();
  await expect(portalGroup.locator('[data-work]')).toHaveCount(100);
});

test('Odd order: two windows stay consistent when an order closes in one', { tag: '@flow' }, async ({ browser }) => {
  const ctx = await browser.newContext({ timezoneId: 'Europe/Paris', viewport: { width: 1280, height: 820 } });
  const [one, two] = [await ctx.newPage(), await ctx.newPage()];
  const shared = [
    order('export', 'ready', now - 2 * hour, {
      project: 'factures',
      title: 'Exporter les factures en CSV',
      threadId: 't-export',
      pr: { number: 64, url: 'https://github.com/atelier/factures/pull/64', weakened: [] },
      action: 'merge PR #64 on GitHub',
      who: 'owner',
    }),
  ];
  const rig1 = await start(one, { orders: shared, asks: [] });
  const rig2 = await start(two, { orders: shared, asks: [] });
  await one.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await two.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(one).locator('h1')).toHaveText('Un travail est prêt à fusionner');
  await expect(backPage(two).locator('h1')).toHaveText('Un travail est prêt à fusionner');

  // The order is merged elsewhere: both windows reflect the new empty state on refresh.
  shared.length = 0;
  await Promise.all([rig1.refresh(), rig2.refresh()]);
  await expect(backPage(one).locator('h1')).toHaveText('Rien ne t’attend');
  await expect(backPage(two).locator('h1')).toHaveText('Rien ne t’attend');
  await ctx.close();
});

test('Odd order: list stays steady under a pointer while a poll updates works, and daemon restart keeps page alive', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  let daemonPid = 1001;
  const rig = await start(page, {
    adjust(board) {
      board.daemon = { pid: daemonPid, startedAt: new Date(now).toISOString() };
    },
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page).locator('h1')).toHaveText('Cinq travaux t’attendent, dont deux à fusionner');
  await expect(backPage(page).locator('[data-group=moved]')).toContainText('Factures en double');
  const row = backPage(page).getByRole('button', { name: /Exporter les factures en CSV/ });
  await expect(row).toBeVisible();
  const box = (await row.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await expect(backPage(page)).toHaveAttribute('data-hand', 'true');

  // Daemon restarts on the same database (new pid) and adds a new ready order.
  rig.chat.factory.orders.unshift(
    order('fresh', 'ready', now - minute, {
      project: 'factures',
      title: 'Nouveau travail urgent',
      threadId: 't-fresh',
      pr: { number: 99, url: 'https://github.com/atelier/factures/pull/99', weakened: [] },
      action: 'merge PR #99 on GitHub',
      who: 'owner',
    }),
  );
  daemonPid = 99999;
  await poll(page);

  // Under hand: row stays at the same vertical position and header offers "1 travail de plus".
  await expect(backPage(page).locator('[data-part=more]')).toContainText('1 travail de plus');
  const afterBox = (await row.boundingBox())!;
  expect(Math.abs(afterBox.y - box.y)).toBeLessThanOrEqual(1);

  // Moving the pointer off the list releases the hand and shows the new work.
  await backPage(page).locator('h1').hover();
  await expect(backPage(page)).toContainText('Nouveau travail urgent');
  await expect(backPage(page).locator('[data-part=more]')).toHaveCount(0);
});

test('M1: objection with an unsent line correction is never announced as ready to merge', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const objectionOnly = order('tva', 'reviewing', now - 2 * hour, {
    project: 'factures',
    title: 'Arrondir la TVA à deux décimales',
    threadId: 't-tva',
    pr: { number: 61, url: 'https://github.com/atelier/factures/pull/61', weakened: [] },
    who: 'owner',
    hold: '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is',
    action: '1 blocking objection that only its agent answered: `fleet order retry <id>` has the change checked again, or merge its PR on GitHub as it is',
  });
  await start(page, { orders: [objectionOnly], asks: [] });
  await page.evaluate(() => {
    const key = 'fleet:dialogue:local:demo:corrections:atelier/factures#61:draft';
    const value = JSON.stringify({
      items: [{ id: 'c1', n: 1, file: 'a.ts', line: { kind: 'add', text: 'x', now: 3 }, near: [null, null], head: 'h' }],
      words: { c1: 'Arrondis ici.' },
    });
    localStorage.setItem(key, value);
    dispatchEvent(new StorageEvent('storage', { key, newValue: value, storageArea: localStorage }));
  });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();
  await expect(backPage(page).locator('h1')).toHaveText('Un travail t’attend');
  await expect(backPage(page).locator('[data-group="project:factures"] [data-part=project-summary]')).toHaveText('Une objection à trancher');
});

test('L5: older daemon recap renders once with a single Lu button at 1440', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page, { moved: null });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page).getByRole('button', { name: 'Lu', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Lu', exact: true }).filter({ visible: true })).toHaveCount(1);
});

test('L7: Voir lesquelles is hidden when only proposals were sorted with no settled questions', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await start(page, { decided: { proposals: 3, items: [] } });
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page).locator('[data-group=settled]')).toContainText('Le Chief a trié trois propositions pour toi.');
  await expect(backPage(page).locator('[data-group=settled]').getByRole('button', { name: 'Voir lesquelles' })).toHaveCount(0);
});

test('Chief conversation stays mounted beside À ton retour with draft, caret, and scroll place intact', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { calls } = await start(page, { seeded: 24 });
  const main = page.locator('#main-pane main');
  await expect(main).toContainText('Tour 23');

  await field(page).fill('Bonjour le Chief');
  await field(page).evaluate((el: HTMLTextAreaElement) => {
    el.focus();
    el.setSelectionRange(7, 7);
    el.dispatchEvent(new Event('select'));
  });
  await scrolls(main, 360);
  const savedTop = await main.evaluate((el) => el.scrollTop);
  expect(savedTop).toBeGreaterThan(250);
  const convReadsBefore = calls.filter((q) => q.conversation).length;

  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();
  await expect(field(page)).toHaveValue('Bonjour le Chief');
  expect(await field(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
  expect(Math.abs((await main.evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(4);
  expect(calls.filter((q) => q.conversation).length).toBe(convReadsBefore);
});

test('Responsive, both themes, keyboard, phone back and rig checks hold on À ton retour', { tag: '@component' }, async ({ page }) => {
  await start(page);
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).click();
  await expect(backPage(page)).toBeVisible();

  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    for (const size of [
      { width: 1440, height: 900 },
      { width: 1024, height: 768 },
      { width: 844, height: 390 },
      { width: 390, height: 844 },
    ]) {
      await page.setViewportSize(size);
      await expect(backPage(page)).toBeVisible();
      expect(await shapes(page), `${scheme} shapes`).toEqual([]);
      expect(await faint(page), `${scheme} faint`).toEqual([]);
      expect(await tinted(page), `${scheme} tinted`).toEqual([]);
      expect(await filled(page), `${scheme} filled`).toEqual([]);
    }
  }

  // Keyboard navigation and Escape back to Aujourd’hui.
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press('j');
  const firstRow = backPage(page).locator('[data-item]').first();
  await expect(firstRow).toBeFocused();
  const focus = await focusMark(page, firstRow);
  expect(focus.ring?.width).toBeGreaterThanOrEqual(2);
  expect(focus.asked?.ink).toBe(true);
  expect(await unmarked(page)).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test.describe('Phone touch targets and back gesture on À ton retour', () => {
  test.use(small);
  test('every touch target is at least 44 px, nothing overflows upright or sideways, and phone back returns to Aujourd’hui', { tag: '@component' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).tap();
    await expect(backPage(page)).toBeVisible();
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      for (const size of [small.viewport, { width: 844, height: 390 }]) {
        await page.setViewportSize(size);
        await expect(backPage(page)).toBeVisible();
        expect(await unfit(page), `${scheme} ${size.width}x${size.height}`).toEqual([]);
      }
    }
    await page.setViewportSize(small.viewport);
    await goBack(page);
    await expect(page.locator('[data-part=day]')).toBeVisible();
  });

  test('phone foot field and Échange cover À ton retour, and Back returns to À ton retour at its place', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page, { seeded: 16 });
    await page.locator('[data-part=day-links]').getByRole('button', { name: 'À ton retour' }).tap();
    await expect(backPage(page)).toBeVisible();
    await expect(field(page)).toBeVisible();
    const exchangeBtn = page.locator('#main-pane [data-part=open-exchange]');
    await expect(exchangeBtn).toBeVisible();

    await scrolls(backPage(page), 180);
    const savedTop = await backPage(page).evaluate((el) => el.scrollTop);
    expect(savedTop).toBeGreaterThan(0);

    await exchangeBtn.tap();
    await expect(page.locator('#main-pane [data-part=transcript]')).toBeVisible();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('#day-pane')).toHaveAttribute('inert', '');

    await goBack(page);
    await expect(backPage(page)).toBeVisible();
    await expect(page.locator('#day-pane')).not.toHaveAttribute('inert', '');
    expect(Math.abs((await backPage(page).evaluate((el) => el.scrollTop)) - savedTop)).toBeLessThanOrEqual(2);
  });
});
