import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const list = (page: Page) => page.getByRole('listbox', { name: 'Commandes et skills' });
const active = (page: Page) => list(page).getByRole('option', { selected: true });

async function start(page: Page, able = true) {
  const rig = await open(page, (board) => { board.desktop.skills = able; board.desktop.chiefFresh = true; }, true, true);
  seedMessages(rig.chat, 2);
  const calls = journal(rig.chat);
  await rig.refresh();
  return { ...rig, calls, sent: () => calls.flatMap((c) => (c.message ? [c.message.message] : [])) };
}

test('A slash offers the commands of the window and the skills, and a key takes one', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await composer(page).pressSequentially('/');
  await expect(list(page).getByRole('group')).toHaveCount(2);
  await expect(list(page).getByRole('option')).toHaveText([/^\/clear/, /^\/new/, /^\/plan-implement/, /^\/pr/, /^\/pr-council-review/]);
  await expect(composer(page)).toHaveAttribute('aria-activedescendant', (await active(page).getAttribute('id'))!);

  await composer(page).pressSequentially('p');
  await expect(active(page)).toContainText('/plan-implement');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(active(page)).toContainText('/pr-council-review');
  await page.keyboard.press('Enter');
  await expect(composer(page)).toHaveValue('/pr-council-review ');
  await expect(list(page)).toHaveCount(0);
  await composer(page).pressSequentially('sur #12 puis /plan');
  await page.keyboard.press('Tab');
  await expect(composer(page)).toHaveValue('/pr-council-review sur #12 puis /plan-implement ');
  await expect(composer(page)).toBeFocused();
  expect(rig.sent()).toEqual([]);
  await page.keyboard.press('Enter');
  await expect.poll(rig.sent).toEqual(['/pr-council-review sur #12 puis /plan-implement ']);
});

test('A command acts at once and leaves the field empty', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await composer(page).pressSequentially('/cl');
  await composer(page).dispatchEvent('keydown', { key: 'Enter', keyCode: 229 });
  await expect(composer(page), 'the key of an input method takes nothing').toHaveValue('/cl');
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=message]')).toHaveCount(0);
  await expect(composer(page)).toHaveValue('');
  await composer(page).pressSequentially('/new');
  await list(page).getByRole('option').click();
  await expect(page.getByRole('alertdialog', { name: 'Nouvelle conversation ?' })).toBeVisible();
  expect(rig.sent()).toEqual([]);
});

test('What is written before the question of a command is drawn sends nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await composer(page).pressSequentially('/new');
  await expect(list(page)).toBeVisible();
  /** A busy window is long to draw. */
  await page.evaluate(() => void (window.requestAnimationFrame = () => 0));
  await page.keyboard.press('Enter');
  await page.keyboard.type('Suite');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('alertdialog', { name: 'Nouvelle conversation ?' })).toBeVisible();
  await page.waitForTimeout(300);
  expect(rig.sent()).toEqual([]);
});

test('A whole name leaves with Enter, and Escape closes the list alone', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await composer(page).pressSequentially('/pr');
  await expect(list(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(list(page)).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await composer(page).pressSequentially('-');
  await expect(list(page), 'it stays closed for this name').toHaveCount(0);
  await composer(page).fill('');
  await composer(page).pressSequentially('/pr');
  await expect(list(page)).toBeVisible();
  await page.keyboard.press('Enter');
  await expect.poll(rig.sent).toEqual(['/pr']);
  await composer(page).pressSequentially('un chemin /Users/pr');
  await expect(list(page)).toHaveCount(0);
});

test('An older daemon offers the commands alone, and is asked for nothing', { tag: '@component' }, async ({ page }) => {
  const rig = await start(page, false);
  await composer(page).pressSequentially('/');
  await expect(list(page).getByRole('option')).toHaveText([/^\/clear/, /^\/new/]);
  await composer(page).pressSequentially('pr');
  await expect(list(page)).toHaveCount(0);
  expect(rig.calls.filter((c) => c.skills)).toEqual([]);
});
