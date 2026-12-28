import { expect, test, type Page } from '@playwright/test';
import { journal, open, source } from './rig';

// Each entry opens one dialog of the application from the page.
const dialogs: [string, (page: Page) => Promise<void>][] = [
  ['Raccourcis', (page) => page.keyboard.press('?')],
  ['Rechercher', (page) => page.keyboard.press('Control+k')],
  [
    'Résultat de la PR',
    async (page) => {
      await page.keyboard.press('p');
      await page.getByText('Affiner les droits').click();
      await page.getByRole('button', { name: 'Voir le résultat' }).click();
    },
  ],
];

const touch = (page: Page, selector: string) =>
  page
    .locator(selector)
    .first()
    .evaluate((el) => el.dispatchEvent(new Event('touchmove', { bubbles: true })));

for (const [name, show] of dialogs)
  test(`T10 · ${name} shields the page behind it`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const calls = journal(rig.chat);
    const marks = () => calls.filter((q) => q.read?.mark).length;
    await show(page);
    const dialog = page.getByRole('dialog', { name });
    await expect(dialog).toBeVisible();
    const current = page.locator('nav [aria-current]');
    const here = (await current.textContent())!;

    const close = dialog.getByRole('button', { name: /Fermer|Plus tard/ });
    await close.focus();
    for (const key of ['1', '2', '3', 'p', 'j', 'k', 'PageDown', '/']) await page.keyboard.press(key);
    await dialog.click({ position: { x: 4, y: 4 } });
    const box = (await dialog.boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.wheel(0, 120);
    await page.mouse.move(20, 400);
    await page.mouse.wheel(0, 120);
    await touch(page, '[role=dialog]');
    for (const key of ['Tab', 'Tab', 'Tab', 'Shift+Tab']) {
      await page.keyboard.press(key);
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
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Fleet');
  },
);

for (const [name, show] of dialogs.slice(0, 2)) {
  test(`${name} has a single vertical scroller even when the controls wrap`, { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true);
    const trigger = name === 'Raccourcis' ? source(page) : page.getByRole('button', { name, exact: true });
    await trigger.focus();
    await show(page);
    const dialog = page.getByRole('dialog', { name });
    await expect(dialog).toBeVisible();
    const owners = () => dialog.evaluate((popup) =>
      [popup, ...popup.querySelectorAll('*')].filter(
        (el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1,
      ).map((el) => el === popup ? 'dialog' : 'body'),
    );
    for (const height of [720, 210, 720]) {
      await page.setViewportSize({ width: 360, height });
      await page.evaluate(() => { document.documentElement.style.fontSize = '32px'; });
      await expect.poll(owners).toEqual([height === 210 ? 'dialog' : 'body']);
      await expect(dialog.getByRole('button', { name: 'Fermer' })).toBeInViewport();
    }
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
  });
}
