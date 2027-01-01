import { expect, test, type Page } from '@playwright/test';
import { addFile, holdFiles, journal, open, readFiles, seedMessages } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const stop = (page: Page) => page.getByRole('button', { name: /^(Arrêter la réponse|Arrêt…)$/ });
const last = (page: Page) => page.locator('[data-part=message]').last();

/** The Chief answers the last of two messages. */
async function answering(page: Page, able = true) {
  const rig = await open(page, (board) => { board.desktop.chiefStop = able; }, true, true);
  seedMessages(rig.chat, 2);
  const turn = rig.chat.turns[1];
  Object.assign(turn, { state: 'pending', reply: null, finished: null });
  const calls = journal(rig.chat);
  await rig.refresh();
  await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
  return { ...rig, turn, stops: () => calls.flatMap((c) => (c.stop ? [c.stop.operation] : [])) };
}

test('A reply stops on demand and keeps what it had written', { tag: '@flow' }, async ({ page }) => {
  const rig = await answering(page);
  const steps = [{ id: 'topo', kind: 'tool' as const, title: '$ fleet topo', status: 'running' as const }];
  rig.turn.live = { steps, text: 'Login attend ta réponse' };
  await rig.refresh();
  await expect(last(page)).toContainText('Login attend ta réponse');
  await stop(page).click();
  await expect(last(page)).toContainText('Réponse arrêtée. Ce qui était déjà fait reste fait.');
  await expect(last(page)).toContainText('Login attend ta réponse');
  await expect(stop(page)).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue('');
  expect(rig.stops()).toEqual([rig.turn.operation]);
});

test('A message stopped before any answer goes back to its field', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.desktop.chiefStop = true; }, true, true);
  rig.chat.state.answering = true;
  await composer(page).fill('Relance la CI de login');
  await composer(page).press('Enter');
  await expect(stop(page)).toBeVisible();
  await composer(page).dispatchEvent('keydown', { key: '.', ctrlKey: true, keyCode: 229 });
  await expect(stop(page), 'the key of an input method stops nothing').toBeEnabled();
  await page.keyboard.press('Control+.');
  await expect(last(page)).toContainText('Réponse arrêtée.');
  await expect(composer(page)).toHaveValue('Relance la CI de login');

  await composer(page).press('Enter');
  await expect(stop(page)).toBeVisible();
  await composer(page).fill('Autre chose');
  await stop(page).click();
  await expect(stop(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('Autre chose');
  expect(rig.chat.turns.map(({ state }) => state)).toEqual(['interrupted', 'interrupted']);
});

type Answering = Awaited<ReturnType<typeof answering>>;

/** Each act gives the keyboard to the field once it is over. It begins, then what it returns ends it. */
const ends: [string, (page: Page, rig: Answering) => Promise<() => Promise<unknown>>][] = [
  ['the reply stops', async (page, rig) => {
    const held = rig.holdRequest('stop');
    await page.keyboard.press('Control+.');
    await expect.poll(held.waiting).toBe(true);
    return async () => {
      held.pass();
      await expect(last(page)).toContainText('Réponse arrêtée.');
    };
  }],
  ['a file is read', async (page) => {
    await addFile(page, 'notes.txt');
    return async () => {
      await readFiles(page);
      await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    };
  }],
  ['a message with a file is in the queue', async (page, rig) => {
    await addFile(page, 'notes.txt');
    await readFiles(page);
    const held = rig.holdRequest('save_attachments');
    await composer(page).fill('Et ensuite ?');
    await composer(page).press('Enter');
    await expect.poll(held.waiting).toBe(true);
    return async () => {
      held.pass();
      await expect(page.locator('[data-part=composer] textarea')).toHaveValue('');
    };
  }],
];
for (const [what, begins] of ends)
  test(`The search keeps the keyboard as ${what}, and the field has it back after`, { tag: '@flow' }, async ({ page }) => {
    await holdFiles(page);
    const rig = await answering(page);
    await composer(page).focus();
    const over = await begins(page, rig);
    await page.keyboard.press('Control+k');
    const search = page.getByRole('searchbox');
    await expect(search).toBeFocused();
    await over();
    await expect(search).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(composer(page)).toBeFocused();
  });

for (const what of ['a draft of another window', 'a file for the next message'])
  test(`A stopped message does not come back over ${what}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, (board) => { board.desktop.chiefStop = true; }, true, true);
    rig.chat.state.answering = true;
    const words = 'Relance la CI de login';
    await composer(page).fill(words);
    const key = await page.evaluate((words) => Object.keys(localStorage).find((one) => localStorage.getItem(one) === words)!, words);
    const kept = () => page.evaluate((key) => localStorage.getItem(key), key);
    await composer(page).press('Enter');
    await expect(stop(page)).toBeVisible();
    await expect.poll(kept).toBeNull();
    const other = what.startsWith('a draft') ? 'Écrit ailleurs' : null;
    if (other) await page.evaluate(([key, other]) => localStorage.setItem(key, other), [key, other]);
    else {
      await page.locator('input[type=file]').first().setInputFiles({ name: 'note.txt', mimeType: 'text/plain', buffer: Buffer.from('note') });
      await expect(page.getByText('note.txt')).toBeVisible();
    }
    await stop(page).click();
    await expect(last(page)).toContainText('Réponse arrêtée.');
    await expect(stop(page)).toHaveCount(0);
    await expect(composer(page)).toHaveValue('');
    expect(await kept()).toBe(other);
  });

test('A message in the queue leaves once the owner stops the reply before it', { tag: '@flow' }, async ({ page }) => {
  const rig = await answering(page);
  await composer(page).fill('Fais plutôt la CI');
  await composer(page).press('Enter');
  await expect(page.getByRole('region', { name: 'Messages en file' })).toContainText('partira ensuite');
  await stop(page).click();
  await expect(page.getByRole('region', { name: 'Messages en file' })).toHaveCount(0);
  await expect.poll(() => rig.chat.turns.at(-1)?.message).toBe('Fais plutôt la CI');
});

test('A stop that Fleet does not confirm can be asked again', { tag: '@component' }, async ({ page }) => {
  const rig = await answering(page);
  const held = rig.holdRequest('stop');
  await stop(page).click();
  await expect.poll(held.waiting).toBe(true);
  await expect(stop(page)).toBeDisabled();
  held.release('timeout');
  await expect(page.getByText('Arrêt non confirmé. Réessaie.')).toBeVisible();
  await stop(page).click();
  await expect(last(page)).toContainText('Réponse arrêtée.');
});

test('A daemon that cannot stop a reply shows no button for it', { tag: '@component' }, async ({ page }) => {
  const rig = await answering(page, false);
  await expect(stop(page)).toHaveCount(0);
  await page.keyboard.press('Control+.');
  expect(rig.stops()).toEqual([]);
});
