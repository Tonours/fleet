import { expect, test, type Page } from '@playwright/test';
import { open } from './rig';

// Show the scrollbars, which the runner hides: their width is what used to shift the column.
test.use({
  launchOptions: { executablePath: process.env.CHROMIUM_PATH, ignoreDefaultArgs: ['--hide-scrollbars'] },
});

const nav = (page: Page) => page.getByRole('navigation', { name: 'Espaces' });
const zoom = (page: Page, px: number) => page.addStyleTag({ content: `:root {font-size:${px}px}` });

test('each space shows its key and names the scroller', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  await expect(nav(page).locator('kbd')).toHaveText(['1', '2', '3', 'P', '4']);
  for (const [name, key] of [
    ['Avec Fleet', '2'],
    ['Flotte', '3'],
    ['Mes PR', 'P'],
    ['Reviews', '4'],
    ['Fil', '1'],
  ]) {
    const tab = nav(page).getByRole('button', { name, exact: true });
    await expect(tab).toHaveAttribute('aria-keyshortcuts', key);
    await page.keyboard.press(key.toLowerCase());
    await expect(tab).toHaveAttribute('aria-current', 'page');
    await expect(page.getByRole('main', { name: 'Fleet · ' + name })).toBeVisible();
  }
  await expect(nav(page).locator('[data-part=rule] + button')).toHaveAccessibleName('Reviews');
});

test('a waiting decision marks Fil from the other spaces', { tag: '@flow' }, async ({ page }) => {
  let waiting = true;
  const { refresh } = await open(page, (board) => {
    if (!waiting) board.needsYou.questions.items = [];
  });
  const tab = nav(page).getByRole('button', { name: 'Fil', exact: true });
  const dot = nav(page).locator('[data-part=dot]');
  await expect(dot).toHaveCount(0);
  await page.keyboard.press('3');
  await expect(dot).toBeVisible();
  await expect(tab).toHaveAccessibleDescription('Décisions en attente');
  waiting = false;
  await refresh();
  await expect(dot).toHaveCount(0);
  await expect(tab).toHaveAccessibleDescription('');
});

test('help lists every shortcut that works', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help.locator('kbd')).toHaveText([
    ...['1', '2', '3', '4', 'P'],
    ...['J', 'K', 'Entrée', 'Échap', 'H'],
    ...['/', 'Ctrl/⌘ Entrée', 'Ctrl/⌘ K', '?'],
    ...['Ctrl/⌘ +', 'Ctrl/⌘ -', 'Ctrl/⌘ 0'],
  ]);
  await help.getByRole('button', { name: 'Fermer' }).click();
  await page.keyboard.press('2');
  await expect(page.getByRole('region', { name: 'Avec Fleet' }).getByText('Ctrl/⌘ Entrée')).toBeVisible();
});

test('the header keeps two lines with large text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 720 });
  await open(page);
  await page.keyboard.press('3'); // the waiting mark is on screen
  await zoom(page, 24);
  const lines = await page.locator('header').evaluate(
    (el) =>
      new Set(
        [...el.querySelectorAll('button, select')].map((c) => {
          const box = c.getBoundingClientRect();
          return Math.round((box.top + box.bottom) / 2 / 8);
        }),
      ).size,
  );
  expect(lines).toBe(2);
  for (const width of [360, 420, 900]) {
    await page.setViewportSize({ width, height: 720 });
    await zoom(page, 32);
    expect(
      await page.evaluate(() =>
        [document.documentElement, document.querySelector('main')!].map(
          (el) => el.scrollWidth - el.clientWidth,
        ),
      ),
      width + ' px',
    ).toEqual([0, 0]);
  }
});

test('the status line shares both edges of the column', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  for (const width of [360, 900, 1440]) {
    await page.setViewportSize({ width, height: 720 });
    const gaps = await page.evaluate(() => {
      const box = (q: string) => document.querySelector(q)!.getBoundingClientRect();
      return [
        box('[role=status]').left - box('main h1').left,
        box('[data-part=status] time').right - box('[data-seq] time').right,
      ];
    });
    for (const gap of gaps) expect(Math.abs(gap), width + ' px').toBeLessThanOrEqual(1);
  }
});

test('an empty screen says what happens and what to do next', { tag: '@flow' }, async ({ page }) => {
  let bare = false;
  const { state, refresh, options } = await open(page, (board) => {
    if (!bare) return;
    board.needsYou.questions.items = [];
    board.desktop.feed = { ...board.desktop.feed, events: [], older: false, newer: false };
  });
  const title = page.getByRole('heading', { level: 1 });

  state.offline = true;
  await refresh();
  await expect(page.locator('[data-part=status]')).toContainText('Nouvel essai automatique');
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(title).toHaveText('Connexion interrompue');
  await expect(page.getByText('Source · macbook-work')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();

  state.offline = false;
  bare = true;
  await page.getByRole('button', { name: 'Réessayer' }).click();
  await expect(title).toHaveText('Aucune décision en attente');
  await page.getByRole('button', { name: 'Confier une mission dans Avec Fleet' }).click();
  await expect(page.getByRole('main', { name: 'Fleet · Avec Fleet' })).toBeVisible();
  expect(options.refuse).toBe(false);
});

test('the first connection names its source', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page);
  rig.holdRequest('snapshot');
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Connexion à macbook-work…');
  await expect(page.getByText(/choisis une autre source/)).toBeVisible();
});
