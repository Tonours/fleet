import { expect, test, type Page } from '@playwright/test';
import { appWindow, choose, focusMark, menu, open, reviewChoices, source, stopped, talk, tool } from './rig';

const here = (page: Page) => page.getByRole('navigation', { name: 'Espaces' }).locator('[aria-current=page]');
const help = (page: Page) => page.getByRole('dialog', { name: 'Raccourcis' });
const letters = (page: Page) => help(page).getByRole('checkbox', { name: /Raccourcis à une touche/ });
const card = (page: Page) => page.locator('[data-part=ask-decision]');

test('2.1.4 · single-key shortcuts turn off, and stay off', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.keyboard.press('?');
  await expect(letters(page)).toBeChecked();
  await letters(page).uncheck();
  await page.keyboard.press('Escape');
  await expect(help(page)).toHaveCount(0);

  const silent = async () => {
    await page.getByRole('main').focus();
    for (const key of ['p', '2', '4', 'j', 'k', '/', 'h', '?']) {
      await page.keyboard.press(key);
      await expect(here(page)).toContainText('Fleet');
      await expect(page.getByRole('main')).toBeFocused();
      await expect(help(page)).toHaveCount(0);
    }
  };
  await silent();
  // A hint for a key that does nothing would lie.
  await expect(page.locator('[data-part=shortcut-hint]')).toHaveCount(0);
  await expect(page.locator('[aria-keyshortcuts="P"], [aria-keyshortcuts="1"]')).toHaveCount(0);
  await expect((await menu(page)).locator('kbd, [aria-keyshortcuts]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  /** As it leaves, a frame later, the menu gives the focus back to its button, wherever the focus is by then. */
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  await page.keyboard.press('Control+k');
  const palette = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(palette.getByRole('option').first()).toBeVisible();
  await expect(palette.locator('[role=option] kbd')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(palette).toHaveCount(0);
  await expect(source(page)).toBeFocused();

  // The keys of a decision stay on its answers, and only there.
  await card(page).getByRole('heading').first().focus();
  await page.keyboard.press('2');
  await expect(card(page).getByRole('radio', { checked: true })).toHaveCount(0);
  await card(page).getByRole('radio').first().focus();
  await page.keyboard.press('2');
  await expect(card(page).getByRole('radio').nth(1)).toBeChecked();

  await page.reload();
  await expect(card(page)).toBeVisible();
  await silent();

  await page.keyboard.press('Control+k');
  await expect(palette).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(palette).toHaveCount(0);
  await tool(page, /^Raccourcis/);
  await letters(page).check();
  await page.keyboard.press('Escape');
  await expect(help(page)).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
});

test('2.1.4 · without storage the shortcuts and the read-only view still work', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(window, 'localStorage', {
      get() {
        throw new DOMException('denied', 'SecurityError');
      },
    });
  });
  await open(page);
  await expect(here(page)).toBeVisible();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await page.keyboard.press('?');
  await letters(page).uncheck();
  await page.keyboard.press('Escape');
  await expect(help(page)).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('2');
  await expect(here(page)).toContainText('Mes PR');
});

test('2.1.4 · a full storage does not keep the shortcuts on', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (name: string, value: string) {
      if (name === 'fleet:single-keys') throw new DOMException('full', 'QuotaExceededError');
      write.call(this, name, value);
    };
  });
  await open(page, undefined, true, true);
  await page.keyboard.press('?');
  await letters(page).uncheck();
  await expect(letters(page)).not.toBeChecked();
  await page.keyboard.press('Escape');
  await expect(help(page)).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Fleet');
  await tool(page, /^Raccourcis/);
  await letters(page).check();
  await page.keyboard.press('Escape');
  await expect(help(page)).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
});

test('2.4.7 · every tab stop of the message form is drawn', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.focus();
  const seen: { type: string; width: number }[] = [];
  for (let i = 0; i < 6; i++) {
    seen.push(
      await page.evaluate(() => {
        const el = document.activeElement as HTMLElement;
        return { type: el.getAttribute('type') ?? el.tagName, width: el.getBoundingClientRect().width };
      }),
    );
    await page.keyboard.press('Shift+Tab');
  }
  expect(seen.map((stop) => stop.type)).not.toContain('file');
  for (const stop of seen) expect(stop.width, stop.type).toBeGreaterThan(1);
});

test('2.4.3 · sending from the button keeps the focus in the form', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill('Point rapide');
  await talk(page).getByRole('button', { name: 'Envoyer', exact: true }).focus();
  await page.keyboard.press('Enter');
  await expect(input).toHaveValue('', { timeout: 15_000 });
  await expect(input).toBeFocused();
});

test('2.4.3 · a refused answer returns the focus to its question', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true);
  const choices = await reviewChoices(page);
  const held = rig.holdRequest('answer');
  await choices.getByRole('button', { name: 'Envoyer les 3 réponses' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  held.release('rejected');
  await expect(card(page).getByText(/Envoi refusé/)).toBeVisible();
  await expect(card(page).getByRole('heading').first()).toBeFocused();
});

test('2.4.3 · a refused answer leaves the focus where the reader went', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true);
  const choices = await reviewChoices(page);
  const held = rig.holdRequest('answer');
  await choices.getByRole('button', { name: 'Envoyer les 3 réponses' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.focus();
  held.release('rejected');
  await expect(card(page).getByText(/Envoi refusé/)).toBeVisible();
  await expect(input).toBeFocused();
});

/** What a refresh says, for a screen reader only. */
const spoken = (page: Page) => page.getByRole('banner').locator('[aria-live=polite]');
/** The way out, above the field, as long as Fleet does not answer. */
const retry = (page: Page) => stopped(page).getByRole('button', { name: 'Réessayer' });

test('4.1.3 · a refresh is said when asked for, never on a poll', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-07-13T10:00:00Z') });
  const rig = await open(page, undefined, true, true);
  const said = spoken(page);
  await expect(said).toHaveText('');
  await page.clock.fastForward(5100);
  await expect(said).toHaveText('');
  await tool(page, /^Actualiser/);
  await expect(said).toHaveText('Relevé actualisé');
  rig.state.offline = true;
  await tool(page, /^Actualiser/);
  await expect(said).toHaveText('Nouvel essai automatique');
  await expect(retry(page)).toBeInViewport();
  rig.state.offline = false;
  await page.clock.fastForward(60_000);
  await expect(stopped(page)).toHaveCount(0);
  await expect(said).toHaveText('');
});

test('4.1.3 · a poll that fails shows the way out, and promises nothing aloud', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-07-13T10:00:00Z') });
  const rig = await open(page, undefined, true, true);
  const said = spoken(page);
  rig.state.offline = true;
  await page.clock.fastForward(5100);
  await expect(retry(page)).toBeInViewport();
  await expect(said).toHaveText('');
  await page.clock.fastForward(60_000);
  await expect(retry(page)).toBeInViewport();
  await expect(said).toHaveText('');
  await tool(page, /^Actualiser/);
  await expect(said).toHaveText('Nouvel essai automatique');
});

test('4.1.3 · a refresh that Fleet refuses promises no retry', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const held = rig.holdRequest('snapshot');
  await tool(page, /^Actualiser/);
  await expect.poll(() => held.waiting()).toBeTruthy();
  held.release('refused');
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveCount(0);
  await expect(spoken(page)).toHaveText('');
  await expect(page.getByText('Nouvel essai automatique', { exact: true })).toHaveCount(0);
  const other = rig.holdRequest('snapshot');
  await choose(page, 'macbook-work');
  await expect.poll(() => other.waiting()).toBeTruthy();
  await expect(spoken(page)).toHaveText('');
});

test('4.1.3 · a refresh left for another source is not said for that source', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const said = spoken(page);
  const left = rig.holdRequest('snapshot');
  await tool(page, /^Actualiser/);
  await expect.poll(() => left.waiting()).toBeTruthy();
  const other = rig.holdRequest('snapshot');
  await choose(page, 'macbook-work');
  await expect.poll(() => other.waiting()).toBeTruthy();
  other.release(rig.snapshot());
  await expect(stopped(page)).toHaveText('Lecture seule sur macbook-work.');
  await expect(said).toHaveText('');
  await tool(page, /^Actualiser/);
  await expect(said).toHaveText('Relevé actualisé');
});

test('4.1.3 · what starts to wait on the owner is said without a focus move', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-07-13T10:00:00Z') });
  let arrived = false;
  await open(
    page,
    (board) => {
      if (arrived) return;
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.trust = { items: [], more: 0 };
    },
    true,
    true,
  );
  const news = page.locator('[data-part=waiting-news]');
  const before = (await news.textContent()) ?? '';
  expect(before).not.toContain('décision');
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.focus();
  arrived = true;
  await page.clock.fastForward(5100);
  await expect(news).toContainText('décision');
  await expect(news).toHaveAttribute('role', 'status');
  await expect(input).toBeFocused();
});

test('2.4.7 · the ring of a review row is not cut', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.getByRole('main').focus();
  await page.keyboard.press('2');
  await page.keyboard.press('j');
  const row = page.locator('.desk-row:focus-visible');
  await expect(row).toBeVisible();
  // Its ring, for who asks for more contrast, is drawn inside the row.
  const { ring, asked } = await focusMark(page, row);
  expect(ring).toBeNull();
  expect(asked!.width).toBeGreaterThanOrEqual(1);
  expect(asked!.offset).toBeLessThanOrEqual(-asked!.width);
});
