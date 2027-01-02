import { expect, test, type Locator, type Page } from '@playwright/test';
import { changed, codeIn, lineIn, table } from './pull';
import { poll, visit } from './rig';
import { agent, lineOf, other, pr, ready, reviewing, second, sheet, up, worker, works } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const line = (page: Page, number: number) => lineIn(codeIn(sheet(page)), number);
const boxes = (page: Page) => sheet(page).locator('[data-part=remark]');
const field = (page: Page, n: number) => boxes(page).getByRole('textbox', { name: new RegExp(`^Correction ${n},`) });
const box = (page: Page, n: number) => boxes(page).filter({ has: page.getByRole('textbox', { name: new RegExp(`^Correction ${n},`) }) });
const figure = (on: Locator) => on.locator('[data-part=figure]');
/** The start of a line, which is as long as the longest one. */
const number = (on: Locator) => on.locator('[data-part=number]');
/** The page keeps the commit that one reads until they ask for the next one. */
const turns = (page: Page) => sheet(page).getByRole('button', { name: 'Un nouveau commit est là' });
const foot = (page: Page) => agent(page).locator('.foot');
const act = (page: Page, name: string) => foot(page).getByRole('button', { name, exact: true });
const merge = (page: Page) => agent(page).getByRole('link', { name: 'Fusionner #241' });
const place = async (part: Locator) => (await part.boundingBox())!;
const top = async (part: Locator) => (await place(part)).y;
const bottom = async (part: Locator) => {
  const { y, height } = await place(part);
  return y + height;
};
/** How far a box is from its line, by the middle of their numbers. */
const off = async (page: Page, n: number, at: number) => {
  const [one, other] = await Promise.all([figure(box(page, n)), number(line(page, at))].map(place));
  return Math.abs(one.y + one.height / 2 - other.y - other.height / 2);
};
/** Puts a line so many pixels under the top of its page. */
const puts = (on: Locator, under: number) =>
  on.evaluate((line, under) => {
    const page = line.closest('.scroller')!;
    page.scrollTop += line.getBoundingClientRect().top - page.getBoundingClientRect().top - under;
  }, under);

/** The sheet of an order whose change has lines to correct. */
async function start(page: Page, one = ready(), size = { width: 1440, height: 900 }, more?: Parameters<typeof works>[2]) {
  await page.setViewportSize(size);
  const rig = await works(page, [one], more);
  rig.pull.files = [table(), changed('src/241.ts'), changed('ci.yml')];
  await lineOf(page, one.id).click();
  const file = sheet(page).locator('[data-row="src/rates.ts"] > details');
  await expect(file).toBeVisible();
  /** In one column each file is folded at first. */
  if (!(await file.evaluate((el: HTMLDetailsElement) => el.open))) await file.locator('> summary').click();
  return rig;
}
/** Writes a correction on this line, and stays in it. */
async function corrects(page: Page, on: number, words: string, n = 1) {
  await number(line(page, on)).click();
  await expect(field(page, n)).toBeFocused();
  await page.keyboard.type(words);
}

test('On the sheet of an order a correction stands in the margin, level with its line, and nothing of the code moves', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await puts(line(page, 9), 300);
  const lines = () => Promise.all([9, 10].map((number) => place(line(page, number))));
  const before = await lines();
  await corrects(page, 9, 'Garde le jour.');
  await expect(field(page, 1)).toHaveAccessibleName('Correction 1, src/rates.ts, ligne 9');
  expect(await lines()).toEqual(before);
  expect(await off(page, 1, 9)).toBeLessThan(2);
  const [margin, card] = [await place(agent(page)), await place(box(page, 1))];
  expect(card.x).toBeGreaterThan(margin.x);
  expect(card.x + card.width).toBeLessThan(margin.x + margin.width);
  await expect(figure(line(page, 9))).toHaveText('1');
  await page.keyboard.press('Escape');
  await expect(line(page, 9)).toBeFocused();
  await page.keyboard.press('c');
  await expect(field(page, 1)).toBeFocused();
});

test('A line at the foot of the page has its box over what sends it, then level with it as the page goes', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await puts(line(page, 60), (await place(sheet(page))).height - 40);
  const before = await top(line(page, 60));
  /** Pressed as a hand does: a click of the test would first bring the line over the foot. */
  const { x, y } = await place(number(line(page, 60)));
  await page.mouse.click(x + 8, y + 8);
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.type('Compte la nuit.');
  expect(await top(line(page, 60))).toBeCloseTo(before, 0);
  await expect.poll(async () => (await top(foot(page))) - (await bottom(box(page, 1)))).toBeCloseTo(12, 0);
  await expect(box(page, 1)).toBeInViewport({ ratio: 1 });
  await line(page, 60).hover();
  await page.mouse.wheel(0, 420);
  await expect.poll(() => off(page, 1, 60)).toBeLessThan(2);
  await page.mouse.wheel(0, -420);
  await expect.poll(async () => (await top(foot(page))) - (await bottom(box(page, 1)))).toBeCloseTo(12, 0);
});

test('Two boxes never cover each other, however long one gets', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await puts(line(page, 9), 200);
  await corrects(page, 11, 'Deux.');
  await corrects(page, 9, 'Un.', 2);
  const room = async () => (await top(box(page, 1))) - (await bottom(box(page, 2)));
  await expect.poll(room).toBeCloseTo(12, 0);
  for (let i = 0; i < 6; i++) await page.keyboard.press('Enter');
  await page.keyboard.type('Encore.');
  await expect.poll(room).toBeCloseTo(12, 0);
  expect(await off(page, 2, 9)).toBeLessThan(2);
  await expect(field(page, 2)).toBeFocused();
});

test('A box stands under the words of the agent, and comes with its line where they are longer than the page', { tag: '@flow' }, async ({ page }) => {
  await start(page, ready(), undefined, { subjects: [{ ...worker, said: Array.from({ length: 24 }, (_, i) => `Ligne ${i} de ce que je t’explique.`).join('\n\n') }] });
  await number(line(page, 9)).click();
  await expect(field(page, 1)).toBeFocused();
  const words = agent(page).getByRole('region', { name: 'Ce que dit Claude' }).locator('> div:not([data-part=strut])');
  expect((await top(box(page, 1))) - (await bottom(words))).toBeGreaterThanOrEqual(12);
  for (const part of [box(page, 1), number(line(page, 9))]) await expect(part).toBeInViewport({ ratio: 1 });
});

test('What became of the corrections that left is told under the words of their agent, over the boxes of the next ones', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page);
  await corrects(page, 8, 'Compte le jour.');
  await page.keyboard.press('Control+Enter');
  await expect(boxes(page)).toContainText('Envoyée à l’agent');
  pull.head = '3'.repeat(40);
  pull.files = [table({ start: 10, total: 'sum(all, day)' }), changed('ci.yml')];
  await poll(page);
  await turns(page).click();
  const words = agent(page).getByRole('region', { name: 'Ce que dit Claude' });
  const handled = words.getByRole('list', { name: 'Ta correction, d’après sa ligne' });
  await expect(handled).toContainText('ligne 12, changée');
  await expect(boxes(page)).toHaveCount(0);
  await handled.getByRole('button').click();
  await expect(line(page, 12)).toBeFocused();
  await page.keyboard.press('c');
  await expect(field(page, 1)).toBeFocused();
  expect((await top(box(page, 1))) - (await bottom(handled))).toBeGreaterThanOrEqual(12);
  await agent(page).getByRole('button', { name: 'Échange' }).click();
  await expect(agent(page).getByRole('region', { name: 'Échange avec Claude' })).toBeVisible();
  await expect(agent(page).getByRole('list', { name: 'Ta correction, d’après sa ligne' })).toHaveCount(0);
});

test('Without a margin a box is under its line: in one column, or while the whole talk takes its place', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, 9, 'Garde le jour.');
  const under = async () => (await top(box(page, 1))) - (await bottom(line(page, 9)));
  expect(await under()).toBeLessThan(0);
  await agent(page).getByRole('button', { name: 'Échange' }).click();
  await expect.poll(under).toBeCloseTo(8, 0);
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
  await agent(page).getByRole('button', { name: 'Fermer l’échange' }).click();
  await expect.poll(() => off(page, 1, 9)).toBeLessThan(2);
  await page.setViewportSize({ width: 800, height: 900 });
  await expect.poll(under).toBeCloseTo(8, 0);
});

test('A page that turns round while one writes keeps the box, the words and the caret', { tag: '@flow' }, async ({ page }) => {
  await start(page, ready(), { width: 390, height: 844 });
  await corrects(page, 9, 'Garde le jour.');
  for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowLeft');
  for (const [width, height] of [[844, 390], [390, 480]]) {
    await page.setViewportSize({ width, height });
    for (const part of [number(line(page, 9)), box(page, 1)]) await expect(part).toBeInViewport({ ratio: 1 });
    await expect(field(page, 1)).toBeFocused();
  }
  await page.keyboard.type('bon ');
  await expect(field(page, 1)).toHaveValue('Garde le bon jour.');
});

test('A field that the turn of the page hides before its line has it again keeps the caret', { tag: '@flow' }, async ({ page }) => {
  await start(page, ready(), { width: 844, height: 390 });
  await corrects(page, 9, 'Garde le jour.');
  for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowLeft');
  const margin = boxes(page).and(page.locator('[data-level]'));
  await margin.evaluate((card: HTMLElement) => void (card.style.display = 'none'));
  await expect.poll(() => page.evaluate(() => document.activeElement === document.body)).toBe(true);
  /** What the field does as it loses the focus waits for a timer: this one comes after it. */
  await page.evaluate(() => new Promise((over) => setTimeout(over)));
  await page.setViewportSize({ width: 390, height: 480 });
  await expect(margin).toHaveCount(0);
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.type('bon ');
  await expect(field(page, 1)).toHaveValue('Garde le bon jour.');
});

test('The day also withholds merge until the corrections leave', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, 9, 'Garde le jour.');
  await visit(page, 'Aujourd’hui');
  const day = page.locator('[data-part=day]');
  await expect(day).toBeVisible();
  await expect(day.getByRole('link', { name: 'Fusionner #241' })).toHaveCount(0);
  await expect(day).toContainText('1 correction non envoyée');
  await expect(day.getByRole('button', { name: 'Relire les corrections' })).toBeVisible();
  await expect(page.locator('[data-tab="order:redirection"]')).toContainText('À renvoyer');
});

test('An order whose agent has finished offers no new corrections', { tag: '@flow' }, async ({ page }) => {
  await start(page, ready(), undefined, { subjects: [{ ...worker, stage: 'done' }] });
  await expect(line(page, 9)).not.toHaveAttribute('tabindex');
});

test('A sheet keeps the corrections alone when this host stops showing files', { tag: '@flow' }, async ({ page }) => {
  let detail = true;
  await start(page, ready(), undefined, { adjust: (board) => void (board.desktop.personalDetail = detail) });
  await corrects(page, 9, 'Garde le jour.');
  await page.keyboard.press('Escape');
  detail = false;
  await poll(page);
  await expect(codeIn(sheet(page))).toHaveCount(0);
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
});

test('A correction can be withdrawn from the sheet without the files', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page);
  await corrects(page, 9, 'Garde le jour.');
  pull.head = '';
  await poll(page);
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(codeIn(sheet(page))).toHaveCount(0);
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
  await field(page, 1).fill('');
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.type('Et la nuit.');
  await expect(field(page, 1)).toHaveValue('Et la nuit.');
  await box(page, 1).getByRole('button').click();
  await expect(merge(page)).toBeVisible();
});

test('While corrections wait the merge is not offered, and what sends them stands in its place', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await expect(merge(page)).toBeVisible();
  await corrects(page, 9, 'Garde le jour.');
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
  await expect(merge(page)).toHaveCount(0);
  const tab = page.locator('[data-part=tab-word]').filter({ hasText: 'À renvoyer' });
  await expect(tab).toBeVisible();
  await expect(foot(page)).toContainText('Pour fusionner sans attendre, retire-la.');
  await corrects(page, 11, 'Et la nuit.', 2);
  await expect(foot(page)).toContainText('Pour fusionner sans attendre, retire-les.');
  for (const n of [1, 2]) await sheet(page).getByRole('button', { name: `Retirer la correction ${n}` }).click();
  await expect(merge(page)).toBeVisible();
  const notice = sheet(page).locator('.undo > div');
  await expect(notice).toBeInViewport({ ratio: 1 });
  expect((await place(notice)).height).toBeGreaterThanOrEqual(38);
  await expect(foot(page).getByRole('textbox')).toHaveAttribute('placeholder', 'Écrire à l’agent…');

  await corrects(page, 9, 'Garde le jour.');
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => chat.direct.map(({ message }) => message)).toEqual([expect.stringContaining('Garde le jour.')]);
  await expect(boxes(page)).toContainText('Envoyée à l’agent');
  await expect(tab).toHaveCount(0);
  await expect(merge(page)).toBeVisible();
});

test('A small page has what sends the corrections in the place of its act', { tag: '@flow' }, async ({ page }) => {
  await start(page, reviewing({ who: 'owner', phase: 'ready', action: `merge ${pr.url} on GitHub` }), { width: 800, height: 900 });
  await expect(foot(page).locator('[data-part=act]')).toBeVisible();
  await corrects(page, 9, 'Garde le jour.');
  await expect(act(page, 'Renvoyer 1 correction')).toBeVisible();
  await expect(foot(page).locator('[data-part=act]')).toBeHidden();
  await expect(agent(page)).not.toHaveAttribute('data-talk');
});

test('A new commit leaves the box where it is on the sheet, then its line has it again', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page);
  await puts(line(page, 9), 300);
  await corrects(page, 9, 'Garde le jo');
  const before = await place(box(page, 1));
  pull.head = '3'.repeat(40);
  pull.files = [table({ start: 10 }), changed('src/241.ts'), changed('ci.yml')];
  await poll(page);
  await expect(turns(page)).toBeVisible();
  await page.keyboard.type('ur.');
  expect(await place(box(page, 1))).toEqual(before);
  await turns(page).click();
  await expect(field(page, 1)).toHaveAccessibleName('Correction 1, src/rates.ts, ligne 13');
  await expect.poll(() => off(page, 1, 13)).toBeLessThan(2);
  await expect(field(page, 1)).toHaveValue('Garde le jour.');
});

test('A second correction of the same line comes back to it after a commit', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await start(page);
  await corrects(page, 9, 'Garde le jour.');
  await page.keyboard.press('Control+Enter');
  await expect(boxes(page)).toContainText('Envoyée à l’agent');
  await corrects(page, 9, 'Et la nuit.', 2);
  pull.head = '3'.repeat(40);
  pull.files = [table({ start: 10 })];
  await poll(page);
  await expect(turns(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(line(page, 9)).toBeFocused();
  await turns(page).click();
  await expect(field(page, 2)).toHaveAccessibleName(/ligne 13/);
  await expect(field(page, 2)).toHaveValue('Et la nuit.');
});

test('Corrections hold no merge of a version that the page does not show yet: the foot leads to it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page);
  await corrects(page, 9, 'Garde le jour.');
  await expect(foot(page)).toContainText('Pour fusionner sans attendre, retire-la.');
  chat.factory.orders = [second(ready())];
  await expect(foot(page).getByRole('button', { name: 'Lire la version 2' })).toBeVisible();
  await expect(foot(page)).not.toContainText('sans attendre');
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
});

test('Corrections written in another window immediately hold the merge here', { tag: '@flow' }, async ({ page, context }) => {
  await start(page);
  await expect(merge(page)).toBeVisible();
  const secondWindow = await context.newPage();
  await start(secondWindow);
  await corrects(secondWindow, 9, 'Garde le jour.');
  await expect(merge(page)).toHaveCount(0);
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
  await expect(page.locator('[data-part=tab-word]').filter({ hasText: 'À renvoyer' })).toBeVisible();
});

test('A pending suspension keeps its progress button even when a correction waits', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, 9, 'Garde le jour.');
  await (await other(page, 'Suspendre…')).click();
  const ask = page.getByRole('alertdialog', { name: 'Suspendre ce travail ?' });
  await ask.getByLabel('Pourquoi').fill('Après jeudi');
  const sent = rig.holdRequest('order');
  await ask.getByRole('button', { name: 'Suspendre' }).click();
  await expect.poll(sent.waiting).toBe(true);
  await ask.getByRole('button', { name: 'Fermer' }).click();
  await expect(agent(page).getByRole('button', { name: 'Suspension…' })).toBeVisible();
  sent.release('rejected');
  await expect(agent(page).getByRole('alert')).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
});

test('A receipt that removes the top visible correction line does not jump the page up', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, 8, 'Compte le jour.');
  const held = rig.holdRequest('agent-message');
  await act(page, 'Renvoyer 1 correction').click();
  await expect.poll(held.calls).toBe(1);
  rig.pull.head = '3'.repeat(40);
  rig.pull.files = [table({ start: 10, total: 'sum(all, day)' }), changed('ci.yml')];
  await poll(page);
  await turns(page).click();
  const lost = sheet(page).getByRole('region', { name: 'Une correction sans sa ligne' });
  const old = lost.locator('[data-line]');
  await expect(old).toBeVisible();
  const info = await old.evaluate((el) => {
    const scroller = el.closest('.scroller')!;
    const align = () => {
      const edge = Math.max(
        scroller.getBoundingClientRect().top,
        ...[...scroller.querySelectorAll<HTMLElement>('.order-steps, .order-who')]
          .filter((part) => getComputedStyle(part).position === 'sticky')
          .map((part) => part.getBoundingClientRect().bottom),
      );
      scroller.scrollTop += el.getBoundingClientRect().top - edge;
      return edge;
    };
    align();
    const edge = align();
    return { top: el.getBoundingClientRect().top, edge };
  });
  expect(info.top).toBeGreaterThan(80);
  const before = await sheet(page).evaluate((el) => el.scrollTop);
  held.pass();
  await expect(lost).toHaveCount(0);
  const after = await sheet(page).evaluate((el) => el.scrollTop);
  expect(after).toBeCloseTo(before, 0);
});

test('Ctrl Z takes back what was done last, one thing per press, and respects an already handled key', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const first = ready();
  const next = ready({ id: 'export', title: 'Exporter les factures', threadId: undefined });
  const rig = await works(page, [first, next]);
  rig.pull.files = [table(), changed('src/241.ts'), changed('ci.yml')];
  await lineOf(page, next.id).click();
  await visit(page, 'Aujourd’hui');
  await lineOf(page, first.id).click();
  const file = sheet(page).locator('[data-row="src/rates.ts"] > details');
  await expect(file).toBeVisible();
  if (!(await file.evaluate((el: HTMLDetailsElement) => el.open))) await file.locator('> summary').click();

  const shut = page.getByRole('button', { name: new RegExp(`^Fermer l’onglet ${next.title}`) });
  const withdraw = () => sheet(page).getByRole('button', { name: 'Retirer la correction 1' }).click();
  const closeTab = async () => {
    await shut.click();
    await expect(shut).toHaveCount(0);
  };
  const key = (repeat = false) =>
    page.evaluate((repeat) => {
      const event = new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, repeat, bubbles: true, cancelable: true });
      document.activeElement!.dispatchEvent(event);
      return event.defaultPrevented;
    }, repeat);

  // Tab closed first, correction withdrawn second: correction comes back first, then tab.
  await corrects(page, 9, 'Garde le jour.');
  await closeTab();
  await withdraw();
  await expect(boxes(page)).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(boxes(page)).toHaveCount(1);
  await expect(shut).toHaveCount(0);
  await sheet(page).locator('h1').focus();
  await page.keyboard.press('Control+z');
  await expect(shut).toHaveCount(1);

  // Correction withdrawn first, tab closed second: tab comes back first, repeat does not undo the correction.
  await withdraw();
  await expect(boxes(page)).toHaveCount(0);
  await closeTab();
  await page.keyboard.press('Control+z');
  await expect(shut).toHaveCount(1);
  await expect(boxes(page)).toHaveCount(0);
  expect(await key(true), 'holding Ctrl+Z takes no second thing back').toBe(true);
  await expect(boxes(page)).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(boxes(page)).toHaveCount(1);
  await sheet(page).locator('h1').focus();
  expect(await key(), 'nothing left to undo leaves Ctrl+Z alone').toBe(false);

  // A key already handled elsewhere is not taken by the window undo.
  await closeTab();
  await page.evaluate(() => {
    const hold = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.key.toLowerCase() !== 'z') return;
      e.preventDefault();
      window.removeEventListener('keydown', hold, { capture: true });
    };
    window.addEventListener('keydown', hold, { capture: true });
  });
  await page.keyboard.press('Control+z');
  await expect(shut).toHaveCount(0);
});
