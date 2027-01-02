import { createHash } from 'node:crypto';
import { expect, test, type Locator, type Page } from '@playwright/test';
import type { ChangedFile } from '../src/pull';
import { beside, day, name, now, portal, says as speaks, search, type Ask } from './beside';
import { changed, codeIn, lineIn, many, opens, pulls, table } from './pull';
import { afterWorkspaceResize, caretAt, poll } from './rig';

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
  await opens(page, 'Iris');
  await expect(section(page).locator('[data-row]').first()).toBeVisible();
  return { ...rig, pull };
}

const section = (page: Page) => beside(page).locator('[data-part=agent-pull]');
const code = (page: Page, path?: string) => codeIn(section(page), path);
const line = (page: Page, number: number, path?: string) => lineIn(code(page, path), number);
/** A line that the change took away, by the number it had. */
const taken = (page: Page, number: number, path?: string) => lineIn(code(page, path), number, true);
const field = (page: Page, n: number) => boxes(page).getByRole('textbox', { name: new RegExp(`^Correction ${n},`) });
const boxes = (page: Page) => section(page).locator('[data-part=remark]');
const box = (page: Page, n: number) => boxes(page).filter({ has: page.getByRole('textbox', { name: new RegExp(`^Correction ${n},`) }) });
const foot = (page: Page) => beside(page).locator('.foot');
const act = (page: Page, name: string) => foot(page).getByRole('button', { name, exact: true });
/** What the owner says with the corrections, in the place of a message to their agent. */
const word = (page: Page) => foot(page).getByRole('textbox');
const leads = (page: Page, n: number) => foot(page).getByRole('button', { name: new RegExp(`^Voir la correction ${n} :`) });
/** What is said under the act, or over it. */
const says = (page: Page) => foot(page).locator('[data-part=waiting-line]');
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
/** Unfolds these rows, the folder before its files. */
async function unfolds(page: Page, ...rows: string[]) {
  for (const row of rows) {
    const details = section(page).locator(`[data-row="${row}"] > details`);
    if (!(await details.evaluate((el: HTMLDetailsElement) => el.open))) await details.locator('> summary').click();
    await expect(details).toHaveAttribute('open');
  }
}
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
  await page.keyboard.press('c');
  await expect(code(page)).toBeFocused();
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
  const { holdRequest } = await start(page);
  await corrects(page, line(page, 45), 'Une phrase');
  /** What is read again by itself redraws the page too: both reads come late, and are over before the letters that count. */
  const reads = ['snapshot', 'agent-history'].map((read) => holdRequest(read, true));
  await line(page, 9).click();
  await page.keyboard.type('Une');
  await expect
    .poll(async () => {
      await page.clock.runFor(1_000);
      return reads.every((read) => read.calls() === 1);
    })
    .toBe(true);
  for (const read of reads) read.pass();
  /** The first letter counts one more correction: the day is drawn again, then the hidden views once the window has time. */
  await box(page, 2).evaluate((card) => {
    const seen: string[] = [];
    Object.assign(window, { seen });
    const scroller = card.closest('.scroller')!;
    scroller.addEventListener('scroll', () => seen.push('scroll'));
    new MutationObserver((all) => {
      for (const { target } of all) if (!card.contains(target)) seen.push((target as Element).outerHTML?.slice(0, 80) ?? target.textContent);
    }).observe(document.body, { subtree: true, childList: true, attributes: true, characterData: true });
  });
  const seen = () => page.evaluate(() => (window as unknown as { seen: string[] }).seen.splice(0));
  /** A box that opens draws the page once more, which can come after its first letters. */
  await expect(async () => {
    await page.waitForTimeout(200);
    expect(await seen()).toEqual([]);
  }).toPass();
  await page.keyboard.type(' autre phrase');
  await expect(field(page, 2)).toHaveValue('Une autre phrase');
  /** What a letter would draw later counts too. */
  await page.clock.runFor(500);
  await afterWorkspaceResize(page);
  expect(await seen()).toEqual([]);
});

test('A reading of the agent that brings nothing draws nothing again', { tag: '@flow' }, async ({ page }) => {
  const { calls } = await start(page);
  await corrects(page, line(page, 9), 'Une phrase');
  const read = () => calls.filter((call) => call['agent-stream']).length;
  const again = async () => {
    const before = read();
    await expect.poll(read, { timeout: 10_000 }).toBeGreaterThan(before + 1);
  };
  await again();
  await beside(page).evaluate((side) => {
    const seen: string[] = [];
    Object.assign(window, { seen });
    new MutationObserver((all) => {
      for (const { target } of all) seen.push((target as Element).outerHTML?.slice(0, 80) ?? target.textContent);
    }).observe(side, { subtree: true, childList: true, attributes: true, characterData: true });
  });
  await again();
  expect(await page.evaluate(() => (window as unknown as { seen: string[] }).seen)).toEqual([]);
});

test('A box keeps its place at the left while the code slides, and is as wide as its column', { tag: '@flow' }, async ({ page }) => {
  await start(page, written(), { width: 900, height: 944 });
  await unfolds(page, 'src/rates.ts');
  await corrects(page, line(page, 13), 'Trop long.');
  const all = await place(code(page));
  const before = await place(box(page, 1));
  expect(before.x).toBeGreaterThanOrEqual(all.x);
  expect(before.x + before.width).toBeLessThanOrEqual(all.x + all.width);
  expect(before.width).toBeGreaterThan(600);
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
  await page.keyboard.press('Escape');
  await expect(field(page, 1)).toHaveJSProperty('scrollTop', 0);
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

test('A thread that now answers read-only offers no new corrections', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const read = rig.holdRequest('agent-history');
  rig.subjects[0].note = 'Dernière réponse';
  await poll(page);
  await expect.poll(read.waiting).toBe(true);
  read.release({ version: 1, live: false, messages: [], more: false });
  const next = rig.holdRequest('agent-history');
  await expect(beside(page)).toContainText('Lecture seule');
  await expect(line(page, 9)).not.toHaveAttribute('tabindex');
  next.pass();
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

const head = 'Corrections sur la PR 241, au commit 1111111 :';
const both = [head, '1. src/rates.ts:43 `day1: rate(1),`\n   Compte-les.', '2. src/rates.ts:9 `const next = { ...all, total };`\n   Garde le jour.\n\n   Et la nuit.'].join('\n\n');
type Rig = Awaited<ReturnType<typeof start>>;
/** What its agent has. */
const has = ({ chat }: Rig) => chat.direct.map(({ message }) => message);
/** The operation that this device keeps until its receipt. */
const pending = (page: Page) =>
  page.evaluate(() => {
    const [, kept] = Object.entries(localStorage).find(([key]) => key.includes(':corrections:')) ?? [];
    return kept && (JSON.parse(kept) as { leaving?: { operation: string } }).leaving?.operation;
  });
/** The corrections that have left. */
const gone = (page: Page) => boxes(page).filter({ hasText: 'Envoyée à l’agent' });
/** Two corrections that wait, the last one with the focus. */
async function two(page: Page, pull = written()) {
  const rig = await start(page, pull);
  await corrects(page, line(page, 43), 'Compte-les.');
  await line(page, 9).click();
  await expect(field(page, 2)).toBeFocused();
  await field(page, 2).fill('Garde le jour.\n\nEt la nuit.');
  await expect(act(page, 'Renvoyer 2 corrections')).toBeEnabled();
  return rig;
}
/** The reply is lost, and Fleet is asked a second later what it has: the test answers that too. */
async function lost(page: Page, rig: Rig, press: () => Promise<void>, found: 'pass' | 'offline') {
  const sent = rig.holdRequest('agent-message');
  await press();
  await expect.poll(sent.calls).toBe(1);
  const operation = await pending(page);
  sent.release('offline');
  const read = rig.holdRequest('agent-message');
  await expect.poll(async () => (await page.clock.runFor(500), read.calls())).toBe(1);
  if (found === 'pass') read.pass();
  else read.release(found);
  return operation;
}

test('As a box opens the foot is the one that sends it, and nothing moves at the first letter', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await expect(act(page, 'Envoyer à Iris')).toBeVisible();
  await line(page, 9).click();
  await expect(field(page, 1)).toBeFocused();
  await expect(act(page, 'Renvoyer 1 correction')).toBeDisabled();
  await expect(act(page, 'Envoyer à Iris')).toHaveCount(0);
  await expect(word(page)).toHaveAttribute('placeholder', 'Un mot avec ta correction…');
  await expect(foot(page)).toContainText('Clique une ligne pour en ajouter');
  const before = [await place(foot(page)), await place(box(page, 1)), await place(word(page))];
  await page.keyboard.type('G');
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
  expect([await place(foot(page)), await place(box(page, 1)), await place(word(page))]).toEqual(before);
  await expect(foot(page)).toContainText('Iris la lit tout de suite, puis les contrôles repartent à son prochain commit.');
  await page.keyboard.press('Backspace');
  await expect(act(page, 'Renvoyer 1 correction')).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(act(page, 'Envoyer à Iris')).toBeVisible();
  await expect(word(page)).toHaveAttribute('placeholder', 'Écrire à l’agent…');
});

test('One message takes every correction with the word under them, and all of it stays on the page', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await word(page).fill('Le reste me va.');
  await act(page, 'Renvoyer 2 corrections et un mot').click();
  await expect.poll(() => rig.chat.direct.map(({ thread, message }) => ({ thread, message }))).toEqual([{ thread: 't0', message: both + '\n\nLe reste me va.' }]);
  await expect(word(page)).toBeFocused();
  await expect(word(page)).toHaveValue('');
  await expect(act(page, 'Envoyer à Iris')).toBeDisabled();
  await expect(beside(page).locator('article').filter({ hasText: head })).toHaveCount(1);
  for (const [n, on, words] of [[1, 43, 'Compte-les.'], [2, 9, 'Garde le jour.']] as const) {
    const card = gone(page).filter({ hasText: words });
    await under(line(page, on), card);
    for (const role of ['textbox', 'button'] as const) await expect(card.getByRole(role)).toHaveCount(0);
    await expect(line(page, on).locator('[data-part=figure]')).toHaveText(String(n));
  }

  /** The next one goes on from there, and leaves alone, even once the app has started again. */
  await corrects(page, line(page, 11), 'Rends zéro.', 3);
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
  await page.reload();
  await opens(page, 'Iris');
  await expect(boxes(page)).toHaveCount(3);
  await expect(field(page, 3)).toHaveValue('Rends zéro.');
  await act(page, 'Renvoyer 1 correction').click();
  await expect(gone(page)).toHaveCount(3);
  expect(has(rig).at(-1)).toBe('Correction sur la PR 241, au commit 1111111 :\n\n3. src/rates.ts:11 `return null;`\n   Rends zéro.');
});

test('Ctrl with Enter sends from the box that one writes in, once, and Enter in the word leads to the act', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await word(page).fill('Merci.');
  await page.keyboard.press('Enter');
  await expect(act(page, 'Renvoyer 2 corrections et un mot')).toBeFocused();
  await expect(word(page)).toHaveValue('Merci.');
  const held = rig.holdRequest('agent-message');
  await field(page, 1).focus();
  await page.keyboard.down('Control');
  for (const _ of 'xxx') await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  await page.keyboard.up('Control');
  await expect(act(page, 'Envoi…')).toBeVisible();
  expect(held.calls()).toBe(1);
  await expect(field(page, 1)).toHaveValue('Compte-les.');
  await expect(field(page, 1)).toBeFocused();
  held.pass();
  await expect(gone(page)).toHaveCount(2);
  expect(has(rig)).toEqual([both + '\n\nMerci.']);
  await expect(line(page, 43), 'the box that had the focus is no field any more').toBeFocused();
});

test('News of another window that comes late takes back nothing of what was written here since', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 69), 'Garde');
  const late = await page.evaluate(() => {
    const key = Object.keys(localStorage).find((key) => key.includes(':corrections:') && key.endsWith(':draft'))!;
    return { key, newValue: localStorage.getItem(key) };
  });
  await page.keyboard.type(' le jour');
  await page.evaluate((late) => void dispatchEvent(new StorageEvent('storage', { ...late, storageArea: localStorage })), late);
  await page.keyboard.type(' dans la clé.');
  await expect(field(page, 1)).toHaveValue('Garde le jour dans la clé.');
});

test('While they leave they are read, another line can be corrected, and the page stays where it is', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await word(page).fill('Merci.');
  const held = rig.holdRequest('agent-message');
  const before = await top(line(page, 9));
  await act(page, 'Renvoyer 2 corrections et un mot').click();
  await expect(act(page, 'Envoi…')).toBeFocused();
  for (const one of [field(page, 1), field(page, 2), word(page)]) await expect(one).toHaveAttribute('readonly');
  await expect(boxes(page).getByRole('button')).toHaveCount(0);
  await expect(says(page)).toBeHidden();
  await page.clock.runFor(3000);
  await expect(says(page)).toContainText('Fleet n’a pas encore répondu. Tu peux aller ailleurs.');
  await expect(beside(page).locator('article').filter({ hasText: head })).toHaveCount(0);
  expect(await top(line(page, 9))).toBeCloseTo(before, 0);
  await corrects(page, line(page, 11), 'Rends zéro.', 3);
  held.pass();
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();
  await expect(gone(page)).toHaveCount(2);
  await expect(field(page, 3)).toBeFocused();
  await expect(field(page, 3)).toHaveValue('Rends zéro.');
  await expect(word(page)).toHaveValue('');
  expect(has(rig)).toEqual([both + '\n\nMerci.']);
});

for (const width of [1512, 1200])
  test(`The act keeps its place at ${width} px, whatever is said beside it`, { tag: '@flow' }, async ({ page }) => {
    const rig = await two(page);
    await page.setViewportSize({ width, height: 944 });
    const button = foot(page).getByRole('button', { name: /^(Renvoyer 2 corrections|Envoi…)$/ });
    await expect(button).toBeEnabled();
    const before = await place(button);
    const held = rig.holdRequest('agent-message');
    await button.click();
    await page.clock.runFor(3000);
    await expect(says(page)).toContainText('Fleet n’a pas encore répondu.');
    expect(await top(button)).toBeCloseTo(before.y, 0);
    held.release('rejected');
    await expect(says(page)).toHaveText('Pas parti : Fleet l’a refusé. Tes corrections restent ici.');
    await expect(button).toHaveText(/^Renvoyer/);
    expect(await place(button)).toEqual(before);
  });

test('A second window waits while the first one sends its corrections', { tag: '@flow' }, async ({ page, context }) => {
  const rig = await two(page);
  const sent = rig.holdRequest('agent-message');
  await act(page, 'Renvoyer 2 corrections').click();
  await expect.poll(sent.calls).toBe(1);
  const other = await context.newPage();
  await other.clock.install({ time: now });
  const next = await start(other);
  await expect(boxes(other)).toHaveCount(2);
  /** Fleet can still answer that it has no receipt. */
  await other.clock.runFor(2000);
  await poll(other);
  await expect(field(other, 1)).toHaveAttribute('readonly');
  sent.pass();
  await expect(gone(page)).toHaveCount(2);
  await expect(gone(other)).toHaveCount(2);
  expect(has(rig)).toEqual([both]);
  expect(has(next)).toEqual([]);
});

test('An earlier reading cannot replace another window’s receipt', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await word(page).fill('Merci.');
  const sent = rig.holdRequest('agent-message');
  await page.evaluate(() => {
    const [key, text] = Object.entries(localStorage).find(([key]) => key.includes(':corrections:'))!;
    const state = JSON.parse(text);
    const [draft] = Object.entries(localStorage).find(([name, value]) => name.includes(':agent:') && name.endsWith(':draft') && value === 'Merci.')!;
    const to = draft.slice(0, -6);
    state.leaving = { operation: 'other', ids: [state.items[0].id], head: state.items[0].head, to, told: 'Un' };
    localStorage.setItem(key, JSON.stringify(state));
  });
  await act(page, 'Renvoyer 2 corrections et un mot').click();
  await expect.poll(sent.calls).toBe(1);
  await expect.poll(() => pending(page)).toBe('other');
  sent.release({ version: 1, message: null });
  await expect(says(page)).toContainText('Pas parti');
  expect(has(rig)).toEqual([]);
});

test('A refusal still shows when the next commit arrived during the send', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const held = rig.holdRequest('agent-message');
  await act(page, 'Renvoyer 2 corrections').click();
  await expect.poll(held.calls).toBe(1);
  await commits(page, rig, table({ start: 10 }), changed('ci.yml'));
  await expect(field(page, 1)).toHaveAccessibleName(/ligne 47/);
  held.release('rejected');
  await expect(says(page)).toContainText('Pas parti');
});

test('What did not leave says why, stays, and leaves again as the same message until it changes', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const press = () => act(page, 'Renvoyer 2 corrections').click();
  const refused = async () => {
    const held = rig.holdRequest('agent-message');
    await press();
    await expect.poll(held.calls).toBe(1);
    const operation = await pending(page);
    held.release('rejected');
    await expect(says(page)).toHaveText('Pas parti : Fleet l’a refusé. Tes corrections restent ici.');
    return operation;
  };
  const operation = await refused();
  await expect(says(page)).toHaveRole('alert');
  await expect(act(page, 'Renvoyer 2 corrections')).toBeFocused();
  expect(await pending(page)).toBeUndefined();
  expect(await refused()).toBe(operation);
  await field(page, 1).fill('Compte-les.!');
  await expect(says(page), 'it is another message from here on').toBeHidden();
  expect(await refused()).not.toBe(operation);
  await field(page, 1).fill('Compte-les.');
  await press();
  await expect(gone(page)).toHaveCount(2);
  expect(has(rig)).toEqual([both]);
});

test('A reply that is lost is no failure when Fleet has the message', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  rig.chat.state.failAck = true;
  await act(page, 'Renvoyer 2 corrections').click();
  await expect.poll(() => has(rig)).toEqual([both]);
  await expect.poll(async () => (await page.clock.runFor(500), gone(page).count())).toBe(2);
  await expect(says(page)).toBeHidden();
  expect(has(rig)).toEqual([both]);
});

test('When nobody knows whether they left, the act verifies it and sends nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const unsure = 'Hors connexion. Fleet l’a peut-être reçu. Le vérifier ne l’envoie pas une deuxième fois.';
  const operation = await lost(page, rig, () => act(page, 'Renvoyer 2 corrections').click(), 'offline');
  await expect(says(page)).toHaveText(unsure);
  await expect(field(page, 1)).toHaveAttribute('readonly');
  /** The app starts again: it still has to be known, and it is asked by itself. */
  const again = rig.holdRequest('agent-message');
  await page.reload();
  await opens(page, 'Iris');
  await expect(field(page, 1)).toHaveValue('Compte-les.');
  await expect(field(page, 1)).toHaveAttribute('readonly');
  await expect.poll(async () => (await page.clock.runFor(500), again.calls())).toBe(1);
  again.release('offline');
  await expect(says(page)).toHaveText(unsure);
  await page.clock.runFor(300);
  await act(page, 'Vérifier l’envoi').click();
  await expect(says(page)).toHaveText('Pas parti : Fleet ne l’a pas reçu. Tes corrections restent ici.');
  await expect(field(page, 1)).toBeEditable();
  expect(has(rig)).toEqual([]);
  await page.clock.runFor(300);
  await act(page, 'Renvoyer 2 corrections').click();
  await expect(gone(page)).toHaveCount(2);
  expect(rig.chat.direct.map(({ operation, message }) => [operation, message])).toEqual([[operation, both]]);
});

test('After its agent started again Fleet is asked what the one before it got, and nothing leaves twice', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const iris = rig.subjects.find(({ agent }) => agent === 'Iris')!;
  const restarts = async (run: string) => {
    iris.run = run;
    await page.reload();
    await opens(page, 'Iris');
    await expect(boxes(page)).toHaveCount(2);
  };
  const first = await lost(page, rig, () => act(page, 'Renvoyer 2 corrections').click(), 'offline');
  await restarts('2');
  const lostIt = says(page).filter({ hasText: 'Pas parti : Fleet ne l’a pas reçu. Tes corrections restent ici.' });
  await expect.poll(async () => (await page.clock.runFor(500), lostIt.count())).toBe(1);
  expect(await pending(page)).toBeUndefined();

  const sent = rig.holdRequest('agent-message');
  await page.clock.runFor(300);
  await act(page, 'Renvoyer 2 corrections').click();
  await expect.poll(sent.calls).toBe(1);
  const second = await pending(page);
  expect(second).not.toBe(first);
  sent.pass();
  await expect(gone(page)).toHaveCount(2);
  expect(rig.chat.direct.map(({ operation }) => operation)).toEqual([second]);
});

test('What the agent got before it started again counts as sent', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const iris = rig.subjects.find(({ agent }) => agent === 'Iris')!;
  const operation = (await lost(page, rig, () => act(page, 'Renvoyer 2 corrections').click(), 'offline'))!;
  const generation = createHash('sha256').update(iris.id).digest('hex');
  rig.chat.direct.push({ seq: 1, operation, mission: 'parent', thread: iris.id, generation, message: both, sent: now, received: null, answered: null, reply: null });
  iris.run = '2';
  await page.reload();
  await opens(page, 'Iris');
  await expect.poll(async () => (await page.clock.runFor(500), gone(page).count())).toBe(2);
  await expect(says(page)).toBeHidden();
  expect(has(rig)).toEqual([both]);
});

test('A correction that is too long keeps the others here, and the act leads to it', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await field(page, 1).fill('é'.repeat(1030));
  await expect(act(page, 'Correction 1 trop longue')).toBeVisible();
  await expect(act(page, 'Correction 1 trop longue')).not.toHaveAttribute('data-variant', 'default');
  await page.setViewportSize({ width: 1512, height: 600 });
  await puts(line(page, 9), 300);
  await expect(field(page, 1)).not.toBeInViewport();
  await act(page, 'Correction 1 trop longue').click();
  await expect(field(page, 1)).toBeFocused();
  await expect(box(page, 1)).toBeInViewport({ ratio: 1 });
  await page.keyboard.press('Control+Enter');
  await field(page, 1).fill('é'.repeat(1024));
  await expect(act(page, 'Renvoyer 2 corrections')).toBeEnabled();
  expect(has(rig)).toEqual([]);

  /** A message holds 8,192 bytes. The code of the lines gives way first, then the act says what is too much. */
  await word(page).fill('é'.repeat(3100));
  await expect(act(page, 'Mot trop long')).toBeVisible();
  await expect(foot(page)).toContainText(/ caractères de trop, 8 Ko au plus/);
  await act(page, 'Mot trop long').click();
  await expect(word(page)).toBeFocused();
  await word(page).fill('é'.repeat(2996));
  await act(page, 'Renvoyer 2 corrections et un mot').click();
  await expect(gone(page)).toHaveCount(2);
  const start = head + '\n\n1. src/rates.ts:43\n   éééé';
  expect(has(rig)[0].slice(0, start.length)).toBe(start);
});

for (const folded of ['src/rates.ts', 'src/'])
  test(`A number leads to its correction, whole with its line, even once ${folded} is folded`, { tag: '@flow' }, async ({ page }) => {
    const pull = written();
    if (folded === 'src/') pull.first.files.push(...many(12, 'rien'));
    await start(page, pull);
    if (folded === 'src/') await unfolds(page, 'src/', 'src/rates.ts');
    await corrects(page, line(page, 43), 'Compte-les.');
    await corrects(page, line(page, 9), 'Garde le jour.', 2);
    await section(page).locator(`[data-row="${folded}"] > details > summary`).click();
    await expect(boxes(page)).toHaveCount(0);
    await leads(page, 1).click();
    await expect(field(page, 1)).toBeFocused();
    for (const part of [number(line(page, 43)), box(page, 1)]) await expect(part).toBeInViewport({ ratio: 1 });
    expect(await bottom(box(page, 1))).toBeLessThanOrEqual(await top(foot(page)));
    await caretAt(field(page, 1), 0);
    await leads(page, 2).click();
    await expect(field(page, 2)).toBeFocused();
    await leads(page, 1).click();
    await page.keyboard.type('Oui, ');
    await expect(field(page, 1), 'the caret is where it was left').toHaveValue('Oui, Compte-les.');
  });

test('Without Fleet one goes on writing, and nothing leaves by itself', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  rig.state.offline = true;
  await poll(page);
  await expect(act(page, 'Renvoyer 2 corrections')).toBeDisabled();
  await expect(foot(page)).toContainText('Hors connexion depuis');
  await expect(foot(page).getByRole('button', { name: 'Réessayer' })).toBeVisible();
  await field(page, 1).fill('Compte-les tous.');
  await corrects(page, line(page, 11), 'Rends zéro.', 3);
  await word(page).fill('Merci.');
  await page.keyboard.press('Control+Enter');
  await expect(act(page, 'Renvoyer 3 corrections et un mot')).toBeDisabled();
  rig.state.offline = false;
  await poll(page);
  await expect(act(page, 'Renvoyer 3 corrections et un mot')).toBeEnabled();
  expect(has(rig)).toEqual([]);
});

/** Its agent has pushed another commit, with these files. */
async function commits(page: Page, { pull }: Rig, ...files: ChangedFile[]) {
  Object.assign(pull.first, { head: '3'.repeat(40), files });
  await poll(page);
}
const soon = 'Un nouveau commit est là. Il s’affiche quand tu quittes ta correction.';
/** What the next version made of those that left. */
const handled = (page: Page) => section(page).getByRole('list', { name: /^T(es|a) corrections?, d’après / });
/** The corrections whose line does not show, over the files. */
const adrift = (page: Page) => section(page).getByRole('region', { name: /sans (sa|leur) ligne$/ });

test('Another commit waits for the end of a sentence, then each correction is back under its line', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 43), 'Compte');
  const read = rig.pull.parts();
  const places = () => Promise.all([line(page, 43), box(page, 1), foot(page)].map(place));
  const before = await places();
  await commits(page, rig, table({ start: 10 }), changed('ci.yml'));
  await expect(foot(page)).toContainText(soon);
  await page.keyboard.type('-les tous.');
  await expect(field(page, 1)).toHaveValue('Compte-les tous.');
  expect(await places()).toEqual(before);
  /** From one line to another one goes on with the same version. */
  await corrects(page, line(page, 9), 'Garde le jour.', 2);
  await expect(foot(page)).toContainText(soon);
  expect(rig.pull.parts(), 'nothing was read for it').toEqual(read);

  await page.keyboard.press('Escape');
  await expect(foot(page)).not.toContainText(soon);
  await expect(field(page, 1)).toHaveAccessibleName('Correction 1, src/rates.ts, ligne 47');
  await under(line(page, 47), box(page, 1));
  await under(line(page, 13), box(page, 2));
  await act(page, 'Renvoyer 2 corrections').click();
  await expect(gone(page)).toHaveCount(2);
  expect(has(rig)).toEqual([
    [
      'Corrections sur la PR 241, au commit 3333333 :',
      '1. src/rates.ts:47 `day1: rate(1),`\n   Compte-les tous.',
      '2. src/rates.ts:13 `const next = { ...all, total };`\n   Garde le jour.',
    ].join('\n\n'),
  ]);
});

test('Once the other commit shows, the page is back at the correction that was left, and the keyboard goes on from its line', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 65), 'Compte-les.');
  const before = await top(line(page, 65));
  await commits(page, rig, table({ start: 10 }), changed('ci.yml'));
  await expect(foot(page)).toContainText(soon);
  await page.keyboard.press('Escape');
  await expect(line(page, 69)).toBeFocused();
  expect(await top(line(page, 69))).toBeCloseTo(before, 0);
  await page.keyboard.press('k');
  await expect(line(page, 68)).toBeFocused();
});

test('The page stays where one has gone while the other commit was read', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 65), 'Compte-les.');
  let go!: () => void;
  const wait = new Promise<void>((done) => (go = done));
  rig.pull.state.answer = () => wait;
  await commits(page, rig, table({ start: 10 }), changed('ci.yml'));
  await expect(foot(page)).toContainText(soon);
  await section(page).getByRole('heading', { level: 3 }).evaluate((title) => title.scrollIntoView());
  await section(page).getByRole('heading', { level: 3 }).click();
  await expect(section(page)).toContainText('Lecture en cours…');
  // Without its files the page is short: it settles first, back at its top where the fonts make it fit.
  const before = await section(page).evaluate(async (el) => {
    for (let frame = 0; frame < 6; frame++) await new Promise((done) => requestAnimationFrame(done));
    return el.closest('.scroller')!.scrollTop;
  });
  await expect(section(page).getByRole('heading', { level: 3 })).toBeInViewport();
  go();
  await expect(line(page, 69)).toBeAttached();
  await expect(section(page).getByRole('heading', { level: 3 })).toBeInViewport();
  expect(await section(page).evaluate((el) => el.closest('.scroller')!.scrollTop)).toBe(before);
});

test('What leaves while another commit waits leaves with it, and stays under its line until the end of the sentence', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  await commits(page, rig, table({ start: 10 }));
  await expect(foot(page)).toContainText(soon);
  const held = rig.holdRequest('agent-message');
  await page.keyboard.press('Control+Enter');
  await expect.poll(held.calls).toBe(1);
  await corrects(page, line(page, 11), 'Rends', 3);
  held.pass();
  await expect(gone(page)).toHaveCount(2);
  await under(line(page, 9), gone(page).first());
  await page.keyboard.type(' zéro.');
  await expect(field(page, 3)).toHaveValue('Rends zéro.');
  await corrects(page, line(page, 45), 'Et là ?', 4);
  await page.keyboard.press('Escape');
  await expect(field(page, 3)).toHaveAccessibleName(/ligne 15$/);
  await expect(gone(page)).toHaveCount(2);
  await under(line(page, 13), gone(page).first());
});

test('What is read of the change stays as it is while one writes there, whatever GitHub answers', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const { first, state, parts } = rig.pull;
  await corrects(page, line(page, 43), 'Compte');
  const before = await place(line(page, 43));
  const reads = async (minutes: number, last: string) => {
    first.updatedAt = new Date(now + minutes * 60_000).toISOString();
    const { length } = parts();
    await poll(page);
    await expect.poll(() => parts().slice(length).at(-1)).toBe(last);
  };
  /** Its base has moved, its files and its checks with it. */
  Object.assign(first, { base: 'd'.repeat(40), files: [table({ start: 10 })], checks: [] });
  await reads(1, 'files 1');
  await page.keyboard.type('-les');
  await expect(field(page, 1)).toHaveValue('Compte-les');
  expect(await place(line(page, 43))).toEqual(before);
  /** Then another commit came, that the snapshot does not know yet. */
  state.answer = () => ({ version: 1, state: 'changed' });
  await reads(2, 'detail');
  await page.keyboard.type(' tous.');
  await expect(field(page, 1)).toHaveValue('Compte-les tous.');
  expect(await place(line(page, 43))).toEqual(before);
  await page.keyboard.press('Escape');
  await expect(section(page)).toContainText('Un nouveau commit vient d’arriver.');
  await expect(leads(page, 1)).toBeVisible();
});

test('What comes over a box does not move it, even at the top of the page', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 9), 'Garde le jour.');
  await beside(page).getByRole('heading', { level: 3 }).click();
  await expect(field(page, 1)).not.toBeFocused();
  await field(page, 1).click();
  expect(await box(page, 1).evaluate((card) => card.closest('.scroller')!.scrollTop)).toBe(0);
  const before = await place(box(page, 1));
  speaks(rig, 't0', 'Je relis les prix de chaque jour avant de continuer.\n\nPuis je range la table.\n\nEt je te le montre.');
  await poll(page);
  await expect(beside(page)).toContainText('Et je te le montre.');
  expect(await place(box(page, 1))).toEqual(before);
  await expect(field(page, 1)).toBeFocused();
});

test('A correction whose line is gone is read over the files with its code, goes on, and leaves all the same', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 8), 'Compte');
  await corrects(page, line(page, 43), 'Compte-les.', 2);
  await commits(page, rig, table({ start: 10, total: 'sum(all, day)' }));
  await page.keyboard.press('Escape');
  await expect(adrift(page)).toHaveAccessibleName('Une correction sans sa ligne');
  await expect(adrift(page)).toContainText('src/rates.ts');
  await expect(adrift(page)).toContainText('ligne 8, changée depuis');
  await expect(adrift(page)).toContainText('Elle part quand même, avec son code.');
  const old = adrift(page).locator('[data-line]');
  await expect(old).toContainText('const total = sum(all);');
  await under(old, box(page, 1));
  await expect(adrift(page).locator('[data-part=remark]')).toHaveCount(1);
  expect(await bottom(adrift(page))).toBeLessThanOrEqual(await top(section(page).getByRole('list', { name: 'Fichiers changés' })));

  await puts(line(page, 47), 60);
  await expect(field(page, 1)).not.toBeInViewport();
  await leads(page, 1).click();
  await expect(field(page, 1)).toBeFocused();
  for (const part of [number(old), box(page, 1)]) await expect(part).toBeInViewport({ ratio: 1 });
  await page.keyboard.type(' le jour.');
  await expect(field(page, 1)).toHaveValue('Compte le jour.');
  await page.keyboard.press('Escape');
  await expect(old).toBeFocused();
  const { x, y, height } = await place(old);
  await page.mouse.move(x + 120, y + height / 2);
  await page.mouse.down();
  await page.mouse.move(x + 220, y + height / 2, { steps: 4 });
  await page.mouse.up();
  expect(await page.evaluate(() => String(getSelection()))).not.toBe('');
  await expect(field(page, 1)).not.toBeFocused();
  await old.click();
  await expect(field(page, 1)).not.toBeFocused();
  await old.click();
  await expect(field(page, 1)).toBeFocused();
  await page.keyboard.press('Control+Enter');
  await expect(gone(page)).toHaveCount(2);
  expect(has(rig)).toEqual([
    'Corrections sur la PR 241, au commit 3333333 :\n\n1. src/rates.ts:8 (au commit 1111111) `const total = sum(all);`\n   Compte le jour.\n\n2. src/rates.ts:47 `day1: rate(1),`\n   Compte-les.',
  ]);
  await expect(adrift(page)).toContainText('Envoyée à l’agent');
  await expect(adrift(page)).not.toContainText('quand même');
});

test('The next version says what became of each line that was corrected, and leads to it', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await unfolds(page, 'src/241.ts');
  await corrects(page, line(page, 8), 'Compte le jour.');
  await corrects(page, line(page, 43), 'Compte-les.\nTous.', 2);
  await corrects(page, line(page, 2, 'src/241.ts'), 'Enlève-le.', 3);
  await page.keyboard.press('Control+Enter');
  await expect(gone(page)).toHaveCount(3);
  await expect(handled(page)).toHaveCount(0);
  await commits(page, rig, table({ start: 10, total: 'sum(all, day)' }), changed('ci.yml'));
  await expect(gone(page)).toHaveCount(0);
  await expect(handled(page)).toHaveAccessibleName('Tes corrections, d’après leurs lignes');
  const rows = handled(page).getByRole('listitem');
  await expect(rows).toHaveText([/^Compte le jour\.\s*ligne 12, changée$/, /^Compte-les\.\s+Tous\.\s*ligne 47, inchangée$/, /^Enlève-le\.\s*ligne 2, disparue$/]);
  await expect(rows.nth(2).getByRole('button')).toHaveCount(0);

  const rates = section(page).locator('[data-row="src/rates.ts"] > details');
  await rates.locator('> summary').click();
  await expect(rates).not.toHaveAttribute('open');
  await rows.nth(1).getByRole('button', { name: 'ligne 47, inchangée, src/rates.ts' }).click();
  await expect(line(page, 47)).toBeFocused();
  await expect(number(line(page, 47))).toBeInViewport({ ratio: 1 });

  /** They are told until others leave, even once the app has started again. */
  await page.reload();
  await opens(page, 'Iris');
  await expect(rows).toHaveCount(3);
  await corrects(page, line(page, 47), 'Toujours pas.');
  await page.keyboard.press('Control+Enter');
  await expect(gone(page)).toHaveCount(1);
  await expect(handled(page)).toHaveCount(0);
});

test('Withdrawn from there, the last one leaves nothing over the files', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 8), 'Compte le jour.');
  await commits(page, rig, changed('ci.yml'));
  await page.keyboard.press('Escape');
  await expect(adrift(page)).toContainText('ligne 8, disparue depuis');
  await adrift(page).getByRole('button', { name: 'Retirer la correction 1' }).click();
  await expect(adrift(page)).toHaveCount(0);
  await expect(act(page, 'Envoyer à Iris')).toBeVisible();
});

test('A correction in a file that is not read yet is said, and goes under its line once it is', { tag: '@flow' }, async ({ page }) => {
  const pull = written();
  pull.first.files = [...many(22, 'rien'), table()];
  const next = () => section(page).getByRole('button', { name: 'Fichiers suivants' });
  await start(page, pull);
  await next().click();
  await unfolds(page, 'src/', 'src/rates.ts');
  await corrects(page, line(page, 43), 'Compte-les.');
  await page.reload();
  await opens(page, 'Iris');
  await expect(adrift(page)).toContainText('ligne 43, pas affichée ici');
  await expect(field(page, 1)).toHaveValue('Compte-les.');
  await next().click();
  await expect(adrift(page)).toHaveCount(0);
  await unfolds(page, 'src/', 'src/rates.ts');
  await under(line(page, 43), box(page, 1));
});

test('A correction is still there when its change is not: once its PR is merged, or when it cannot be read', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 43), 'Compte-les.');
  rig.pull.state.answer = () => ({ version: 1, state: 'failed' });
  await page.reload();
  await opens(page, 'Iris');
  await expect(section(page)).toContainText('La lecture de cette PR a échoué.');
  await expect(adrift(page)).toContainText('ligne 43, pas affichée ici');
  await expect(field(page, 1)).toHaveValue('Compte-les.');
  rig.pull.subjects[0].pr!.state = 'MERGED';
  await rig.refresh();
  await expect(section(page)).toContainText('Fusionnée');
  await expect(adrift(page)).toContainText('src/rates.ts');
  await act(page, 'Renvoyer 1 correction').click();
  await expect(adrift(page)).toHaveCount(0);
  expect(has(rig)).toEqual(['Correction sur la PR 241, au commit 1111111 :\n\n1. src/rates.ts:43 `day1: rate(1),`\n   Compte-les.']);
});

test('A sentence is there again, with its caret, after another agent and after a restart', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await corrects(page, line(page, 43), 'Compte tous.');
  for (const _ of ' tous.') await page.keyboard.press('ArrowLeft');
  await opens(page, 'Nora');
  await expect(section(page)).toContainText('PR 240');
  await expect(boxes(page)).toHaveCount(0);
  await opens(page, 'Iris');
  await expect(name(page)).toHaveText('Iris');
  await leads(page, 1).click();
  await page.keyboard.type('-les');
  await expect(field(page, 1)).toHaveValue('Compte-les tous.');
  await page.reload();
  await opens(page, 'Iris');
  await expect(field(page, 1)).toHaveValue('Compte-les tous.');
  await under(line(page, 43), box(page, 1));
  expect(has(rig)).toEqual([]);
});

/** What was just withdrawn, and the way back. */
const undo = (page: Page) => beside(page).locator('.undo > div');
const withdraws = (page: Page, n: number) => box(page, n).getByRole('button', { name: `Retirer la correction ${n}` }).click();

test('A correction that was withdrawn comes back with its words and its number, by its act or by the key', { tag: '@flow' }, async ({ page }) => {
  await two(page);
  await withdraws(page, 1);
  await expect(boxes(page)).toHaveCount(1);
  await expect(line(page, 43)).toBeFocused();
  await expect(undo(page)).toContainText('Correction 1 retirée');
  expect(await bottom(undo(page)), 'it covers no act of the foot').toBeLessThanOrEqual(await top(foot(page)));
  await undo(page).getByRole('button', { name: 'Annuler' }).click();
  await expect(undo(page)).toHaveCount(0);
  await expect(field(page, 1)).toBeFocused();
  await expect(field(page, 1)).toHaveValue('Compte-les.');
  await under(line(page, 43), box(page, 1));

  await withdraws(page, 1);
  await withdraws(page, 2);
  await expect(undo(page)).toHaveText(/^Correction 2 retirée/);
  await expect(boxes(page)).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(field(page, 2)).toBeFocused();
  await expect(field(page, 2)).toHaveValue('Garde le jour.\n\nEt la nuit.');
  await expect(undo(page)).toHaveCount(0);

  /** In a field the key takes back what one has typed there. */
  await corrects(page, line(page, 43), 'Compte.', 3);
  await withdraws(page, 2);
  await field(page, 3).click();
  await page.keyboard.press('ControlOrMeta+z');
  await expect(field(page, 3)).not.toHaveValue('Compte.');
  await expect(boxes(page)).toHaveCount(1);
});

test('The way back lasts as long as its line, which stops while one is on it', { tag: '@flow' }, async ({ page }) => {
  await two(page);
  const line = undo(page).locator('i');
  const is = () => line.evaluate((one) => one.getAnimations()[0].playState);
  await withdraws(page, 1);
  /** The line opens where the act was pressed: the pointer leaves it. */
  await page.mouse.move(0, 0);
  await expect.poll(is).toBe('running');
  await undo(page).hover();
  await expect.poll(is).toBe('paused');
  await page.mouse.move(0, 0);
  await expect.poll(is).toBe('running');
  await undo(page).getByRole('button').focus();
  await expect.poll(is).toBe('paused');
  await name(page).focus();
  await expect.poll(is).toBe('running');
  expect(await line.evaluate((one) => one.getAnimations()[0].effect!.getComputedTiming().endTime)).toBe(6000);
  await line.evaluate((one) => one.getAnimations()[0].finish());
  await expect(undo(page)).toHaveCount(0);
  await page.keyboard.press('Control+z');
  await expect(boxes(page)).toHaveCount(1);
  await expect(act(page, 'Renvoyer 1 correction')).toBeEnabled();

  /** A box where nothing was written leaves nothing to take back. */
  await section(page).locator('[data-line]').first().click();
  await page.keyboard.press('Escape');
  await expect(boxes(page)).toHaveCount(1);
  await expect(undo(page)).toHaveCount(0);
});

test('What is withdrawn fades where it stood, then what is under it closes the space', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 45), 'Compte-les.');
  const [card, was] = [await place(box(page, 1)), await top(line(page, 46))];
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  /** Each move waits at its first frame. */
  await page.evaluate(() => {
    const { animate } = Element.prototype;
    Element.prototype.animate = function (...given) {
      const move = animate.apply(this, given);
      move.pause();
      return move;
    };
  });
  await withdraws(page, 1);
  const picture = section(page).locator('[data-part=remark][inert]');
  expect(await place(picture)).toEqual(card);
  await expect(picture.locator('textarea')).toHaveValue('Compte-les.');
  expect(await top(line(page, 46))).toBeCloseTo(was, 0);
  await expect(line(page, 45)).toBeFocused();
  await page.evaluate(() => document.getAnimations().forEach((move) => move.effect?.getComputedTiming().endTime !== Infinity && move.finish()));
  await expect(picture).toHaveCount(0);
  await expect.poll(() => top(line(page, 46))).toBeCloseTo(await bottom(line(page, 45)), 0);
});

test('No key takes away the page of an agent whose corrections wait', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await corrects(page, line(page, 9), 'Garde le jour.');
  const title = name(page);
  await title.focus();
  await page.keyboard.press('ArrowDown');
  await expect(title).toHaveText('Iris');
  await box(page, 1).getByRole('button', { name: 'Retirer la correction 1' }).click();
  await title.focus();
  await page.keyboard.press('ArrowDown');
  await expect(title).not.toHaveText('Iris');
});

test('No key takes away the page of an agent while its corrections leave', { tag: '@flow' }, async ({ page }) => {
  const rig = await two(page);
  const held = rig.holdRequest('agent-message');
  await act(page, 'Renvoyer 2 corrections').click();
  await expect.poll(held.calls).toBe(1);
  await name(page).focus();
  await page.keyboard.press('ArrowDown');
  await expect(name(page)).toHaveText('Iris');
  held.pass();
});

test('A shown undo with nothing to undo takes no key', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await name(page).focus();
  const press = () =>
    page.evaluate(() => {
      const event = new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true });
      document.activeElement!.dispatchEvent(event);
      return event.defaultPrevented;
    });
  expect(await press(), 'nothing to undo leaves the key alone').toBe(false);
  await corrects(page, line(page, 43), 'Compte-les.');
  await withdraws(page, 1);
  await expect(undo(page)).toBeVisible();
  expect(await press(), 'an offered undo takes the key').toBe(true);
  await expect(boxes(page)).toHaveCount(1);
  await name(page).focus();
  expect(await press(), 'once taken back, the key is free again').toBe(false);
});
