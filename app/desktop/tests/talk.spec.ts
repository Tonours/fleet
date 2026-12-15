import { expect, test, type Page } from '@playwright/test';
import { afterWorkspaceResize, journal, open, seedMessages } from './rig';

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

for (const change of ['pause', 'offline', 'clock', 'decision'] as const) {
  test(`Reading history stays anchored when a ${change} update grows the header`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 900, height: 640 });
    const now = Date.parse('2026-03-10T12:00:00Z');
    let changed = false;
    const rig = await open(page, (board) => {
      board.at = new Date(now + (changed ? 10000 : 0)).toISOString();
      board.paused = change === 'pause' && changed;
      if (change === 'decision' && !changed) board.needsYou.questions.items = [];
    }, true, true, { now });
    seedMessages(rig.chat, 20);
    await rig.refresh();
    const priority = page.locator('[data-part=priority]');
    const row = page.locator('[data-part=message]').nth(7);
    await expect(row).toBeAttached();
    if (change !== 'decision') await expect(page.getByRole('radio').first()).toBeVisible();
    const trigger = change === 'clock' ? 'time[datetime="2026-03-10T12:00:10.000Z"]' : '[data-tone=warning]';
    await page.addStyleTag({ content:
      `body:has([data-part=status] ${trigger}) [data-part=priority]::after { content: ""; display: block; height: 150px }`,
    });
    const height = change === 'decision' ? 0 : (await priority.boundingBox())!.height;
    await afterWorkspaceResize(page);
    await row.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    const y = (await row.boundingBox())!.y;
    changed = true;
    rig.state.offline = change === 'offline';
    await page.clock.fastForward(5000);
    if (change === 'decision') await expect(page.getByRole('radio').first()).toBeVisible();
    await expect.poll(async () => (await priority.boundingBox())?.height).toBeGreaterThan(height + 100);
    await page.clock.runFor(96);
    await afterWorkspaceResize(page);
    expect(Math.abs((await row.boundingBox())!.y - y)).toBeLessThan(2);
  });
}

test('A timezone change updates conversation dates on an otherwise identical poll', { tag: '@flow' }, async ({ page }) => {
  const session = await page.context().newCDPSession(page);
  await session.send('Emulation.setTimezoneOverride', { timezoneId: 'Europe/Paris' });
  await page.clock.install();
  const now = Date.parse('2026-08-03T10:00:00Z');
  const rig = await open(page, (board) => {
    board.at = new Date(now).toISOString();
    board.needsYou.questions.items = [];
  }, true, true, { now });
  seedMessages(rig.chat, 1);
  rig.chat.turns[0].sent = Date.parse('2026-03-10T23:30:00Z');
  await rig.refresh();
  const row = page.locator('[data-part=message]').first();
  await expect(row).toContainText('11/03/2026 00:30');
  await session.send('Emulation.setTimezoneOverride', { timezoneId: 'America/New_York' });
  await page.clock.fastForward(5000);
  await expect(row).toContainText('10/03/2026 19:30');
});

test('Growing live text follows the bottom until the reader scrolls up', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 15);
  const last = rig.chat.turns.at(-1)!;
  last.state = 'pending';
  last.live = { text: 'Début', steps: [] };
  await rig.refresh();
  const rows = page.locator('[data-part=message]');
  await expect(rows.last()).toContainText('Début');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  last.live.text += '\n\nSuite de la réponse.'.repeat(35);
  await rig.refresh();
  await expect(rows.last()).toContainText('Suite de la réponse.');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  const read = rows.nth(5);
  await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  const y = (await read.boundingBox())!.y;
  last.live.text += '\n\nEncore une ligne.';
  await rig.refresh();
  await expect(rows.last()).toContainText('Encore une ligne.');
  expect(Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
});
