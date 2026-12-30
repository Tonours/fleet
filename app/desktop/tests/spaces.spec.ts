import { expect, test, type Page } from '@playwright/test';
import { personal } from './personal';
import { about, appWindow, draftChoices, journal, open, recall, seedMessages } from './rig';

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
  await together(page, 'p', '3', '1');
  await expect(here(page)).toContainText('Fleet');
  await expect(page.locator('section[aria-label="Fleet"]')).toBeVisible();
  await together(page, 'p', '3', '1', 'p');
  await expect(here(page)).toContainText('Mes PR');
  await expect(page.locator('section[aria-label="Mes PR"]')).toBeVisible();
  await expect(page.locator('section[aria-label="Fleet"]')).toBeHidden();
  await expect(page.locator('section[aria-label="Reviews"]')).toBeHidden();
  await together(page, '3', '1');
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
  const left = await page.evaluate(async () => {
    const press = (key: string) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    (document.activeElement as HTMLElement).blur();
    press('p');
    await Promise.resolve();
    const left = !document.querySelector<HTMLElement>('section[aria-label="Mes PR"]')!.hidden;
    press('/');
    return left;
  });
  expect(left).toBe(true);
  await expect(here(page)).toContainText('Fleet');
  await expect(field(page)).toBeFocused();
  await page.keyboard.type('Bonjour');
  await expect(field(page)).toHaveValue('Bonjour');
});

test('back in Fleet, a decision answered elsewhere can no longer be sent', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  // No poll from here on: only the return can read it.
  await page.clock.pauseAt(Date.now() + 1_000);
  await page.keyboard.press('1');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  rig.chat.decisions.flags.change = 'replace';
  await page.keyboard.press('1');
  await expect(card.getByRole('heading', { name: 'Envoi suspendu' })).toBeVisible();
  await expect(card.getByRole('radio')).toHaveCount(0);
});

test('a round trip faster than its drawing still reads the decision again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await page.clock.pauseAt(Date.now() + 1_000);
  await page.keyboard.press('1');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  // The read of this return is over.
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(300);
  rig.chat.decisions.flags.change = 'replace';
  const left = await page.evaluate(async () => {
    const press = (key: string) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    press('p');
    // Only microtasks: Mes PR is on screen, and Fleet has not been redrawn yet.
    const mine = document.querySelector<HTMLElement>('section[aria-label="Mes PR"]')!;
    for (let i = 0; i < 200 && mine.hidden; i++) await Promise.resolve();
    const left = !mine.hidden;
    press('1');
    return left;
  });
  expect(left).toBe(true);
  await expect(here(page)).toContainText('Fleet');
  await expect(card.getByRole('heading', { name: 'Envoi suspendu' })).toBeVisible();
  await expect(card.getByRole('radio')).toHaveCount(0);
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
    { eligible: false, prepare: (chat) => seedMessages(chat, 12) },
  );
  await expect(page.getByText('Tour 11')).toBeAttached();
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
  await together(page, 'p', '3', 'p');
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

test('the line that says what waits leaves with Fleet', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 9) });
  const main = page.getByRole('main');
  await expect(main.locator('[data-part=message]')).toHaveCount(9);
  await main.evaluate((main) => (main.scrollTop = 0));
  await expect(recall(page)).toBeVisible();
  const kept = await page.evaluate(async () => {
    document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
    await Promise.resolve();
    return !!document.querySelector('[data-part=recall]')?.getClientRects().length;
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
  await page.setViewportSize(appWindow);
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
  // Low enough for the question alone to scroll: the conversation is read again after the move.
  await page.setViewportSize({ width: 900, height: 420 });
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

for (const [width, height] of [[1280, 820], [2560, 1440]] as const) {
  test(`with columns, the conversation is where it was left as soon as Fleet shows, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 12) });
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    for (const above of [60, 0]) {
      const { left, shown, settled } = await page.evaluate(async (above) => {
        const main = document.querySelector('main')!;
        const frames = async () => {
          for (let i = 0; i < 10; i++) await new Promise((resolve) => requestAnimationFrame(resolve));
        };
        const press = (key: string) =>
          document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
        main.scrollTop = main.scrollHeight - main.clientHeight - above;
        await frames();
        const left = main.scrollTop;
        press('p');
        await frames();
        press('1');
        const shown = main.scrollTop;
        await frames();
        return { left, shown, settled: main.scrollTop };
      }, above);
      expect(left).toBeGreaterThan(0);
      expect({ shown, settled }, `${above} px above its end`).toEqual({ shown: left, settled: left });
    }
  });
}

test('an action drawn while its space was hidden still changes space', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.getByRole('main').focus();
  await page.keyboard.press('3');
  await expect(page.getByRole('button', { name: 'En parler à Fleet' }).first()).toBeVisible();
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  await page.waitForTimeout(200);
  await page.evaluate(() => {
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '3', bubbles: true, cancelable: true }));
    const reviews = document.querySelector('section[aria-label="Reviews"]')!;
    [...reviews.querySelectorAll('button')].find((button) => button.textContent!.includes('En parler à Fleet'))!.click();
  });
  await expect(here(page)).toContainText('Fleet');
  await expect(about(page)).toContainText('À propos de la PR atelier/docs #42');
});

for (const by of ['its label', 'the option itself']) {
  test(`an option clicked by ${by} right after a move is chosen`, { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true);
    const option = page.locator('[data-part=ask-decision]').getByRole('radio').last();
    await expect(option).toBeEnabled();
    await expect(option).not.toBeChecked();
    await page.keyboard.press('p');
    await expect(here(page)).toContainText('Mes PR');
    await page.waitForTimeout(200);
    await page.evaluate(async (byLabel) => {
      const fleet = document.querySelector<HTMLElement>('section[aria-label="Fleet"]')!;
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true }));
      // Only microtasks: Fleet must not have settled yet.
      for (let i = 0; i < 200 && fleet.hidden; i++) await Promise.resolve();
      const options = fleet.querySelectorAll<HTMLInputElement>('[data-part=ask-decision] input[type=radio]');
      const last = options[options.length - 1];
      (byLabel ? last.labels![0] : last).click();
    }, by === 'its label');
    await expect(here(page)).toContainText('Fleet');
    await expect(option).toBeChecked();
  });
}

test('an answer read behind another space does not scroll it', { tag: '@flow' }, async ({ page }) => {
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
  seedMessages(rig.chat, 9);
  await rig.refresh();
  const main = page.getByRole('main');
  await page.keyboard.press('p');
  await expect(here(page)).toContainText('Mes PR');
  await main.evaluate((main) => (main.scrollTop = 300));
  // The page holds the conversation, so that it can be given back at an exact moment.
  await page.evaluate(() => {
    const native = (window as unknown as { __TAURI_INTERNALS__: { invoke: (name: string, query: unknown) => Promise<unknown> } })
      .__TAURI_INTERNALS__;
    const invoke = native.invoke;
    const held = { ready: false, give: () => {} };
    Object.assign(window, { held });
    native.invoke = async (name, query) => {
      const answer = await invoke(name, query);
      if (name === 'exchange' && 'conversation' in (query as { request: object }).request) {
        await new Promise<void>((resolve) => {
          held.give = resolve;
          held.ready = true;
        });
      }
      return answer;
    };
  });
  // The conversation leaves with Fleet's redraw: on a busy machine that can come
  // before the answer, and the move is then made again.
  let drawn = false;
  for (let turn = 0; turn < 10 && !drawn; turn++) {
    seedMessages(rig.chat, 10 + turn);
    await page.keyboard.press('1');
    await expect(here(page)).toContainText('Fleet');
    await page.waitForFunction(() => (window as unknown as { held: { ready: boolean } }).held.ready);
    const seen = await page.evaluate(async () => {
      const { held } = window as unknown as { held: { ready: boolean; give: () => void } };
      // A key pressed before Fleet has settled closes the conversation at once.
      // A still page may never call back on its own.
      await new Promise((resolve) => requestIdleCallback(resolve, { timeout: 1000 }));
      const main = document.querySelector('main')!;
      const fleet = document.querySelector<HTMLElement>('section[aria-label="Fleet"]')!;
      let drawn = false;
      const watch = new MutationObserver(() => {
        if (fleet.hidden && fleet.querySelector('[data-part=message]')) drawn = true;
      });
      watch.observe(fleet, { childList: true, subtree: true });
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
      held.ready = false;
      held.give();
      const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
      for (let i = 0; i < 30 && !drawn; i++) await frame();
      await frame();
      watch.disconnect();
      return { drawn, top: main.scrollTop };
    });
    expect(seen.top).toBe(300);
    drawn = seen.drawn;
  }
  expect(drawn).toBe(true);
});

test('the focus is not lost with a row that leaves the list on the way back', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  let elapsed = 0;
  let reads = 0;
  await page.clock.install({ time: now });
  await open(
    page,
    (board) => {
      reads++;
      board.at = new Date(now + elapsed).toISOString();
      const [group] = board.prs!.groups!;
      group.items = [
        { ...group.items[0], number: 500, title: 'Une voisine', updatedAt: new Date(now).toISOString() },
        { ...group.items[0], number: 501, title: 'Bientôt ancienne', updatedAt: new Date(now - 59 * 60000).toISOString() },
      ];
    },
    true,
    true,
    { now },
  );
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  const old = page.locator('section[aria-label="Mes PR"] summary', { hasText: 'Bientôt ancienne' });
  await old.focus();
  await page.keyboard.press('3');
  await expect(here(page)).toContainText('Reviews');
  await page.waitForTimeout(200);
  const read = async () => {
    const before = reads;
    await page.clock.fastForward(5100);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await page.waitForTimeout(200);
  };
  await read();
  // Only the time changes in this reading: the hidden list is not drawn again.
  elapsed = 65_000;
  await read();
  await expect(old).toHaveCount(1);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(old).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => document.activeElement!.tagName)).toBe('MAIN');
});

test('a review chosen while its space settles leaves its filter', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    personal(board);
    board.prs!.requests = Array.from({ length: 8 }, (_, i) => ({
      repo: 'atelier/app',
      number: 100 + i,
      title: `Avis ${i}`,
    }));
  }, true, true);
  await page.getByRole('main').focus();
  await page.keyboard.press('3');
  const filter = page.getByRole('searchbox', { name: 'Filtrer les reviews' });
  await filter.fill('Avis 3');
  const chosen = page.locator('section[aria-label="Reviews"] [data-item]', { hasText: 'Avis 5' });
  await expect(chosen).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(here(page)).toContainText('Fleet');
  await page.waitForTimeout(200);
  await page.evaluate(async () => {
    const press = (key: string, ctrlKey = false) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, ctrlKey, bubbles: true, cancelable: true }));
    press('3');
    press('k', true);
    // Only microtasks: Reviews must not have settled yet.
    const drawn = async <T,>(find: () => T | null | undefined) => {
      for (let i = 0; i < 200 && !find(); i++) await Promise.resolve();
      return find()!;
    };
    const search = await drawn(() => document.querySelector<HTMLInputElement>('[role=dialog] input'));
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(search, 'Avis 5');
    search.dispatchEvent(new Event('input', { bubbles: true }));
    const option = await drawn(() =>
      [...document.querySelectorAll<HTMLElement>('[role=dialog] button, [role=dialog] [role=option]')].find((row) =>
        row.textContent!.includes('Avis 5'),
      ),
    );
    option.click();
  });
  await expect(here(page)).toContainText('Reviews');
  await expect(filter).toHaveValue('');
  await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
  await expect(chosen).toBeFocused();
});

test('a row stays in view when those above it left the list on the way back', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  let elapsed = 0;
  let reads = 0;
  await page.clock.install({ time: now });
  await open(
    page,
    (board) => {
      reads++;
      board.at = new Date(now + elapsed).toISOString();
      const [group] = board.prs!.groups!;
      group.items = Array.from({ length: 70 }, (_, i) => ({
        ...group.items[0],
        number: 500 + i,
        title: i < 40 ? `Bientôt ancienne ${i}` : `Récente ${i}`,
        updatedAt: new Date(i < 40 ? now - 59 * 60000 : now).toISOString(),
      }));
    },
    true,
    true,
    { now },
  );
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  const row = page.locator('section[aria-label="Mes PR"] summary', { hasText: 'Récente 42' });
  await row.focus();
  await page.waitForTimeout(200);
  await page.keyboard.press('3');
  await expect(here(page)).toContainText('Reviews');
  await page.waitForTimeout(200);
  for (elapsed of [0, 65_000]) {
    const before = reads;
    await page.clock.fastForward(5100);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await page.waitForTimeout(200);
  }
  await page.keyboard.press('p');
  await expect(page.locator('section[aria-label="Mes PR"] summary', { hasText: 'Bientôt ancienne' })).toHaveCount(0);
  await expect(row).toBeFocused();
  await expect(row).toBeInViewport({ ratio: 1 });
});

test('a key right after a move acts on the list as it is now', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  let elapsed = 0;
  let reads = 0;
  await page.clock.install({ time: now });
  await open(
    page,
    (board) => {
      reads++;
      board.at = new Date(now + elapsed).toISOString();
      const [group] = board.prs!.groups!;
      group.items = Array.from({ length: 70 }, (_, i) => ({
        ...group.items[0],
        number: 500 + i,
        title: i < 10 ? `Récente ${i}` : `Bientôt ancienne ${i}`,
        updatedAt: new Date(i < 10 ? now : now - 59 * 60000).toISOString(),
      }));
    },
    true,
    true,
    { now },
  );
  const rows = page.locator('section[aria-label="Mes PR"] [data-item]');
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  await expect(rows.filter({ hasText: 'Bientôt ancienne' })).toHaveCount(60);
  await page.waitForTimeout(200);
  await page.keyboard.press('3');
  await expect(here(page)).toContainText('Reviews');
  await page.waitForTimeout(200);
  for (elapsed of [0, 65_000]) {
    const before = reads;
    await page.clock.fastForward(5100);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await page.waitForTimeout(200);
  }
  await page.evaluate(() => {
    for (const key of ['p', 'k']) {
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
    }
  });
  await expect(rows.filter({ hasText: 'Bientôt ancienne' })).toHaveCount(0);
  await expect(rows.last()).toBeFocused();
});

test('the last hour has moved on from the first frame of a list', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  let elapsed = 0;
  let reads = 0;
  await page.clock.install({ time: now });
  await open(
    page,
    (board) => {
      reads++;
      board.at = new Date(now + elapsed).toISOString();
      const [group] = board.prs!.groups!;
      group.items = ['Bientôt ancienne', 'Récente'].map((title, i) => ({
        ...group.items[0],
        number: 500 + i,
        title,
        updatedAt: new Date(i ? now : now - 59 * 60000).toISOString(),
      }));
    },
    true,
    true,
    { now },
  );
  const rows = page.locator('section[aria-label="Mes PR"] [data-item]');
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  await expect(rows).toHaveCount(2);
  await page.keyboard.press('3');
  await expect(here(page)).toContainText('Reviews');
  await page.waitForTimeout(200);
  for (elapsed of [0, 65_000]) {
    const before = reads;
    await page.clock.fastForward(5100);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await page.waitForTimeout(200);
  }
  // A mouse press this early lands on the row that stays, not on one about to leave.
  const first = await page.evaluate(async () => {
    const mine = document.querySelector<HTMLElement>('section[aria-label="Mes PR"]')!;
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
    for (let i = 0; i < 200 && mine.hidden; i++) await Promise.resolve();
    return [...mine.querySelectorAll('[data-item]')].map((row) => row.textContent!.includes('Récente'));
  });
  expect(first).toEqual([true]);
});

test('the bottom margin of a list is there from its first frame', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await expect(field(page)).toBeVisible();
  const [first, then] = await page.evaluate(async () => {
    const main = document.querySelector<HTMLElement>('main')!;
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', bubbles: true, cancelable: true }));
    const mine = document.querySelector<HTMLElement>('section[aria-label="Mes PR"]')!;
    const margin = () =>
      [main, mine.querySelector('[data-part=feed-column]')!].map((el) => getComputedStyle(el).paddingBottom).join(' + ');
    for (let i = 0; i < 200 && mine.hidden; i++) await Promise.resolve();
    const first = margin();
    await new Promise((done) => setTimeout(done, 300));
    return [first, margin()];
  });
  expect(then).toBe('0px + 24px');
  expect(first).toBe(then);
});

for (const width of [900, 1440]) {
  test(`no control moves once a space shows, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const rig = await open(page, personal, true, true);
    await expect(field(page)).toBeVisible();
    // GitHub does not answer: what the detail says of its reading is there from the first frame.
    const { release } = rig.holdRequest('personal');
    for (const key of ['p', '3', 'p', '1']) {
      const [first, then] = await page.evaluate(async (key) => {
        const places = () =>
          [...document.querySelectorAll<HTMLElement>('main :is(button, a, input, textarea, summary, [data-item])')]
            .filter((el) => el.checkVisibility({ visibilityProperty: true }) && el.getClientRects().length)
            .map((el) => {
              const { left, top } = el.getBoundingClientRect();
              const name = el.getAttribute('aria-label') ?? el.textContent!.trim().slice(0, 40);
              return `${el.tagName} ${name} ${Math.round(left)},${Math.round(top)}`;
            });
        const shown = document.querySelector<HTMLElement>('main section[aria-label]:not([hidden])')!;
        document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
        for (let i = 0; i < 200 && !shown.hidden; i++) await Promise.resolve();
        const first = places();
        await new Promise((done) => setTimeout(done, 400));
        return [first, places()];
      }, key);
      expect(first.length, key).toBeGreaterThan(1);
      // A control may still arrive, like the message field. None that shows moves.
      expect(then, key).toEqual(expect.arrayContaining(first));
    }
    release();
  });
}
