import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, day, now, portal, search } from './beside';
import { changed, pulls, table } from './pull';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

/** Iris has written a pull request of three files: the first one has lines to correct. */
function written(...today: Parameters<typeof pulls>) {
  const pull = pulls(...today);
  pull.first.files = [table(), changed('src/241.ts'), changed('ci.yml')];
  return pull;
}
async function start(page: Page, pull = written(), size = { width: 1512, height: 944 }) {
  await page.setViewportSize(size);
  const rig = await day(page, pull);
  await expect(section(page).locator('[data-row]')).toHaveCount(3);
  return { ...rig, pull };
}

const section = (page: Page) => beside(page).locator('[data-part=agent-pull]');
const code = (page: Page, path = 'src/rates.ts') => section(page).getByRole('group', { name: 'Changements de ' + path });
/** A line by its number after the change, or by the one it had before when the change took it away. */
const line = (page: Page, number: number, path?: string) =>
  code(page, path).locator('[data-part=code-line]:not([data-sign="-"])').filter({ has: page.locator('[data-part=number] > :nth-child(2)').getByText(String(number), { exact: true }) });
const taken = (page: Page, number: number, path?: string) =>
  code(page, path).locator('[data-part=code-line][data-sign="-"]').filter({ has: page.locator('[data-part=number] > :first-child').getByText(String(number), { exact: true }) });
const field = (page: Page, n: number) => boxes(page).getByRole('textbox', { name: new RegExp(`^Correction ${n},`) });
const boxes = (page: Page) => section(page).locator('[data-part=remark]');
const box = (page: Page, n: number) => boxes(page).filter({ has: page.getByRole('textbox', { name: new RegExp(`^Correction ${n},`) }) });
const foot = (page: Page) => beside(page).locator('.foot');
const place = async (part: Locator) => (await part.boundingBox())!;
const top = async (part: Locator) => (await place(part)).y;
const bottom = async (part: Locator) => {
  const { y, height } = await place(part);
  return y + height;
};
/** One stands right under the other. */
async function under(over: Locator, part: Locator) {
  const room = (await top(part)) - (await bottom(over));
  expect(room).toBeGreaterThanOrEqual(0);
  expect(room).toBeLessThan(12);
}
/** The start of a line, which is as long as the longest one: its number stands there, however far the code slides. */
const number = (on: Locator) => on.locator('[data-part=number]');
/** Puts a line so many pixels under the top of its page. */
const puts = (on: Locator, under: number) =>
  on.evaluate((line, under) => {
    const page = line.closest('.scroller')!;
    page.scrollTop += line.getBoundingClientRect().top - page.getBoundingClientRect().top - under;
  }, under);
/** Writes a correction on this line, and stays in it. */
async function corrects(page: Page, on: Locator, words: string, n = 1) {
  await on.click();
  await expect(field(page, n)).toBeFocused();
  await page.keyboard.type(words);
}

test('A press on a line opens its box under it, to write there at once, and nothing above it moves', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const before = await place(line(page, 9));
  await line(page, 9).click();
  await expect(field(page, 1)).toBeFocused();
  await expect(field(page, 1)).toHaveAccessibleName('Correction 1, src/rates.ts, ligne 9');
  await expect(field(page, 1)).toHaveAttribute('placeholder', 'Ce qu’il faut changer ici…');
  expect(await place(line(page, 9))).toEqual(before);
  await under(line(page, 9), box(page, 1));
  await under(box(page, 1), line(page, 10));
  for (const part of [number(line(page, 9)), box(page, 1)]) await expect(part).toBeInViewport({ ratio: 1 });
  await page.keyboard.type('Garde le jour.');
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
});

test('A line that the change took away is corrected by the number that it had', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, taken(page, 8), 'Remets-la.');
  await expect(field(page, 1)).toHaveAccessibleName('Correction 1, src/rates.ts, ligne 8 retirée');
  await under(taken(page, 8), box(page, 1));
});

test('A box that opens at the foot of the page comes over it with its line', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await line(page, 60).evaluate((el) => el.scrollIntoView({ block: 'end' }));
  expect(await bottom(line(page, 60))).toBeGreaterThan((await top(foot(page))) - 40);
  await line(page, 60).click();
  await expect(field(page, 1)).toBeFocused();
  await expect.poll(async () => (await top(foot(page))) - (await bottom(box(page, 1)))).toBeGreaterThanOrEqual(11);
  for (const part of [number(line(page, 60)), box(page, 1)]) await expect(part).toBeInViewport({ ratio: 1 });
});

test('What is written stays under its line, and an empty box leaves without moving the line that is pressed next', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await puts(line(page, 9), 100);
  await line(page, 9).click();
  await expect(field(page, 1)).toBeFocused();
  const before = await top(line(page, 45));
  await line(page, 45).click();
  await expect(boxes(page)).toHaveCount(1);
  await expect(field(page, 1)).toHaveAccessibleName(/ligne 45$/);
  await expect(field(page, 1)).toBeFocused();
  expect(await top(line(page, 45))).toBeCloseTo(before, 0);

  await page.keyboard.type('Compte le jour.');
  await line(page, 43).click();
  await expect(field(page, 2)).toBeFocused();
  await expect(field(page, 1)).toHaveValue('Compte le jour.');
  /** A press on its line goes on with it. */
  await line(page, 45).click();
  await expect(field(page, 1)).toBeFocused();
  await expect(boxes(page)).toHaveCount(1);
  await page.keyboard.type(' Et la nuit.');
  await expect(field(page, 1)).toHaveValue('Compte le jour. Et la nuit.');
  await beside(page).getByRole('heading', { level: 3 }).click();
  await expect(field(page, 1)).not.toBeFocused();
  await expect(field(page, 1)).toHaveValue('Compte le jour. Et la nuit.');
});

test('A press that selects some code opens nothing', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const { x, y, height } = await place(line(page, 9));
  await page.mouse.move(x + 140, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + 260, y + height / 2, { steps: 4 });
  await page.mouse.up();
  expect(await page.evaluate(() => String(getSelection()))).not.toBe('');
  await expect(boxes(page)).toHaveCount(0);
  /** The press that lets go of it does only that. */
  await line(page, 11).click();
  await expect.poll(() => page.evaluate(() => String(getSelection()))).toBe('');
  await expect(boxes(page)).toHaveCount(0);
  await line(page, 9).dblclick({ position: { x: 140, y: height / 2 } });
  await expect.poll(() => page.evaluate(() => String(getSelection()))).not.toBe('');
  await expect(boxes(page)).toHaveCount(0);
});

test('The keyboard goes from one changed line to the next, corrects one, and comes back to it', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await code(page).focus();
  await page.keyboard.press('j');
  await expect(taken(page, 8)).toBeFocused();
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  await expect(line(page, 9)).toBeFocused();
  await page.keyboard.press('k');
  await expect(line(page, 8)).toBeFocused();
  await page.keyboard.press('c');
  await expect(field(page, 1)).toBeFocused();
  await expect(field(page, 1)).toHaveValue('');
  await page.keyboard.type('jk cl');
  await expect(field(page, 1)).toHaveValue('jk cl');
  await page.keyboard.press('Escape');
  await expect(line(page, 8)).toBeFocused();
  await expect(field(page, 1)).toHaveValue('jk cl');
  await page.keyboard.press('j');
  await expect(line(page, 9)).toBeFocused();
  await page.keyboard.press('c');
  await expect(field(page, 2)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(line(page, 9)).toBeFocused();
  await expect(boxes(page)).toHaveCount(1);
  /** The next one can be far below: it comes whole over the foot. */
  for (let i = 0; i < 9; i++) await page.keyboard.press('j');
  const next = code(page).locator('[data-part=code-line]:focus');
  await expect(number(next)).toBeInViewport({ ratio: 1 });
  expect(await bottom(next)).toBeLessThanOrEqual(await top(foot(page)));
});

test('A letter redraws its box alone, and the page stays where it is', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 45), 'Une phrase');
  await line(page, 9).click();
  await page.keyboard.type('Une');
  await box(page, 2).evaluate((card) => {
    const seen: string[] = [];
    Object.assign(window, { seen });
    const scroller = card.closest('.scroller')!;
    scroller.addEventListener('scroll', () => seen.push('scroll'));
    new MutationObserver((all) => {
      for (const { target } of all) if (!card.contains(target)) seen.push((target as Element).outerHTML?.slice(0, 80) ?? target.textContent);
    }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  });
  await page.keyboard.type(' autre phrase');
  await expect(field(page, 2)).toHaveValue('Une autre phrase');
  expect(await page.evaluate(() => (window as unknown as { seen: string[] }).seen)).toEqual([]);
});

test('A box keeps its place at the left while the code slides, and is as wide as its column', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 13), 'Trop long.');
  const all = await place(code(page));
  const before = await place(box(page, 1));
  expect(before.x).toBeGreaterThanOrEqual(all.x);
  expect(before.x + before.width).toBeLessThanOrEqual(all.x + all.width);
  expect(before.width).toBeGreaterThan(0.8 * all.width);
  await code(page).evaluate((el) => (el.scrollLeft = 400));
  await expect.poll(() => code(page).evaluate((el) => el.scrollLeft)).toBe(400);
  expect(await place(box(page, 1))).toEqual(before);
  /** Its number stands at the right end of its line, over the end of its box, whatever shows of the code. */
  const mark = await place(line(page, 13).locator('[data-part=figure]'));
  expect(mark.x + mark.width).toBeCloseTo(before.x + before.width, 0);
});

test('A box shows two lines at least and ten at most, and counts what does not fit', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await line(page, 9).click();
  const high = () => field(page, 1).evaluate((el) => el.clientHeight / parseFloat(getComputedStyle(el).lineHeight));
  const empty = await high();
  expect(empty).toBeGreaterThan(2);
  expect(empty).toBeLessThan(3);
  await page.keyboard.type('Un');
  await page.keyboard.press('Enter');
  await page.keyboard.type('Deux');
  expect(await high(), 'a second line has its room already').toBe(empty);
  for (let i = 0; i < 14; i++) await page.keyboard.press('Enter');
  expect(await high()).toBeGreaterThan(10);
  expect(await high()).toBeLessThan(11);
  await expect(field(page, 1)).toHaveJSProperty('ariaInvalid', null);
  await field(page, 1).fill('é'.repeat(1030));
  await expect(field(page, 1)).toHaveAttribute('aria-invalid', 'true');
  await expect(box(page, 1)).toContainText('6 caractères de trop');
});

test('A file that is folded says which corrections it holds', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 9), 'Un');
  await corrects(page, line(page, 43), 'Deux', 2);
  const row = section(page).locator('[data-row="src/rates.ts"] summary');
  await expect(row.locator('[data-part=figure]')).toHaveCount(0);
  await row.click();
  await expect(boxes(page)).toHaveCount(0);
  await expect(row.locator('[data-part=figure]')).toHaveText(['1', '2']);
  await expect(row).toHaveAccessibleName(/2 corrections/);
  await row.click();
  await expect(field(page, 1)).toHaveValue('Un');
  await expect(field(page, 2)).toHaveValue('Deux');
});

test('No line opens a box in a window that sends nothing', { tag: '@flow' }, async ({ page }) => {
  await start(page, written({ subjects: [portal, search], adjust: (board) => void (board.desktop.agentSend = false) }));
  await expect(line(page, 9)).toBeVisible();
  await line(page, 9).click();
  await code(page).focus();
  await page.keyboard.press('c');
  await expect(boxes(page)).toHaveCount(0);
  await expect(line(page, 9)).not.toHaveAttribute('tabindex');
  await expect(line(page, 9)).toHaveCSS('cursor', 'auto');
});

test('Once its agent has finished no line opens a box, and what was written stays', { tag: '@flow' }, async ({ page }) => {
  const { subjects, refresh } = await start(page);
  await corrects(page, line(page, 9), 'Garde le jour.');
  subjects[0].state = 'resolved';
  await refresh();
  await expect(line(page, 10)).not.toHaveAttribute('tabindex');
  await line(page, 10).click();
  await expect(boxes(page)).toHaveCount(1);
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
});
