import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages, talk } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const offset = (page: Page) => page.getByRole('main').evaluate((el) => el.scrollTop);
const fromEnd = (page: Page) =>
  page.getByRole('main').evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);

/** Snapshots that move forward, so an open conversation is read again. */
function clock() {
  let tick = 0;
  return (b: { at: string }) => {
    b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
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
      await page.keyboard.press('2');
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
      // The daemon keeps twenty turns in a page, so the oldest one has left above the reader.
      await expect(page.getByText('Messages précédents')).toBeAttached();
      await expect(turns).toHaveCount(20);
      expect(Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
      await expect(turns.last()).not.toBeInViewport();
      await expect(composer(page)).toBeInViewport({ ratio: 1 });
      // Nothing scrolls by under the composer.
      const bottom = await page.locator('[data-part=composer]').evaluate((el) => el.getBoundingClientRect());
      expect(Math.abs(bottom.bottom - height)).toBeLessThan(1.5);

      // Sending shows one's own message and its answer.
      await composer(page).fill('Ma question');
      await page.keyboard.press('Control+Enter');
      await expect(turns.last()).toContainText('Ma question');
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    },
  );

test('a reader at the end follows a new answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 12);
  await page.keyboard.press('2');
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(12);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  seedMessages(rig.chat, 13);
  await rig.refresh();
  await expect(turns).toHaveCount(13);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

test('a panel opened above the messages is never scrolled away', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 3);
  await page.keyboard.press('2');
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(3);
  const box = page.getByRole('region', { name: 'Missions Linear' });
  await page.getByRole('main').evaluate((el) => (el.scrollTop = 0));
  await box.getByText('Confier ou retrouver une mission').click();
  await box.getByText('Partir d’une idée').click();
  await box.getByLabel('Titre').fill('Une idée');
  const before = await offset(page);
  seedMessages(rig.chat, 4);
  await rig.refresh();
  await expect(turns).toHaveCount(4);
  expect(await offset(page)).toBe(before);
  await expect(page.locator('[data-part=composer]')).toHaveCSS('position', 'static');

  // A mission conversation has its own subject. The panel waits with what was typed.
  await page.locator('[data-part=missions]').getByRole('button', { name: 'Navigation', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Contexte de la mission' })).toBeVisible();
  await expect(box).toBeHidden();
  await page.getByText('Conversation générale', { exact: true }).click();
  await expect(box.getByLabel('Titre')).toHaveValue('Une idée');
});

test('each space has one title', { tag: '@component' }, async ({ page }) => {
  await open(page, undefined, true, true);
  for (const key of ['1', '2', '3', '4', 'p']) {
    await page.keyboard.press(key);
    await expect(page.locator('h1:visible'), key).toHaveCount(1);
  }
});

test('a mission stands in one list only', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.keyboard.press('2');
  const missions = page.locator('[data-part=missions]');
  await missions.getByRole('button', { name: 'MCP', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'MCP' })).toBeVisible();
  await page.getByText('Conversation générale', { exact: true }).click();
  await expect(missions.getByRole('heading', { name: 'Autres missions' })).toBeVisible();
  await expect(missions.getByRole('button', { name: 'MCP', exact: true })).toHaveCount(0);
  await expect(missions.getByRole('button', { name: 'Navigation', exact: true })).toBeVisible();
  await page.getByText('Historique des missions').click();
  await expect(talk(page).getByRole('button', { name: 'MCP', exact: true })).toHaveCount(1);
});

test('the way back shows only after a detour', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const back = page.getByRole('button', { name: /^← Retour/ });
  await page.getByRole('navigation').getByRole('button', { name: 'Avec Fleet' }).click();
  await expect(composer(page)).toBeVisible();
  await expect(back).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Fil');
  await page.locator('[data-part=priority] [data-action=discuss]').click();
  await expect(back).toHaveText('← Retour au Fil');
});

test('T24 · stopping a watch asks first', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  rig.chat.watches.push({ ...watch });
  const calls = journal(rig.chat);
  const stops = () => calls.filter((q) => q.watch).map((q) => q.watch!.change);
  await page.keyboard.press('2');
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
  await expect(page.getByText('Aucun suivi en cours.')).toBeVisible();
  expect(stops()).toEqual([{ kind: 'stop', conversation: 'thread:t1' }]);
});

test('a lost mission and a failed one are told apart', { tag: '@component' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  rig.chat.watches.push(
    { ...watch, state: 'missing' },
    { ...watch, conversation: 'thread:t2', label: 'Zendesk', state: 'failed' },
  );
  await page.keyboard.press('2');
  const tracking = page.locator('[data-part=tracking]');
  await expect(tracking.locator('summary')).toContainText('Suivi à vérifier');
  await tracking.locator('summary').click();
  const rows = tracking.getByRole('article');
  await expect(rows.nth(0)).toContainText('Suivi à vérifier · Mission introuvable dans Fleet');
  await expect(rows.nth(1)).toContainText('Suivi à vérifier · Mission en échec');

  // The silence applies to all of them, so a rule sets it apart.
  const silence = tracking.locator('[data-part=silence]');
  await expect(silence.getByRole('checkbox', { name: /Silence coordonné/ })).toBeVisible();
  await expect(silence).toHaveCSS('border-top-width', '1px');
});

test('a deadline is read back with its timezone', { tag: '@component' }, async ({ browser }) => {
  const context = await browser.newContext({ timezoneId: 'Europe/Paris', locale: 'fr-FR' });
  const page = await context.newPage();
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  await page.keyboard.press('2');
  await page.locator('[data-part=missions]').getByRole('button', { name: 'MCP', exact: true }).click();
  await page.getByText('Suivre cette mission').click();
  await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).check();
  const echo = page.locator('[data-part=deadline]');
  await expect(echo).toHaveText('');
  await page.getByLabel('Échéance locale').fill('2036-08-26T14:10');
  await expect(echo).toHaveText('26/08/2036 14:10 · Europe/Paris (UTC+02:00)');
  await page.getByLabel('Source de l’échéance').fill('Ticket');
  await page.getByLabel('Action utile en cas de blocage').fill('Choisir');
  await page.getByText('Activer le suivi').click();
  await expect(page.getByText('Arrêter le suivi')).toBeVisible();
  const [start] = calls.filter((q) => q.watch).map((q) => q.watch!.change);
  expect(start).toMatchObject({ deadline: Date.parse('2036-08-26T12:10:00Z') });
  await context.close();
});

test(
  'G8 · the space ties its entries and keeps an empty composer short',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, undefined, true, true);
    await page.keyboard.press('2');
    await expect(composer(page)).toBeEditable();
    const space = talk(page);
    const top = async (text: string) =>
      (await space.locator('summary').filter({ hasText: text }).boundingBox())!.y;
    const pitch = (await top('Historique des missions')) - (await top('Ce que je suis pour toi'));
    expect(Math.abs(pitch - 40)).toBeLessThanOrEqual(1);

    // The missions read as buttons, and no rule stands around the panel above them.
    const panel = space.getByRole('region', { name: 'Missions Linear' });
    await expect(panel).toHaveCSS('border-top-width', '0px');
    await expect(panel).toHaveCSS('border-bottom-width', '0px');
    const paint = (token: string) =>
      page.evaluate((token) => {
        const probe = document.body.appendChild(document.createElement('i'));
        probe.style.color = `var(--${token})`;
        const { color } = getComputedStyle(probe);
        probe.remove();
        return color;
      }, token);
    const mission = space.locator('[data-part=missions]').getByRole('button').first();
    await expect(mission).toHaveCSS('background-color', await paint('secondary'));
    await mission.hover();
    await expect(mission).toHaveCSS('background-color', await paint('surface-strong'));
    const title = space.locator('[data-part=missions] h2');
    expect((await mission.boundingBox())!.x).toBeCloseTo((await title.boundingBox())!.x, 0);

    // Two lines to write on, then as many as the person draws.
    const lines = () =>
      composer(page).evaluate((el) => el.clientHeight / parseFloat(getComputedStyle(el).lineHeight));
    expect(Math.round(await lines())).toBe(2);
    await expect(composer(page)).toHaveCSS('resize', 'vertical');
    const corner = (await composer(page).boundingBox())!;
    await page.mouse.move(corner.x + corner.width - 3, corner.y + corner.height - 3);
    await page.mouse.down();
    await page.mouse.move(corner.x + corner.width - 3, corner.y + corner.height + 60, { steps: 4 });
    await page.mouse.up();
    await expect.poll(lines).toBeGreaterThan(3);
  },
);
