import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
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

for (const [how, take] of [
  ['a key', async (page: Page) => {
    await active(page).waitFor();
    await page.keyboard.press('Tab');
  }],
  ['a press', (page: Page) => list(page).getByRole('option').first().click()],
] as const)
  test(`A name completed by ${how} is undone as if it was typed, then all that came before it`, { tag: '@flow' }, async ({ page }) => {
    await start(page);
    const plays = async (keys: string, value: string) => {
      await page.keyboard.press(keys);
      await expect(composer(page)).toHaveValue(value);
    };
    await composer(page).pressSequentially('voir  ce soir');
    for (let i = 0; i < ' ce soir'.length; i++) await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('/pla');
    await take(page);
    await expect(composer(page)).toHaveValue('voir /plan-implement ce soir');
    await plays('ControlOrMeta+z', 'voir /pla ce soir');
    await plays('ControlOrMeta+Shift+z', 'voir /plan-implement ce soir');
    await plays('x', 'voir /plan-implement xce soir');
    await plays('ControlOrMeta+z', 'voir /plan-implement ce soir');
    await plays('ControlOrMeta+z', 'voir /pla ce soir');
    await plays('n', 'voir /plan ce soir');
    await expect(async () => {
      await page.keyboard.press('ControlOrMeta+z');
      await expect(composer(page)).toHaveValue('', { timeout: 100 });
    }).toPass();
  });

test('Undo and redo lead back to each name that was completed', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await composer(page).pressSequentially('/pla et /pla');
  for (let i = 0; i < ' et /pla'.length; i++) await page.keyboard.press('ArrowLeft');
  await active(page).waitFor();
  await page.keyboard.press('Tab');
  await expect(composer(page)).toHaveValue('/plan-implement et /pla');
  for (let i = 0; i < 'et /pla'.length; i++) await page.keyboard.press('ArrowRight');
  await active(page).waitFor();
  await page.keyboard.press('Tab');
  await expect(composer(page)).toHaveValue('/plan-implement et /plan-implement ');
  for (const keys of ['ControlOrMeta+z', 'ControlOrMeta+z', 'ControlOrMeta+Shift+z', 'x']) await page.keyboard.press(keys);
  await expect(composer(page)).toHaveValue('/plan-implement xet /pla');
});

test('An undo that leads to the words of before a completion by another way leaves the caret where it was', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await composer(page).pressSequentially('/pla');
  for (const keys of ['Tab', 'ControlOrMeta+z', 'ArrowLeft', 'ArrowLeft', 'ArrowLeft', 'x', 'ControlOrMeta+z', 'y']) await page.keyboard.press(keys);
  await expect(composer(page)).toHaveValue('/ypla');
});

test('A name that goes to the next line of a full field stays in sight', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const field = composer(page);
  const height = () => field.evaluate((el) => el.scrollHeight);
  let text = 'Une ligne\n'.repeat(20);
  await field.fill(text + '/plan-implement');
  const high = await height();
  while ((await height()) === high) await field.fill((text += 'mot ') + '/plan-implement');
  await field.fill(text);
  await page.keyboard.type('/pla');
  await active(page).waitFor();
  await page.keyboard.press('Tab');
  await expect(field).toHaveValue(text + '/plan-implement ');
  await expect.poll(() => field.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBe(0);
});

test('A name taken while a keyboard composes it is whole, and so is the next word', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await composer(page).pressSequentially('voir /');
  const keyboard = await page.context().newCDPSession(page);
  const composes = (text: string) =>
    keyboard.send('Input.imeSetComposition', { text, selectionStart: text.length, selectionEnd: text.length });
  await composes('pla');
  await list(page).getByRole('option').first().click();
  await expect(composer(page)).toHaveValue('voir /plan-implement ');
  await composes('pui');
  await keyboard.send('Input.insertText', { text: 'puis' });
  await expect(composer(page)).toHaveValue('voir /plan-implement puis');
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

/** The daemon can be on another machine: a name typed at once would leave as it is. */
test('The first name of a field waits for no answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const held = rig.holdRequest('skills');
  await composer(page).pressSequentially('voir /pla');
  await page.keyboard.press('Tab');
  await expect(composer(page)).toHaveValue('voir /plan-implement ');
  await expect.poll(held.calls, 'read again at each name').toBe(1);
});

test('Names that never come leave Enter to the text, and late ones never hide those read since', { tag: '@flow' }, async ({ page }) => {
  let able = false;
  const rig = await open(page, (board) => { board.desktop.skills = able; }, true, true);
  const calls = journal(rig.chat);
  const opening = rig.holdRequest('skills');
  able = true;
  await rig.refresh();
  await expect.poll(opening.waiting).toBe(true);
  await composer(page).pressSequentially('/pla');
  await page.keyboard.press('Enter');
  await expect.poll(() => calls.flatMap((c) => c.message?.message ?? [])).toEqual(['/pla']);

  const since = rig.holdRequest('skills');
  await composer(page).pressSequentially('puis /pla');
  await expect.poll(since.waiting).toBe(true);
  since.pass();
  await expect(active(page)).toContainText('/plan-implement');
  opening.release({ version: 1, skills: { claude: [] } });
  await composer(page).pressSequentially('n-');
  await page.keyboard.press('Tab');
  await expect(composer(page)).toHaveValue('puis /plan-implement ');
});

test('What a daemon said late, before another took its place, hides none of the names of that one', { tag: '@flow' }, async ({ page }) => {
  let able = false;
  const rig = await open(page, (board) => { board.desktop.skills = able; }, true, true);
  const late = rig.holdRequest('skills');
  able = true;
  await rig.refresh();
  await expect.poll(late.waiting).toBe(true);
  able = false;
  await rig.refresh();
  const since = rig.holdRequest('skills');
  able = true;
  await rig.refresh();
  await expect.poll(since.waiting).toBe(true);
  late.release({ version: 1, skills: { claude: [] } });
  since.pass();
  rig.holdRequest('skills');
  await composer(page).pressSequentially('/pla');
  await expect(active(page)).toContainText('/plan-implement');
});

test('An older daemon offers the commands alone, and is asked for nothing', { tag: '@component' }, async ({ page }) => {
  const rig = await start(page, false);
  await composer(page).pressSequentially('/');
  await expect(list(page).getByRole('option')).toHaveText([/^\/clear/, /^\/new/]);
  await composer(page).pressSequentially('pr');
  await expect(list(page)).toHaveCount(0);
  expect(rig.calls.filter((c) => c.skills)).toEqual([]);
});

test('The completion list stays inside the window and keeps its first option reachable when little room is left above the field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 150 });
  await start(page);
  await composer(page).pressSequentially('/');
  await expect(list(page)).toBeVisible();
  const [listBox, firstOption] = await Promise.all([
    list(page).boundingBox(),
    list(page).getByRole('option').first().boundingBox(),
  ]);
  expect(listBox!.y, 'completion list must not rise above the top of the window').toBeGreaterThanOrEqual(0);
  expect(firstOption!.y, 'first option must stay inside the viewport').toBeGreaterThanOrEqual(0);
});
