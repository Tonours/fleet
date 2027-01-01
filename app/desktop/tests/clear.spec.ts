import { expect, test, type Page } from '@playwright/test';
import { journal, open, plus, seedMessages } from './rig';
import type { Reading } from '../src/desktop';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const turns = (page: Page) => page.locator('[data-part=message]');
const marker = (page: Page) =>
  page.evaluate(() => {
    const key = Object.keys(localStorage).find((name) => name.endsWith(':global:cleared'));
    return key ? localStorage.getItem(key) : null;
  });

/** The two ways to start again are in the « + » of the field. */
const choose = async (page: Page, name: string) => (await plus(page)).getByRole('menuitem', { name }).click();

/** Snapshots that move forward, so an open conversation is read again. */
function clock(fresh = false) {
  let tick = 0;
  return (b: Reading) => {
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
    b.needsYou.questions.items = [];
    b.desktop.chiefFresh = fresh;
  };
}

test('clearing hides the chief chat on this device and the history comes back', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  const calls = journal(rig.chat);
  seedMessages(rig.chat, 3);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(3);
  // This daemon cannot start a new conversation: the menu does not promise one.
  const tools = await plus(page);
  await expect(tools.getByRole('menuitem')).toHaveText(['Joindre un fichier', 'Ce qu’il fait pour toi', 'Effacer l’affichage']);
  await tools.getByRole('menuitem', { name: 'Effacer l’affichage' }).click();
  await expect(turns(page)).toHaveCount(0);
  await expect(page.getByText('Historique masqué sur ce poste.')).toBeVisible();
  expect(await marker(page)).toBe('3');

  seedMessages(rig.chat, 4);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(1);
  await expect(turns(page)).toContainText('Tour 3');

  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(turns(page)).toHaveCount(4);
  await expect(page.getByText('Historique masqué sur ce poste.')).toHaveCount(0);
  expect(await marker(page)).toBeNull();

  await composer(page).fill('/clear');
  await composer(page).press('Enter');
  await expect(turns(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('');
  expect(await marker(page)).toBe('4');
  expect(calls.filter((q) => q.message?.message === '/clear')).toEqual([]);
  expect(calls.filter((q) => q.fresh)).toEqual([]);
});

test('after a clear, turns newer than the marker stay reachable through the pager', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 3);
  await rig.refresh();
  await choose(page, 'Effacer l’affichage');
  await expect(turns(page)).toHaveCount(0);

  seedMessages(rig.chat, 30);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(20);
  await page.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(turns(page)).toHaveCount(7);
  await expect(turns(page).first()).toContainText('Tour 3');
  await expect(page.getByRole('button', { name: 'Messages précédents' })).toHaveCount(0);
});

test('what another window hides of the history, or shows again, does so here', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 3);
  await rig.refresh();
  await choose(page, 'Effacer l’affichage');
  await page.reload();
  await expect(page.getByText('Historique masqué sur ce poste.')).toBeVisible();
  await expect(turns(page)).toHaveCount(0);
  for (const [mark, count] of [['1', 2], ['', 3]] as const) {
    await page.evaluate((mark) => {
      const key = Object.keys(localStorage).find((name) => name.endsWith(':global:cleared'))!;
      localStorage.setItem(key, mark);
    }, mark);
    await rig.refresh();
    await expect(turns(page)).toHaveCount(count);
  }
});

test('clearing still hides the chat when local storage refuses writes', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 2);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(2);
  await page.evaluate(() => {
    Storage.prototype.setItem = () => {
      throw new DOMException('full', 'QuotaExceededError');
    };
  });
  await choose(page, 'Effacer l’affichage');
  await expect(turns(page)).toHaveCount(0);
  await expect(page.getByText('Stockage local indisponible.', { exact: false })).toBeVisible();
  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(turns(page)).toHaveCount(2);
});

test('a new conversation says at the foot of the chat that it is on its way, and moves nothing', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  const rig = await open(page, clock(true), true, true, { now });
  seedMessages(rig.chat, 2);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(2);
  const foot = page.locator('[data-part=composer]');
  const places = () => foot.locator('textarea, button').evaluateAll((all) => all.map((el) => JSON.stringify(el.getBoundingClientRect())));
  const [before, says] = [await places(), await composer(page).getAttribute('placeholder')];
  const held = rig.holdRequest('fresh');
  await choose(page, 'Nouvelle conversation…');
  const yes = page.getByRole('alertdialog').getByRole('button', { name: 'Nouvelle conversation', exact: true });
  await expect(yes).toBeVisible();
  await page.clock.pauseAt(now + 60_000);
  await yes.click();
  // An answer that comes at once changes no word, and what it holds meanwhile does not blink.
  await expect(foot.getByRole('combobox')).toHaveCSS('transition-delay', /^0\.3s/);
  await page.clock.runFor(250);
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(composer(page)).toHaveAttribute('placeholder', says!);
  await expect(foot.locator('[data-part=turning]')).toHaveCount(0);
  await page.clock.runFor(100);
  const waits = foot.getByRole('button', { name: 'Nouvelle conversation…' });
  await expect(waits).toBeFocused();
  await expect(waits.locator('[data-part=turning]')).toBeVisible();
  await expect(composer(page)).toHaveAttribute('placeholder', 'Nouvelle conversation…');
  expect(await places()).toEqual(before);
  // Its menu waits too, whatever opens it.
  for (const press of [() => waits.click({ force: true }), () => page.keyboard.press('ArrowDown'), () => page.keyboard.press('ArrowUp')]) {
    await press();
    await page.clock.runFor(100);
    await expect(page.getByRole('menu')).toHaveCount(0);
  }
  await expect.poll(held.waiting).toBe(true);
  held.pass();
  await expect(turns(page)).toHaveCount(0);
  await expect(foot.locator('[data-part=turning]')).toHaveCount(0);
  await expect(composer(page)).toHaveAttribute('placeholder', says!);
  await expect(foot.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' })).toBeFocused();
});

test('what the field says of a new conversation is whole, however large its text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => addEventListener('DOMContentLoaded', () => (document.documentElement.style.fontSize = '32px')));
  const rig = await open(page, clock(true), true, true);
  await page.evaluate(() => document.fonts.ready);
  const size = () => composer(page).evaluate((el) => ({ height: el.clientHeight, cut: el.scrollHeight - el.clientHeight }));
  const held = rig.holdRequest('fresh');
  await choose(page, 'Nouvelle conversation…');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Nouvelle conversation', exact: true }).click();
  await expect(composer(page)).toHaveAttribute('placeholder', 'Nouvelle conversation…');
  const waits = await size();
  expect(waits.cut).toBe(0);
  held.pass();
  await expect(composer(page)).not.toHaveAttribute('placeholder', 'Nouvelle conversation…');
  const rests = await size();
  expect(rests.cut).toBe(0);
  expect(rests.height).toBeLessThan(waits.height);
});

test('a new conversation starts the chief without context after a confirmation', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(true), true, true);
  const calls = journal(rig.chat);
  seedMessages(rig.chat, 2);
  await rig.refresh();
  await expect(turns(page)).toHaveCount(2);

  await choose(page, 'Nouvelle conversation…');
  const dialog = page.getByRole('alertdialog', { name: 'Nouvelle conversation ?' });
  await expect(dialog).toContainText('fleet fresh');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  expect(calls.filter((q) => q.fresh)).toEqual([]);
  await expect(turns(page)).toHaveCount(2);

  await choose(page, 'Nouvelle conversation…');
  await dialog.getByRole('button', { name: 'Nouvelle conversation', exact: true }).click();
  await expect(turns(page)).toHaveCount(0);
  expect(calls.filter((q) => q.fresh)).toEqual([{ fresh: { epoch: 'demo', conversation: 'global' } }]);
  expect(rig.chat.state.fresh).toBe(2);
  expect(await marker(page)).toBe('2');

  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(turns(page)).toHaveCount(2);
});
