import { expect, test, type Page } from '@playwright/test';
import { personal } from './personal';
import { draftChoices, journal, open, seedMessages } from './rig';

const here = (page: Page) => page.locator('nav [aria-current]');
const field = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });

/** Keys pressed in one task: the page draws nothing between them. */
const together = (page: Page, ...keys: string[]) =>
  page.evaluate((keys) => {
    for (const key of keys) {
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    }
  }, keys);

const title = (page: Page) => page.locator('section[aria-label="Mes PR"]').getByText('Titre à jour').first();

test('a space changed while hidden shows its new content', { tag: '@flow' }, async ({ page }) => {
  let changed = false;
  const rig = await open(page, (board) => {
    if (changed) board.prs!.groups![0].items[0].title = 'Titre à jour';
  });
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  changed = true;
  await rig.refresh();
  // Drawn while hidden, after the visible space.
  await expect(title(page)).toBeAttached();
  await expect(title(page)).toBeHidden();
  await page.keyboard.press('p');
  await expect(title(page)).toBeVisible();
});

test('several moves at once end in the last space asked', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await together(page, 'p', '2', '1');
  await expect(here(page)).toContainText('Fleet');
  await expect(page.locator('section[aria-label="Fleet"]')).toBeVisible();
  await together(page, 'p', '2', '1', 'p');
  await expect(here(page)).toContainText('Mes PR');
  await expect(page.locator('section[aria-label="Mes PR"]')).toBeVisible();
  await expect(page.locator('section[aria-label="Fleet"]')).toBeHidden();
  await expect(page.locator('section[aria-label="Reviews"]')).toBeHidden();
  await together(page, '2', '1');
  await expect(here(page)).toContainText('Fleet');
  await expect(page.locator('section[aria-label="Fleet"]')).toBeVisible();
  await expect(field(page)).toBeVisible();
});

test('slash reaches the message field at once after a move', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await expect(field(page)).toBeVisible();
  await together(page, 'p', '/');
  await expect(here(page)).toContainText('Fleet');
  await expect(field(page)).toBeFocused();
  // Mes PR is on screen here, and Fleet has not settled in its new role yet.
  const focused = await page.evaluate(async () => {
    const press = (key: string) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    (document.activeElement as HTMLElement).blur();
    press('p');
    await Promise.resolve();
    press('/');
    return document.activeElement!.getAttribute('aria-label') ?? document.activeElement!.tagName;
  });
  expect(focused).toBe('Message à Fleet');
});

test('back in Fleet, a decision is read again only once the board has', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await expect(page.locator('[data-part=ask-decision]').getByRole('radio').first()).toBeVisible();
  const calls = journal(rig.chat);
  const read = () => calls.filter((call) => call.decision).length;
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await page.keyboard.press('1');
  await expect(page.locator('[data-part=ask-decision]').getByRole('radio').first()).toBeVisible();
  await page.waitForTimeout(200);
  expect(read()).toBe(0);
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await rig.refresh();
  await page.keyboard.press('1');
  await expect.poll(read).toBeGreaterThan(0);
});

test('a lost access takes its hidden content away with it', { tag: '@flow' }, async ({ page }) => {
  let allowed = true;
  const rig = await open(page, (board) => {
    if (allowed) personal(board);
    else board.needsYou.questions.items[0].text = 'Relevé sans cet accès';
  }, true);
  const detail = page.locator('[aria-label="Détail GitHub"]');
  await page.keyboard.press('p');
  await expect(detail).toBeVisible();
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  await expect(detail).toBeAttached();
  await page.evaluate(() => {
    const kept: boolean[] = [];
    Object.assign(window, { kept });
    new MutationObserver(() => {
      if (document.body.textContent!.includes('Relevé sans cet accès'))
        kept.push(!!document.querySelector('[aria-label="Détail GitHub"]'));
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  allowed = false;
  await rig.refresh();
  await expect(page.getByText('Relevé sans cet accès').first()).toBeVisible();
  // From the very first frame drawn without the access.
  const kept = await page.evaluate(() => (window as unknown as { kept: boolean[] }).kept);
  expect(kept.length).toBeGreaterThan(0);
  expect(kept).not.toContain(true);
});

test('a quick round trip keeps the reading position of Fleet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(
    page,
    (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.trust = { items: Array.from({ length: 14 }, (_, i) => ({ project: `projet-${i + 1}` })), more: 2 };
    },
    true,
    true,
    { eligible: false },
  );
  await page.locator('[data-part=verifications] details summary').click();
  // The return comes as soon as Mes PR has been laid out, before it has settled.
  const top = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    const press = (key: string) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    main.focus();
    main.scrollTop = 180;
    for (let i = 0; i < 5; i++) await frame();
    let left = false;
    const laidOut = new Promise<void>((resolve) =>
      new ResizeObserver((_, observer) => {
        if (!left) return;
        observer.disconnect();
        press('1');
        resolve();
      }).observe(document.querySelector('[data-part=workspace]')!),
    );
    await frame();
    left = true;
    press('p');
    await laidOut;
    for (let i = 0; i < 10; i++) await frame();
    return main.scrollTop;
  });
  expect(top).toBe(180);
});

test('several moves at once keep the place left in each space', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.keyboard.press('p');
  await page.keyboard.press('j');
  await page.keyboard.press('j');
  const focused = () => page.evaluate(() => document.activeElement!.closest('[data-item]')?.textContent);
  const left = await focused();
  expect(left).toBeTruthy();
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  await together(page, 'p', '2', 'p');
  await expect(here(page)).toContainText('Mes PR');
  await expect.poll(focused).toBe(left);
});

test('a review out of reach goes at once, even behind another space', { tag: '@flow' }, async ({ page }) => {
  let reachable = true;
  const rig = await open(page, (board) => {
    const row = board.desktop.history.items[2];
    board.desktop.history.items = reachable ? [{ ...row, repo: 'atelier/ailleurs' }] : [];
    board.desktop.watch = [];
    board.prs!.requests = [];
    if (!reachable) board.needsYou.questions.items[0].text = 'Relevé sans ce dépôt';
  });
  const reviews = page.locator('section[aria-label="Reviews"]');
  await expect(reviews).toContainText('ailleurs');
  await page.evaluate(() => {
    const kept: boolean[] = [];
    Object.assign(window, { kept });
    new MutationObserver(() => {
      if (document.body.textContent!.includes('Relevé sans ce dépôt'))
        kept.push(document.querySelector('section[aria-label="Reviews"]')!.textContent!.includes('ailleurs'));
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  reachable = false;
  await rig.refresh();
  await expect(page.getByText('Relevé sans ce dépôt').first()).toBeVisible();
  const kept = await page.evaluate(() => (window as unknown as { kept: boolean[] }).kept);
  expect(kept.length).toBeGreaterThan(0);
  expect(kept).not.toContain(true);
});

test('the way back to a decision leaves with Fleet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, undefined, true, true);
  seedMessages(rig.chat, 9);
  await rig.refresh();
  await page.getByRole('main').evaluate((main) => (main.scrollTop = main.scrollHeight));
  const cue = page.locator('[data-part=offscreen-priority]');
  await expect(cue).toBeVisible();
  const kept = await page.evaluate(async () => {
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
    await Promise.resolve();
    return !!document.querySelector('[data-part=offscreen-priority]');
  });
  expect(kept).toBe(false);
});

test('a short conversation followed to its end does not scroll the next space', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(
    page,
    (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      const [group] = board.prs!.groups!;
      group.items = Array.from({ length: 40 }, (_, i) => ({ ...group.items[0], number: 500 + i }));
    },
    true,
    false,
    { eligible: false },
  );
  seedMessages(rig.chat, 1);
  await rig.refresh();
  await expect(page.locator('[data-part=transcript]')).toBeVisible();
  const [before, after, room] = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    for (let i = 0; i < 5; i++) await frame();
    const before = main.scrollTop;
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
    let after = 0;
    for (let i = 0; i < 10; i++) {
      await frame();
      after = Math.max(after, main.scrollTop);
    }
    return [before, after, main.scrollHeight - main.clientHeight];
  });
  expect(before).toBe(0);
  expect(room).toBeGreaterThan(200);
  expect(after).toBe(0);
});

test('back in Fleet, an answer without its receipt is looked for at once', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  const card = await draftChoices(page);
  await card.getByRole('checkbox', { name: 'Contacts' }).check();
  await card.getByText('Relire', { exact: true }).click();
  rig.chat.decisions.flags.lost = true;
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  // No poll from here on: only the return can look for it.
  await page.clock.pauseAt(Date.now() + 1_000);
  const calls = journal(rig.chat);
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  await expect.poll(() => calls.some((call) => call.decision && 'operation' in call.decision)).toBe(true);
});

test('a scroll right after a move is kept', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, undefined, true, true);
  seedMessages(rig.chat, 9);
  await rig.refresh();
  await page.getByRole('main').evaluate((main) => (main.scrollTop = 150));
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  const top = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const fleet = document.querySelector('section[aria-label="Fleet"]')!;
    const drawn = new Promise((resolve) => new MutationObserver(resolve).observe(fleet, { attributeFilter: ['hidden'] }));
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true }));
    await drawn;
    main.scrollTop = 20;
    for (let i = 0; i < 10; i++) await new Promise((resolve) => requestAnimationFrame(resolve));
    return main.scrollTop;
  });
  expect(top).toBe(20);
});
