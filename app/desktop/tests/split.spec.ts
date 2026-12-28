import { expect, test, type Page } from '@playwright/test';
import { day, name, night, now } from './beside';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

const line = (page: Page, column: 'première' | 'troisième') => page.getByRole('separator', { name: `Largeur de la ${column} colonne` });
const field = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
/** Where the columns end. The hidden one has no width. */
const ends = (page: Page) =>
  page.locator('[data-part=split]').evaluate((el) => {
    let end = 0;
    return getComputedStyle(el).gridTemplateColumns.split(' ').map((size) => Math.round((end += parseFloat(size))));
  });
async function drag(page: Page, column: 'première' | 'troisième', to: number) {
  const { x } = (await line(page, column).boundingBox())!;
  await page.mouse.move(x + 3, 500);
  await page.mouse.down();
  await page.mouse.move(x + 40, 520);
  await page.mouse.move(to + 3, 480);
  await page.mouse.up();
}

test('The line between two columns follows the pointer, and this machine keeps it', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  expect(await ends(page)).toEqual([687, 1512]);

  await field(page).fill('Un brouillon');
  await drag(page, 'première', 900);
  expect(await ends(page)).toEqual([900, 1512]);
  await expect(field(page), 'the owner goes on writing').toBeFocused();
  await expect(field(page)).toHaveValue('Un brouillon');
  expect(await page.evaluate(() => String(getSelection()))).toBe('');

  await page.reload();
  await expect(name(page)).toBeVisible();
  expect(await ends(page)).toEqual([900, 1512]);

  // It is a part of the window: another size keeps it.
  await page.setViewportSize({ width: 1260, height: 944 });
  expect(await ends(page)).toEqual([750, 1260]);
  await page.setViewportSize({ width: 1512, height: 944 });

  await line(page, 'première').dblclick();
  expect(await ends(page)).toEqual([687, 1512]);
  await page.reload();
  await expect(name(page)).toBeVisible();
  expect(await ends(page)).toEqual([687, 1512]);
});

test('Each column keeps 24 rem, whatever the line or the window does', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await drag(page, 'première', 20);
  expect(await ends(page)).toEqual([384, 1512]);
  await page.setViewportSize({ width: 1200, height: 944 });
  expect(await ends(page)).toEqual([384, 1200]);
  await drag(page, 'première', 1190);
  expect(await ends(page)).toEqual([816, 1200]);

  await page.setViewportSize({ width: 2200, height: 944 });
  await drag(page, 'première', 2190);
  expect(await ends(page), 'it does not push the next line').toEqual([1181, 1613, 2200]);
  await drag(page, 'troisième', 30);
  expect(await ends(page)).toEqual([1181, 1613, 2200]);
  await drag(page, 'troisième', 2190);
  expect(await ends(page)).toEqual([1181, 1768, 2200]);
});

test('Three columns have two lines, with widths of their own', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await expect(line(page, 'troisième')).toHaveCount(0);
  await drag(page, 'première', 600);
  await page.setViewportSize({ width: 2560, height: 1200 });
  expect(await ends(page)).toEqual([853, 1877, 2560]);
  await drag(page, 'troisième', 2000);
  expect(await ends(page)).toEqual([853, 2000, 2560]);
  await drag(page, 'première', 1100);
  expect(await ends(page)).toEqual([1100, 2000, 2560]);

  // Hiding the second column leaves one line, and the first one comes back where it was.
  await page.getByRole('button', { name: 'Masquer la colonne' }).click();
  await expect(line(page, 'première')).toBeHidden();
  expect(await ends(page)).toEqual([2000, 2000, 2560]);
  await drag(page, 'troisième', 1800);
  expect(await ends(page)).toEqual([1800, 1800, 2560]);
  await page.getByRole('button', { name: 'Afficher la colonne' }).click();
  expect(await ends(page)).toEqual([1100, 1800, 2560]);

  await page.setViewportSize({ width: 1512, height: 944 });
  expect(await ends(page)).toEqual([600, 1512]);
});

test('The keys move the line, and Enter gives its usual place back', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  const edge = line(page, 'première');
  await expect(edge).toHaveAttribute('aria-valuenow', '45');
  await edge.focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowLeft');
  await expect(edge).toBeFocused();
  expect(await ends(page)).toEqual([759, 1512]);
  await expect(edge).toHaveAttribute('aria-valuenow', '50');
  await page.keyboard.press('Enter');
  expect(await ends(page)).toEqual([687, 1512]);
  await expect(edge).toBeFocused();
});

test('One column has no line, and what was kept cannot break the columns', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('fleet:columns-2', '7 nope'));
  await day(page, night());
  await expect(name(page)).toBeVisible();
  expect(await ends(page)).toEqual([687, 1512]);
  await page.getByRole('button', { name: 'Masquer la colonne' }).click();
  await expect(line(page, 'première')).toBeHidden();
  await page.getByRole('button', { name: 'Afficher la colonne' }).click();
  await expect(line(page, 'première')).toBeVisible();
  await page.keyboard.press('p');
  await expect(line(page, 'première')).toHaveCount(0);
  await page.keyboard.press('f');
  await expect(line(page, 'première')).toBeVisible();
  await page.setViewportSize({ width: 1100, height: 944 });
  await expect(line(page, 'première')).toHaveCount(0);
});

test('A line that leaves under the pointer lets it go', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await name(page).focus();
  const { x } = (await line(page, 'première').boundingBox())!;
  await page.mouse.move(x + 3, 500);
  await page.mouse.down();
  await page.mouse.move(903, 500);
  expect(await ends(page)).toEqual([900, 1512]);
  await page.keyboard.press('p');
  await expect(line(page, 'première')).toHaveCount(0);
  await page.mouse.up();
  await page.keyboard.press('f');
  await expect(line(page, 'première')).toBeVisible();
  expect(await ends(page), 'what was not let go is not kept').toEqual([687, 1512]);
  await page.mouse.move(x + 3, 500);
  await page.mouse.move(x + 6, 500);
  expect(await ends(page), 'no button is pressed').toEqual([687, 1512]);
});

test('A line at its limit says where it is, and keeps the place it had in a larger window', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await drag(page, 'première', 384);
  await page.setViewportSize({ width: 1200, height: 944 });
  await line(page, 'première').focus();
  await expect(line(page, 'première')).toHaveAttribute('aria-valuenow', '32');
  await page.keyboard.press('ArrowLeft');
  await drag(page, 'première', 200);
  expect(await ends(page)).toEqual([384, 1200]);
  await page.setViewportSize({ width: 1512, height: 944 });
  expect(await ends(page)).toEqual([384, 1512]);
});

test('A last movement that comes with the release counts', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  const { x } = (await line(page, 'première').boundingBox())!;
  await page.mouse.move(x + 3, 500);
  await page.mouse.down();
  await line(page, 'première').evaluate((el) => {
    // Both in one task, before anything is drawn again.
    const at = (type: string) => new PointerEvent(type, { pointerId: 1, clientX: 903, clientY: 500, bubbles: true });
    el.dispatchEvent(at('pointermove'));
    el.dispatchEvent(at('lostpointercapture'));
  });
  await page.mouse.up();
  expect(await ends(page)).toEqual([900, 1512]);
});
