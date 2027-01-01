import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';
import type { Turn } from '../src/dialogue';

const last = (page: Page) => page.locator('[data-part=message]').last();
const pending = (text: string): Partial<Turn> => ({ state: 'pending', reply: null, finished: null, live: { steps: [], text } });
const answered = (reply: string): Partial<Turn> => ({ state: 'answered', reply, finished: Date.now(), live: null });

/** The Chief writes the last of three messages. Unless `board`, no reading of the board brings the page any more. */
async function writing(page: Page, board = false) {
  let calls: ReturnType<typeof journal> = [];
  const rig = await open(page, (board) => { board.desktop.chiefStop = true; }, true, true, {
    prepare(chat) {
      seedMessages(chat, 3);
      Object.assign(chat.turns[2], pending('Premier mot'));
      calls = journal(chat);
    },
  });
  await expect(last(page)).toContainText('Premier mot');
  if (!board) rig.holdRequest('snapshot');
  const change = (turn: Partial<Turn>) => void Object.assign(rig.chat.turns.at(-1)!, turn);
  /** What was read since, the last one at the end. */
  const read = (from = 0) =>
    calls.slice(from).flatMap((q) => (q.operation ? [q.operation.operation] : q.conversation ? ['page'] : []));
  return { ...rig, calls, change, read };
}

test('an answer being written reads its own turn, not the whole page', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page, true);
  const from = rig.calls.length;
  for (const text of ['Deuxième mot', 'Troisième mot', 'Quatrième mot', 'Cinquième mot']) {
    rig.change(pending(text));
    await expect(last(page)).toContainText(text);
  }
  const read = rig.read(from);
  expect(read.filter((what) => what === 'op2').length).toBeGreaterThanOrEqual(4);
  // The page still comes with each reading of the board, every 5 s.
  expect(read.filter((what) => what === 'page').length).toBeLessThanOrEqual(1);
  await expect(page.locator('[data-part=message]')).toHaveCount(3);
});

for (const [what, end, says] of [
  ['answered', answered('Tout est au vert.'), 'Tout est au vert.'],
  ['failed', { state: 'failed', finished: Date.now(), live: null }, 'Le Chief n’a pas pu répondre.'],
  ['stopped elsewhere', { state: 'interrupted', reply: 'Un début', finished: Date.now(), live: null }, 'Réponse arrêtée.'],
] as [string, Partial<Turn>, string][])
  test(`a turn ${what} between two reads shows how it ended, and its page is read again`, { tag: '@flow' }, async ({ page }) => {
    const rig = await writing(page);
    const from = rig.calls.length;
    rig.change(end);
    await expect(last(page)).toContainText(says);
    await expect.poll(() => rig.read(from).at(-1)).toBe('page');
    const over = rig.calls.length;
    await page.waitForTimeout(1000);
    expect(rig.read(over)).not.toContain('op2');
  });

test('the next turn starts as the last one ends, and is followed at once', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  rig.change(answered('Premier terminé.'));
  seedMessages(rig.chat, 4);
  rig.change(pending('Le second commence'));
  await expect(page.getByText('Premier terminé.')).toBeVisible();
  await expect(last(page)).toContainText('Le second commence', { timeout: 2000 });
  const from = rig.calls.length;
  rig.change(pending('Le second avance'));
  await expect(last(page)).toContainText('Le second avance', { timeout: 2000 });
  expect(rig.read(from)).toContain('op3');
});

test('the page that follows an end is lost: it is asked again without waiting for the board', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  const held = rig.holdRequest('conversation');
  rig.change(answered('Premier terminé.'));
  seedMessages(rig.chat, 4);
  rig.change(pending('Le second commence'));
  await expect(page.getByText('Premier terminé.')).toBeVisible();
  await expect.poll(held.waiting).toBe(true);
  held.release('offline');
  await expect(last(page)).toContainText('Le second commence', { timeout: 2000 });
  await expect(page.getByText(/Lecture à vérifier/)).toHaveCount(0);
});

test('a turn read before the owner stopped it never comes back over its end', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  const held = rig.holdRequest('operation');
  await expect.poll(held.waiting).toBe(true);
  // A read that starts once the turn is stopped cannot be that late.
  rig.holdRequest('operation');
  const late = structuredClone(rig.chat.turns.at(-1)!);
  await page.getByRole('button', { name: 'Arrêter la réponse' }).click();
  await expect(last(page)).toContainText('Réponse arrêtée.');
  held.release({ version: 1, turn: { ...late, ...pending('Trop tard') } });
  // Another read would hide it.
  rig.holdRequest('operation');
  await page.waitForTimeout(800);
  await expect(last(page)).toContainText('Réponse arrêtée.');
  await expect(page.getByText('Trop tard')).toHaveCount(0);
});

test('a read lost while the Chief writes is replaced by its page', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  const held = rig.holdRequest('operation');
  await expect.poll(held.waiting).toBe(true);
  const from = rig.calls.length;
  rig.change(pending('Après la coupure'));
  held.release('offline');
  await expect(last(page)).toContainText('Après la coupure', { timeout: 2000 });
  expect(rig.read(from)[0]).toBe('page');
  await expect(page.getByText(/Lecture à vérifier/)).toHaveCount(0);
});

test('while the link is down the page is asked again and again, and its alert leaves with the first answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  let down = 0;
  const handle = rig.chat.handle;
  rig.chat.handle = (q) => {
    if (!q.operation && !q.conversation) return handle(q);
    down++;
    return 'offline';
  };
  await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
  await expect.poll(() => down, { timeout: 3000 }).toBeGreaterThan(4);
  rig.change(pending('De retour'));
  rig.chat.handle = handle;
  await expect(last(page)).toContainText('De retour', { timeout: 1500 });
  await expect(page.getByText(/Lecture à vérifier/)).toHaveCount(0);
});

test('a message that waits reads the turn it follows, and the page once this turn is over', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  await page.getByRole('textbox', { name: 'Message au Chief' }).fill('Fais la CI');
  await page.getByRole('textbox', { name: 'Message au Chief' }).press('Enter');
  await expect(page.getByRole('region', { name: 'Messages en file' })).toBeVisible();
  await expect.poll(() => rig.read().at(-1)).toBe('op2');
  await page.waitForTimeout(500);
  const from = rig.calls.length;
  await page.waitForTimeout(2500);
  expect(rig.read(from)).not.toContain('page');
  expect(rig.calls.some((q) => q.message)).toBe(false);
  rig.change(answered('Tout est au vert.'));
  await expect.poll(() => rig.chat.turns.at(-1)?.message).toBe('Fais la CI');
});

test('a message that waits stays when another turn came after the one it follows', { tag: '@flow' }, async ({ page }) => {
  const rig = await writing(page);
  await page.getByRole('textbox', { name: 'Message au Chief' }).fill('Fais la CI');
  await page.getByRole('textbox', { name: 'Message au Chief' }).press('Enter');
  const queue = page.getByRole('region', { name: 'Messages en file' });
  await expect(queue).toBeVisible();
  await page.waitForTimeout(500);
  rig.change(answered('Tout est au vert.'));
  seedMessages(rig.chat, 4);
  await expect(queue).toContainText('La conversation a changé');
  expect(rig.chat.turns.some((turn) => turn.message === 'Fais la CI')).toBe(false);
});
