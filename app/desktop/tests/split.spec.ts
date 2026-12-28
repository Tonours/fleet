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
/** React hears of a new size of the window after the styles do. */
const settled = (page: Page, wanted: number[], message?: string) => expect.poll(() => ends(page), message).toEqual(wanted);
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
  await settled(page, [687, 1512]);

  await field(page).fill('Un brouillon');
  await drag(page, 'première', 900);
  await settled(page, [900, 1512]);
  await expect(field(page), 'the owner goes on writing').toBeFocused();
  await expect(field(page)).toHaveValue('Un brouillon');
  expect(await page.evaluate(() => String(getSelection()))).toBe('');

  await page.reload();
  await expect(name(page)).toBeVisible();
  await settled(page, [900, 1512]);

  // It is a part of the window: another size keeps it.
  await page.setViewportSize({ width: 1260, height: 944 });
  await settled(page, [750, 1260]);
  await page.setViewportSize({ width: 1512, height: 944 });

  await line(page, 'première').dblclick();
  await settled(page, [687, 1512]);
  await page.reload();
  await expect(name(page)).toBeVisible();
  await settled(page, [687, 1512]);
});

test('Each column keeps 24 rem, whatever the line or the window does', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await drag(page, 'première', 20);
  await settled(page, [384, 1512]);
  await page.setViewportSize({ width: 1200, height: 944 });
  await settled(page, [384, 1200]);
  await drag(page, 'première', 1190);
  await settled(page, [816, 1200]);

  await page.setViewportSize({ width: 2200, height: 944 });
  await settled(page, [733, 1613, 2200]);
  await drag(page, 'première', 2190);
  await settled(page, [1181, 1613, 2200], 'it does not push the next line');
  await drag(page, 'troisième', 30);
  await settled(page, [1181, 1613, 2200]);
  await drag(page, 'troisième', 2190);
  await settled(page, [1181, 1768, 2200]);
});

test('Three columns have two lines, with widths of their own', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await expect(line(page, 'troisième')).toHaveCount(0);
  await drag(page, 'première', 600);
  await page.setViewportSize({ width: 2560, height: 1200 });
  await settled(page, [853, 1877, 2560]);
  await drag(page, 'troisième', 2000);
  await settled(page, [853, 2000, 2560]);
  await drag(page, 'première', 1100);
  await settled(page, [1100, 2000, 2560]);

  // Hiding the second column leaves one line, and the first one comes back where it was.
  await page.getByRole('button', { name: 'Masquer la colonne' }).click();
  await expect(line(page, 'première')).toBeHidden();
  await settled(page, [2000, 2000, 2560]);
  await drag(page, 'troisième', 1800);
  await settled(page, [1800, 1800, 2560]);
  await page.getByRole('button', { name: 'Afficher la colonne' }).click();
  await settled(page, [1100, 1800, 2560]);

  await page.setViewportSize({ width: 1512, height: 944 });
  await settled(page, [600, 1512]);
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
  await settled(page, [759, 1512]);
  await expect(edge).toHaveAttribute('aria-valuenow', '50');
  await page.keyboard.press('Enter');
  await settled(page, [687, 1512]);
  await expect(edge).toBeFocused();
});

test('One column has no line, and what was kept cannot break the columns', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('fleet:columns-2', '7 nope'));
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await settled(page, [687, 1512]);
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
  await settled(page, [900, 1512]);
  await page.keyboard.press('p');
  await expect(line(page, 'première')).toHaveCount(0);
  await page.mouse.up();
  await page.keyboard.press('f');
  await expect(line(page, 'première')).toBeVisible();
  await settled(page, [687, 1512], 'what was not let go is not kept');
  await page.mouse.move(x + 3, 500);
  await page.mouse.move(x + 6, 500);
  await settled(page, [687, 1512], 'no button is pressed');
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
  await settled(page, [384, 1200]);
  await page.setViewportSize({ width: 1512, height: 944 });
  await settled(page, [384, 1512]);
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
  await settled(page, [900, 1512]);
});

test('A line that nobody touches gets its place back once there is room', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1200 });
  await day(page, night());
  await expect(name(page)).toBeVisible();
  await drag(page, 'première', 1000);
  await drag(page, 'troisième', 2128);
  await page.setViewportSize({ width: 2200, height: 1200 });
  await settled(page, [859, 1768, 2200]);
  await drag(page, 'première', 900);
  await settled(page, [900, 1768, 2200]);
  await page.setViewportSize({ width: 2560, height: 1200 });
  await settled(page, [1047, 2128, 2560]);

  // The line that the owner moved over the hidden column stays, and the first one makes room.
  await page.getByRole('button', { name: 'Masquer la colonne' }).click();
  await drag(page, 'troisième', 1200);
  await settled(page, [1200, 1200, 2560]);
  await page.getByRole('button', { name: 'Afficher la colonne' }).click();
  await settled(page, [768, 1200, 2560]);
  await page.getByRole('button', { name: 'Masquer la colonne' }).click();
  await drag(page, 'troisième', 100);
  await settled(page, [432, 432, 2560]);
  await page.getByRole('button', { name: 'Afficher la colonne' }).click();
  await settled(page, [432, 864, 2560], 'three columns of 24 rem at least');
  await line(page, 'troisième').dblclick();
  await settled(page, [853, 1877, 2560]);
});
