import { expect, test, type Page } from '@playwright/test';
import { journal, open } from './rig';

type Rig = Awaited<ReturnType<typeof open>>;
type Key = 'feed' | 'personal';

// Each entry opens one dialog of the application from the page.
const dialogs: [string, Key, (page: Page) => Promise<void>][] = [
  ['Raccourcis', 'feed', (page) => page.keyboard.press('?')],
  ['Rechercher', 'feed', (page) => page.keyboard.press('Control+k')],
  ['Décision', 'feed', (page) => page.locator('[data-action=decide]').click()],
  [
    'Résultat de la PR',
    'personal',
    async (page) => {
      await page.keyboard.press('p');
      await page.getByText('Affiner les droits').click();
      await page.getByRole('button', { name: 'Voir le résultat' }).click();
    },
  ],
];

/** Make the daemon report unread news again, so any acknowledgement would send a command. */
async function unread({ chat }: Rig, page: Page, space: Key) {
  const calls = journal(chat);
  const marks = () => calls.filter((q) => q.read?.mark).length;
  // Opening the dialog from the column may already have marked Fil as read.
  if (await page.getByRole('button', { name: 'Lu', exact: true, includeHidden: true }).isVisible())
    return marks;
  chat.reads.set(space, 1);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect.poll(() => calls.filter((q) => q.read?.space === space).length).toBe(1);
  return marks;
}

const touch = (page: Page, selector: string) =>
  page
    .locator(selector)
    .first()
    .evaluate((el) => el.dispatchEvent(new Event('touchmove', { bubbles: true })));

for (const [name, space, show] of dialogs)
  test(`T10 · ${name} shields the page behind it`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    // The first reading of the news is over, so `unread` can tell what is left.
    await expect(page.locator('[data-part=return]')).toBeVisible();
    await show(page);
    const dialog = page.getByRole('dialog', { name });
    await expect(dialog).toBeVisible();
    const marks = await unread(rig, page, space);
    const current = page.locator('nav [aria-current]');
    const here = (await current.textContent())!;

    const close = dialog.getByRole('button', { name: /Fermer|Plus tard/ });
    await close.focus();
    for (const key of ['3', 'j', 'k', 'PageDown', '/']) await page.keyboard.press(key);
    await dialog.click({ position: { x: 4, y: 4 } });
    const box = (await dialog.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, 120);
    await page.mouse.move(20, 400);
    await page.mouse.wheel(0, 120);
    await touch(page, '[role=dialog]');
    for (const key of ['Tab', 'Tab', 'Tab', 'Shift+Tab']) {
      await page.keyboard.press(key);
      // Base UI sends focus back from its guard on the next frame.
      await expect
        .poll(() =>
          page.evaluate(() => {
            const el = document.activeElement!;
            return el === document.body || !!el.closest('[role=dialog]');
          }),
        )
        .toBe(true);
    }
    await expect(dialog).toBeVisible();
    await expect(current).toHaveText(here);

    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();
    await expect(current).toHaveText(here);
    expect(marks()).toBe(0);
    // Closing the dialog is enough to give the shortcuts back.
    await page.keyboard.press('j');
    await expect.poll(marks).toBe(1);
  });

for (const [name, act] of [
  ['wheel', (page: Page) => page.mouse.wheel(0, 40)],
  ['touch', (page: Page) => touch(page, '[data-seq]')],
  ['click', (page: Page) => page.getByRole('heading', { name: 'Activité récente' }).click()],
] as const)
  test(`T10 · without a dialog a ${name} still acknowledges`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const marks = () => rig.chat.reads.get('feed');
    const before = marks();
    await page.mouse.move(450, 500);
    await act(page);
    await expect.poll(marks).not.toBe(before);
  });

test('T11 · modified keys and zooming never acknowledge', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true);
  await expect(page.locator('[data-part=return]')).toBeVisible();
  const calls = journal(rig.chat);
  const marks = () => calls.filter((q) => q.read?.mark).length;
  await page.keyboard.press('Control+k');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+End');
  await page.keyboard.press('Meta+ArrowDown');
  await page.keyboard.press('Alt+ArrowDown');
  await page
    .getByRole('main')
    .evaluate((el) =>
      el.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', isComposing: true, bubbles: true })),
    );
  await page.mouse.move(450, 500);
  await page.keyboard.down('Control');
  await page.mouse.wheel(0, 40);
  await page.keyboard.up('Control');
  const rail = page.locator('[data-part=projects]');
  await rail.click({ position: { x: 2, y: 120 } }); // empty gutter beside the project buttons
  await rig.refresh();
  expect(marks()).toBe(0);
  await page.mouse.move(450, 500);
  await page.mouse.wheel(0, 40);
  await expect.poll(marks).toBe(1);
});

test(
  'T10 · losing private access closes a dialog and gives focus back',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    await page.keyboard.press('p');
    const row = page.locator('summary', { hasText: 'Affiner les droits' });
    await row.click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
    rig.options.refuse = true;
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Voir le résultat' })).toHaveCount(0);
    await expect(row).toBeFocused();
    await page.keyboard.press('1');
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Fil');
  },
);

test('T10 · a decision that disappears leaves focus on the title', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await page.locator('[data-action=decide]').click();
  const dialog = page.getByRole('dialog', { name: 'Décision' });
  await expect(dialog.getByText(/1\/3/)).toBeVisible();
  rig.options.refuse = true;
  await expect(dialog).toHaveCount(0, { timeout: 8000 });
  await expect(page.getByRole('heading', { level: 1 })).toBeFocused();
});
