import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const fromEnd = (page: Page) =>
  page.getByRole('main').evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);

/** Snapshots that move forward, so an open conversation is read again. */
function clock() {
  let tick = 0;
  return (b: { at: string; needsYou: { questions: { items: unknown[] } } }) => {
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
    b.needsYou.questions.items = [];
  };
}

const watch = {
  conversation: 'thread:t1',
  thread: 't1',
  label: 'Navigation',
  deadline: Date.parse('2036-08-26T12:10:00Z'),
  source: 'Ticket NAV-7',
  action: 'Choisir',
  checked: Date.parse('2026-01-02T10:00:00Z'),
  success: Date.parse('2026-01-02T09:00:00Z'),
  state: 'active' as const,
  alert: null,
};

for (const [width, height] of [
  [900, 720],
  [360, 640],
] as const)
  test(
    `a long conversation scrolls with the page and keeps its composer, ${width} px`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.setViewportSize({ width, height });
      const rig = await open(page, clock(), true, true);
      seedMessages(rig.chat, 20);
      await rig.refresh();
      const turns = page.locator('[data-part=message]');
      await expect(turns).toHaveCount(20);

      // The last answer shows first, right above the composer.
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
      await expect(turns.last()).toBeInViewport();
      await expect(composer(page)).toBeInViewport({ ratio: 1 });
      const inner = await page.getByRole('main').evaluate((main) =>
        [...main.querySelectorAll('*')]
          .filter((el) => el.tagName !== 'TEXTAREA' && el.scrollHeight > el.clientHeight + 1)
          .filter((el) => ['auto', 'scroll'].includes(getComputedStyle(el).overflowY))
          .map((el) => el.outerHTML.slice(0, 80)),
      );
      expect(inner).toEqual([]);

      // A reader who scrolled up stays there, with the composer still in reach.
      const read = turns.filter({ hasText: /Tour 8$|Tour 8\D/ }).first();
      await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
      const y = (await read.boundingBox())!.y;
      rig.chat.handle({
        message: {
          epoch: 'test',
          conversation: 'global',
          operation: 'late',
          previous: 20,
          message: 'Un tour venu d’ailleurs',
        },
      });
      await rig.refresh();
      await expect(turns.last()).toContainText('Un tour venu d’ailleurs');
      await expect(page.getByText('Messages précédents')).toBeAttached();
      await expect(turns).toHaveCount(20);
      expect(Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
      await expect(turns.last()).not.toBeInViewport();
      await expect(composer(page)).toBeInViewport({ ratio: 1 });
      const bottom = await page.locator('[data-part=composer]').evaluate((el) => el.getBoundingClientRect().bottom);
      const mainBottom = await page.getByRole('main').evaluate((el) => el.getBoundingClientRect().bottom);
      expect(Math.abs(bottom - mainBottom)).toBeLessThan(1.5);
      if (width === 900) {
        const status = await page.locator('[data-part=status]').boundingBox();
        expect(Math.abs(bottom - status!.y)).toBeLessThan(1.5);
        expect(Math.abs(status!.y + status!.height - height)).toBeLessThan(1.5);
      } else {
        expect(Math.abs(bottom - height)).toBeLessThan(1.5);
      }

      // Enter sends directly; Shift+Enter adds a newline.
      await composer(page).fill('Première ligne');
      await composer(page).press('Shift+Enter');
      await page.keyboard.type('Deuxième ligne');
      await expect(composer(page)).toHaveValue('Première ligne\nDeuxième ligne');
      await composer(page).press('Enter');
      await expect(turns.last()).toContainText('Première ligne\nDeuxième ligne');
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    },
  );

test('a reader at the end follows a new answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 12);
  await rig.refresh();
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(12);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  seedMessages(rig.chat, 13);
  await rig.refresh();
  await expect(turns).toHaveCount(13);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

test('each space has one title', { tag: '@component' }, async ({ page }) => {
  await open(page, undefined, true, true);
  for (const key of ['1', 'p', '2', '4']) {
    await page.getByRole('main').focus();
    await page.keyboard.press(key);
    await expect(page.locator('h1:visible'), key).toHaveCount(1);
  }
});

test('T24 · stopping a watch asks first', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  rig.chat.watches.push({ ...watch });
  const calls = journal(rig.chat);
  const stops = () => calls.filter((q) => q.watch).map((q) => q.watch!.change);
  await rig.refresh();
  await page.getByText('Ce que je suis pour toi').click();
  const trigger = page.getByRole('button', { name: 'Arrêter le suivi' });
  const dialog = page.getByRole('alertdialog', { name: 'Arrêter le suivi de « Navigation » ?' });
  for (const leave of ['Annuler', 'Escape']) {
    await trigger.click();
    await expect(dialog).toContainText('Fleet ne vérifiera plus la fin de cette mission');
    await expect(dialog).toContainText('Son échéance et son alerte sont aussi abandonnées.');
    await expect(dialog).toContainText('La mission continue.');
    await expect(dialog.getByRole('button', { name: 'Annuler' })).toBeFocused();
    if (leave === 'Escape') await page.keyboard.press(leave);
    else await dialog.getByRole('button', { name: leave }).click();
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
    expect(stops()).toEqual([]);
  }
  await trigger.click();
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).dblclick();
  expect(stops()).toEqual([{ kind: 'stop', conversation: 'thread:t1' }]);
});

test('a lost mission and a failed one are told apart', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  rig.chat.watches.push(
    { ...watch, state: 'missing' },
    { ...watch, conversation: 'thread:t2', label: 'Zendesk', state: 'failed' },
  );
  await rig.refresh();
  const tracking = page.locator('[data-part=tracking]');
  await expect(tracking.locator('summary')).toContainText('Suivi à vérifier');
  await tracking.locator('summary').click();
  const rows = tracking.getByRole('article');
  await expect(rows.nth(0)).toContainText('Suivi à vérifier · Mission introuvable dans Fleet');
  await expect(rows.nth(1)).toContainText('Suivi à vérifier · Mission en échec');

  const silence = tracking.locator('[data-part=silence]');
  await expect(silence.getByRole('checkbox', { name: /Silence coordonné/ })).toBeVisible();
  await expect(silence).toHaveCSS('border-top-width', '1px');
});
