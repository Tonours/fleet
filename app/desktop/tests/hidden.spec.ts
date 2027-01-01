import { expect, test, type Page } from '@playwright/test';
import { beside, day, every, morning, name, night, now, subjects } from './beside';
import { headline, open, request } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

const hide = (page: Page) => page.getByRole('button', { name: 'Masquer la colonne' });
const show = (page: Page) => page.getByRole('button', { name: 'Afficher la colonne' });
const cross = (page: Page) => beside(page).getByRole('button', { name: /^Fermer / });
const why = (page: Page) => request(page).getByRole('button', { name: 'Lire pourquoi' });
/** The width of the first column. */
const room = (page: Page) => page.locator('[data-part=split] > :first-child').evaluate((el) => el.getBoundingClientRect().width);

async function opens(page: Page, agent: string) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toBeFocused();
}

for (const [width, alone] of [[1200, 1200], [1512, 1512], [2560, (2560 * 11) / 15]] as const)
  test(`The second column hides at ${width} px, gives its room to the conversation, and comes back`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 944 });
    await day(page, night());
    await expect(name(page)).toBeVisible();
    const third = page.locator('#list-pane');
    const [first, last] = [await room(page), width > 2200 && (await third.boundingBox())];
    const subject = await name(page).textContent();

    await hide(page).click();
    await expect(beside(page)).toHaveCount(0);
    await expect(show(page)).toBeFocused();
    expect(Math.abs((await room(page)) - alone)).toBeLessThanOrEqual(1);
    if (last) expect(await third.boundingBox()).toEqual(last);
    const field = (await page.locator('.composer-box').first().boundingBox())!;
    // Its scroll bar takes some of the room on the right.
    expect(Math.abs(field.width - 60 * (width < 2200 ? 16 : 18)), 'room for a table').toBeLessThanOrEqual(16);
    expect(Math.abs(field.x + field.width / 2 - alone / 2), 'in the middle').toBeLessThanOrEqual(8);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width);

    await page.reload();
    await expect(show(page), 'this machine keeps the choice').toBeVisible();
    await expect(beside(page)).toHaveCount(0);

    await show(page).click();
    await expect(name(page)).toHaveText(subject!);
    await expect(name(page)).toBeFocused();
    await expect(show(page)).toHaveCount(0);
    expect(await room(page)).toBe(first);
    await page.reload();
    await expect(name(page)).toHaveText(subject!);
  });

/** `layout.swift` shows what the WebView of macOS does without it. */
test('The insets that change with the first column move once more, and nothing stays of it', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await expect(name(page)).toBeVisible();
  const first = page.locator('[data-part=split] > :first-child');
  await first.evaluate((el) => {
    const moves: string[] = [];
    Object.assign(window, { moves });
    new MutationObserver((all) => moves.push(...all.map(({ oldValue }) => oldValue ?? ''))).observe(el, { attributeFilter: ['style'], attributeOldValue: true });
  });
  const moves = () => page.evaluate(() => (window as unknown as { moves: string[] }).moves.splice(0));
  for (const button of [hide(page), show(page)]) {
    await button.click();
    await expect.poll(moves).toContainEqual(expect.stringMatching(/--inset: calc\([\d.]+px \+ 1px\)/));
    expect(await first.evaluate((el: HTMLElement) => el.style.length)).toBe(0);
  }
});

test('Under a hidden column the question has its reasons in place, and its answers keep their digits', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await expect(name(page)).toHaveText('Reparer la ci');
  await hide(page).click();
  await expect(request(page).locator('[data-part=request-why]')).toBeVisible();
  await expect(why(page)).toHaveCount(0);
  await expect(beside(page)).toHaveCount(0);
  await headline(page).focus();
  await page.keyboard.press('2');
  await expect(request(page).getByRole('radio').nth(1)).toBeChecked();
});

test('What the owner opens shows in a hidden column, and leaves it hidden once it is closed', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await hide(page).click();
  for (const agent of ['Maud', 'Iris']) {
    await opens(page, agent);
    await expect(show(page)).toHaveCount(0);
    await expect(hide(page), 'the owner closes what they opened').toHaveCount(0);
    if (agent === 'Iris') await cross(page).click();
    else await page.keyboard.press('Escape');
    await expect(beside(page)).toHaveCount(0);
    await expect(show(page)).toBeVisible();
  }
  const list = await every(page);
  await expect(show(page)).toHaveCount(0);
  await list.getByRole('button', { name: 'Fermer Tous les sujets' }).click();
  await expect(subjects(page)).toHaveCount(0);
  await expect(show(page)).toBeVisible();
});

test('Escape never hides the column', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await expect(name(page)).toBeVisible();
  for (let i = 0; i < 3; i++) await page.keyboard.press('Escape');
  /** It goes to the day, and Fleet is as it was. */
  await page.keyboard.press('f');
  await expect(hide(page)).toBeVisible();
});

test('A draft for the agent of the column is there when it comes back', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
  const field = page.getByRole('textbox', { name: /^Message direct à / });
  await field.fill('Relance la ci');
  await hide(page).click();
  await expect(field).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toBeEditable();
  await show(page).click();
  await expect(beside(page)).toContainText('Relance la ci');
});

test('The arrows go over a hidden column', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1100 });
  await day(page, night());
  await hide(page).click();
  await headline(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('#list-pane h2').first()).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(headline(page)).toBeFocused();
  await expect(beside(page)).toHaveCount(0);

  await page.setViewportSize({ width: 1512, height: 944 });
  await headline(page).focus();
  await page.keyboard.press('ArrowRight');
  await expect(headline(page)).toBeFocused();
});

test('J and K pass over the names without bringing a hidden column back, and Right opens one', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await hide(page).click();
  const wide = await room(page);
  await headline(page).focus();
  const at = () => page.evaluate(() => document.activeElement!.textContent);
  await page.keyboard.press('j');
  const passed = await at();
  await page.keyboard.press('j');
  expect(await at()).not.toBe(passed);
  await expect(beside(page)).toHaveCount(0);
  expect(await room(page)).toBe(wide);
  await page.keyboard.press('k');
  expect(await at()).toBe(passed);
  await page.keyboard.press('ArrowRight');
  await expect(name(page)).toBeFocused();
});

test('A window of one page has no column to hide', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await hide(page).click();
  await page.setViewportSize({ width: 900, height: 800 });
  await expect(show(page)).toHaveCount(0);
  await opens(page, 'Maud');
  await expect(hide(page)).toHaveCount(0);
  await page.getByRole('button', { name: 'Retour' }).click();
  await expect(beside(page)).toHaveCount(0);
});

test('The column hides without any agent, and without storage', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('denied', 'SecurityError');
      },
    });
  });
  await open(page, (board) => {
    board.needsYou.questions.items = [];
    board.desktop.missions = [];
    board.desktop.agents = [];
  });
  await hide(page).click();
  await expect(page.getByRole('complementary', { name: 'Discussion' })).toHaveCount(0);
  await show(page).click();
  await expect(page.getByRole('complementary', { name: 'Discussion' }).getByRole('heading', { level: 2 })).toBeFocused();
});
