import { expect, test, type Page } from '@playwright/test';
import { order } from './factory';
import { personal } from './personal';
import { about, appWindow, draftChoices, here, journal, open, seedMessages } from './rig';

const field = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const day = (page: Page) => page.locator('[data-part=day]');

/** Keys pressed in one task: the page draws nothing between them. Prefix with `Alt+` for Alt chords. */
const together = (page: Page, ...keys: string[]) =>
  page.evaluate((keys) => {
    for (const spec of keys) {
      const altKey = spec.startsWith('Alt+');
      const key = altKey ? spec.slice(4) : spec;
      const code = altKey && /^\d$/.test(key) ? `Digit${key}` : '';
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code, altKey, bubbles: true, cancelable: true }));
    }
  }, keys);

/** Opens the first colleague review sheet from Aujourd’hui so Alt+1 returns to it as a tab in hand. */
async function openFirstReview(page: Page) {
  await day(page).locator('[data-work]').getByRole('button', { name: /Corriger les exemples|Avis 0/ }).first().click();
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
}

const title = (page: Page) => page.locator('section[aria-label="Ordre"]').getByText('Titre à jour').first();

test('a space changed while hidden shows its new content', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-16T08:45:00Z');
  const rig = await open(page, undefined, true, true, {
    now,
    prepare(chat) {
      chat.factory.enabled = true;
      chat.factory.follows = true;
      chat.factory.orders = [order('o1', 'checking', now, { title: 'Ancien titre', who: 'owner', hold: 'En attente' })];
    },
  });
  await day(page).getByRole('button', { name: /Ancien titre/ }).click();
  await expect(page.locator('section[aria-label="Ordre"] h1')).toHaveText('Ancien titre');
  await page.keyboard.press('0');
  await expect(here(page)).toContainText('Aujourd’hui');
  rig.chat.factory.orders = [order('o1', 'checking', now, { title: 'Titre à jour', who: 'owner', hold: 'En attente' })];
  await rig.refresh();
  // Drawn while hidden, after the visible space.
  await expect(title(page)).toBeAttached();
  await expect(title(page)).toBeHidden();
  await page.keyboard.press('Alt+1');
  await expect(title(page)).toBeVisible();
});

test('several moves at once end in the last space asked', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  await together(page, 'f', 'Alt+1', '0');
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect(page.locator('section[aria-label="Le Chief"]')).toBeVisible();
  await together(page, 'f', 'Alt+1', '0', 'Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  await expect(page.locator('section[aria-label="Le Chief"]')).toBeHidden();
  await together(page, 'f', '0');
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect(page.locator('section[aria-label="Le Chief"]')).toBeVisible();
  await expect(field(page)).toBeVisible();
});

test('slash reaches the message field at once after a move', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  await expect(field(page)).toBeVisible();
  await together(page, 'Alt+1', '/');
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect(field(page)).toBeFocused();
  // Relecture is on screen here, and Aujourd’hui has not settled in its new role yet.
  const left = await page.evaluate(async () => {
    const press = (key: string, altKey = false) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: altKey ? `Digit${key}` : '', altKey, bubbles: true, cancelable: true }));
    (document.activeElement as HTMLElement).blur();
    press('1', true);
    await Promise.resolve();
    const left = !document.querySelector<HTMLElement>('section[aria-label="Relecture"]')!.hidden;
    press('/');
    return left;
  });
  expect(left).toBe(true);
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect(field(page)).toBeFocused();
  await page.keyboard.type('Bonjour');
  await expect(field(page)).toHaveValue('Bonjour');
});

test('back on Aujourd’hui, a decision answered elsewhere can no longer be sent', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  // No poll from here on: only the return can read it.
  await page.clock.pauseAt(Date.now() + 1_000);
  await page.keyboard.press('0');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  rig.chat.decisions.flags.change = 'replace';
  await page.keyboard.press('0');
  await expect(card.getByRole('heading', { name: 'Envoi suspendu' })).toBeVisible();
  await expect(card.getByRole('radio')).toHaveCount(0);
});

test('a round trip faster than its drawing still reads the decision again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  await page.keyboard.press('Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  await page.clock.pauseAt(Date.now() + 1_000);
  await page.keyboard.press('0');
  await expect(card.getByRole('radio').first()).toBeEnabled();
  // The read of this return is over.
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(300);
  rig.chat.decisions.flags.change = 'replace';
  const left = await page.evaluate(async () => {
    const press = (key: string, altKey = false) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: altKey ? `Digit${key}` : '', altKey, bubbles: true, cancelable: true }));
    press('1', true);
    // Only microtasks: Relecture is on screen, and Aujourd’hui has not been redrawn yet.
    const mine = document.querySelector<HTMLElement>('section[aria-label="Relecture"]')!;
    for (let i = 0; i < 200 && mine.hidden; i++) await Promise.resolve();
    const left = !mine.hidden;
    press('0');
    return left;
  });
  expect(left).toBe(true);
  await expect(here(page)).toContainText('Aujourd’hui');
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
  await day(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(detail).toBeVisible();
  await page.keyboard.press('0');
  await expect(here(page)).toContainText('Aujourd’hui');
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

test('a quick round trip keeps the reading position of the conversation', { tag: '@flow' }, async ({ page }) => {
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
  await openFirstReview(page);
  await page.keyboard.press('0');
  await expect(page.getByText('Tour 11')).toBeAttached();
  // The return comes as soon as Relecture has been laid out, before it has settled.
  const top = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    const press = (key: string, altKey = false) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: altKey ? `Digit${key}` : '', altKey, bubbles: true, cancelable: true }));
    main.focus();
    main.scrollTop = 180;
    for (let i = 0; i < 5; i++) await frame();
    let left = false;
    const laidOut = new Promise<void>((resolve) =>
      new ResizeObserver((_, observer) => {
        if (!left) return;
        observer.disconnect();
        press('0');
        resolve();
      }).observe(document.querySelector('[data-part=workspace]')!),
    );
    await frame();
    left = true;
    press('1', true);
    await laidOut;
    for (let i = 0; i < 10; i++) await frame();
    return main.scrollTop;
  });
  expect(top).toBe(180);
});

test('several moves at once keep the place left in each space', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await openFirstReview(page);
  const target = page.locator('section[aria-label="Relecture"]').getByRole('button', { name: 'En parler à Fleet' }).first();
  await target.focus();
  await expect(target).toBeFocused();
  await page.keyboard.press('0');
  await expect(here(page)).toContainText('Aujourd’hui');
  await together(page, 'Alt+1', 'f', 'Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  await expect(target).toBeFocused();
});

test('a review out of reach goes at once, even behind another space', { tag: '@flow' }, async ({ page }) => {
  let reachable = true;
  const now = Date.parse('2026-12-16T08:45:00Z');
  const rig = await open(page, (board) => {
    const row = board.desktop.history.items[2];
    board.desktop.history.items = reachable ? [{ ...row, repo: 'atelier/ailleurs' }] : [];
    board.desktop.watch = [];
    board.prs!.requests = [];
    if (!reachable) board.needsYou.questions.items[0].text = 'Relevé sans ce dépôt';
  }, true, false, {
    now,
    prepare(chat) {
      chat.factory.enabled = true;
      chat.factory.orders = [order('o1', 'building', now, { title: 'Ordre de fond' })];
    },
  });
  const dayPane = page.locator('[data-part=day]');
  await expect(dayPane).toContainText('ailleurs');
  await dayPane.getByRole('button', { name: /Ordre de fond/ }).click();
  await expect(page.locator('section[aria-label="Ordre"]')).toBeVisible();
  await page.evaluate(() => {
    const kept: boolean[] = [];
    Object.assign(window, { kept });
    new MutationObserver(() => {
      if (document.body.textContent!.includes('Relevé sans ce dépôt'))
        kept.push(document.querySelector('[data-part=day]')!.textContent!.includes('ailleurs'));
    }).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  reachable = false;
  await rig.refresh();
  await page.keyboard.press('0');
  await expect(page.getByText('Relevé sans ce dépôt').first()).toBeVisible();
  const kept = await page.evaluate(() => (window as unknown as { kept: boolean[] }).kept);
  expect(kept.length).toBeGreaterThan(0);
  expect(kept).not.toContain(true);
});

test('a short conversation followed to its end does not scroll the next space', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(
    page,
    (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      const base = board.desktop.history.items[0];
      board.desktop.history.items = Array.from({ length: 24 }, (_, i) => ({
        ...base,
        id: `att-${i}`,
        repo: 'atelier/docs',
        number: 42,
        note: `Observation ${i} `.repeat(10),
      }));
    },
    true,
    false,
    { eligible: false },
  );
  await openFirstReview(page);
  await page.keyboard.press('0');
  seedMessages(rig.chat, 1);
  await rig.refresh();
  await expect(page.locator('[data-part=transcript]')).toBeVisible();
  const [before, after, room] = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
    for (let i = 0; i < 5; i++) await frame();
    const before = main.scrollTop;
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '1', code: 'Digit1', altKey: true, bubbles: true, cancelable: true }));
    let after = 0;
    const sheet = document.querySelector<HTMLElement>('section[aria-label="Relecture"] [data-part=sheet]:not([hidden])')!;
    for (let i = 0; i < 10; i++) {
      await frame();
      after = Math.max(after, sheet.scrollTop);
    }
    return [before, after, sheet.scrollHeight - sheet.clientHeight];
  });
  expect(before).toBe(0);
  expect(room).toBeGreaterThan(200);
  expect(after).toBe(0);
});

test('back on Aujourd’hui, an answer without its receipt is looked for at once', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  const card = await draftChoices(page);
  await card.getByRole('checkbox', { name: 'Contacts' }).check();
  await card.getByText('Relire', { exact: true }).click();
  rig.chat.decisions.flags.lost = true;
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  await page.keyboard.press('Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  // No poll from here on: only the return can look for it.
  await page.clock.pauseAt(Date.now() + 1_000);
  const calls = journal(rig.chat);
  await page.keyboard.press('0');
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect.poll(() => calls.some((call) => call.decision && 'operation' in call.decision)).toBe(true);
});

test('a scroll right after a move is kept', { tag: '@flow' }, async ({ page }) => {
  // Low enough for the conversation to scroll: the conversation is read again after the move.
  await page.setViewportSize({ width: 900, height: 420 });
  const rig = await open(page, undefined, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  seedMessages(rig.chat, 9);
  await rig.refresh();
  await page.getByRole('main').evaluate((main) => (main.scrollTop = 150));
  await page.keyboard.press('Alt+1');
  await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
  const top = await page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const fleet = document.querySelector('section[aria-label="Le Chief"]')!;
    const drawn = new Promise((resolve) => new MutationObserver(resolve).observe(fleet, { attributeFilter: ['hidden'] }));
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true }));
    await drawn;
    main.scrollTop = 20;
    for (let i = 0; i < 10; i++) await new Promise((resolve) => requestAnimationFrame(resolve));
    return main.scrollTop;
  });
  expect(top).toBe(20);
});

for (const [width, height] of [[1280, 820], [2560, 1440]] as const) {
  test(`with columns, the conversation is where it was left as soon as Aujourd’hui shows, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 12) });
    await openFirstReview(page);
    await page.keyboard.press('0');
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    for (const above of [60, 0]) {
      const { left, shown, settled } = await page.evaluate(async (above) => {
        const main = document.querySelector('main')!;
        const frames = async () => {
          for (let i = 0; i < 10; i++) await new Promise((resolve) => requestAnimationFrame(resolve));
        };
        const press = (key: string, altKey = false) =>
          document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: altKey ? `Digit${key}` : '', altKey, bubbles: true, cancelable: true }));
        main.scrollTop = main.scrollHeight - main.clientHeight - above;
        await frames();
        const left = main.scrollTop;
        press('1', true);
        await frames();
        press('0');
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
  await openFirstReview(page);
  await expect(page.getByRole('button', { name: 'En parler à Fleet' }).first()).toBeVisible();
  await page.keyboard.press('0');
  await expect(here(page)).toContainText('Aujourd’hui');
  await page.waitForTimeout(200);
  await page.evaluate(() => {
    document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '1', code: 'Digit1', altKey: true, bubbles: true, cancelable: true }));
    const reviews = document.querySelector('section[aria-label="Relecture"]')!;
    [...reviews.querySelectorAll('button')].find((button) => button.textContent!.includes('En parler à Fleet'))!.click();
  });
  await expect(here(page)).toContainText('Aujourd’hui');
  await expect(about(page)).toContainText('À propos de la PR atelier/docs #42');
});

for (const by of ['its label', 'the option itself']) {
  test(`an option clicked by ${by} right after a move is chosen`, { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true);
    await openFirstReview(page);
    await page.keyboard.press('0');
    const option = page.locator('[data-part=ask-decision]').getByRole('radio').last();
    await expect(option).toBeEnabled();
    await expect(option).not.toBeChecked();
    await page.keyboard.press('Alt+1');
    await expect(page.locator('section[aria-label="Relecture"]')).toBeVisible();
    await page.waitForTimeout(200);
    await page.evaluate(async (byLabel) => {
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true, cancelable: true }));
      const day = () => document.querySelector<HTMLElement>('[data-part=ask-decision]');
      for (let i = 0; i < 200 && !day(); i++) await Promise.resolve();
      const options = day()!.querySelectorAll<HTMLInputElement>('input[type=radio]');
      const last = options[options.length - 1];
      (byLabel ? last.labels![0] : last).click();
    }, by === 'its label');
    await expect(here(page)).toContainText('Aujourd’hui');
    await expect(option).toBeChecked();
  });
}

test('an answer read behind another space does not scroll it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(
    page,
    (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      const base = board.desktop.history.items[0];
      board.desktop.history.items = Array.from({ length: 24 }, (_, i) => ({
        ...base,
        id: `att-${i}`,
        repo: 'atelier/docs',
        number: 42,
        note: `Observation ${i} `.repeat(10),
      }));
    },
    true,
    false,
    { eligible: false },
  );
  seedMessages(rig.chat, 9);
  await rig.refresh();
  await openFirstReview(page);
  const sheet = page.locator('section[aria-label="Relecture"] [data-part=sheet]:not([hidden])');
  await sheet.evaluate((el) => (el.scrollTop = 300));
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
  let drawn = false;
  for (let turn = 0; turn < 10 && !drawn; turn++) {
    seedMessages(rig.chat, 10 + turn);
    await page.keyboard.press('0');
    await expect(here(page)).toContainText('Aujourd’hui');
    await page.waitForFunction(() => (window as unknown as { held: { ready: boolean } }).held.ready);
    const seen = await page.evaluate(async () => {
      const { held } = window as unknown as { held: { ready: boolean; give: () => void } };
      await new Promise((resolve) => requestIdleCallback(resolve, { timeout: 1000 }));
      const fleet = document.querySelector<HTMLElement>('section[aria-label="Le Chief"]')!;
      let drawn = false;
      const watch = new MutationObserver(() => {
        if (fleet.hidden && fleet.querySelector('[data-part=message]')) drawn = true;
      });
      watch.observe(fleet, { childList: true, subtree: true });
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key: '1', code: 'Digit1', altKey: true, bubbles: true, cancelable: true }));
      const sheet = document.querySelector<HTMLElement>('section[aria-label="Relecture"] [data-part=sheet]:not([hidden])')!;
      held.ready = false;
      held.give();
      const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));
      for (let i = 0; i < 30 && !drawn; i++) await frame();
      await frame();
      watch.disconnect();
      return { drawn, top: sheet.scrollTop };
    });
    expect(seen.top).toBe(300);
    drawn = seen.drawn;
  }
  expect(drawn).toBe(true);
});

test('a review chosen from the palette while another space settles opens its sheet', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    personal(board);
    board.prs!.requests = Array.from({ length: 8 }, (_, i) => ({
      repo: 'atelier/app',
      number: 100 + i,
      title: `Avis ${i}`,
    }));
  }, true, true);
  await openFirstReview(page);
  await page.keyboard.press('0');
  await page.getByRole('main').focus();
  await page.evaluate(async () => {
    const press = (key: string, opts: { ctrlKey?: boolean; altKey?: boolean } = {}) =>
      document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: opts.altKey ? `Digit${key}` : '', ...opts, bubbles: true, cancelable: true }));
    press('1', { altKey: true });
    press('k', { ctrlKey: true });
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
  await expect(here(page)).toContainText('Avis 5');
  const heading = page.getByRole('region', { name: 'Détail de la review' }).getByRole('heading', { level: 1 });
  await expect(heading).toHaveText('Avis 5');
  await expect(heading).toBeFocused();
  await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
});

for (const width of [900, 1440]) {
  test(`no control moves once a space shows, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const rig = await open(page, personal, true, true);
    await expect(field(page)).toBeVisible();
    await openFirstReview(page);
    await page.keyboard.press('0');
    // GitHub does not answer: what the detail says of its reading is there from the first frame.
    const { release } = rig.holdRequest('personal');
    for (const [key, altKey] of [['1', true], ['0', false], ['1', true], ['0', false]] as const) {
      const [first, then] = await page.evaluate(async ([key, altKey]) => {
        const places = () =>
          [...document.querySelectorAll<HTMLElement>('main :is(button, a, input, textarea, summary, [data-item])')]
            .filter((el) => el.checkVisibility({ visibilityProperty: true }) && el.getClientRects().length)
            .map((el) => {
              const { left, top } = el.getBoundingClientRect();
              const name = el.getAttribute('aria-label') ?? el.textContent!.trim().slice(0, 40);
              return `${el.tagName} ${name} ${Math.round(left)},${Math.round(top)}`;
            });
        const shown = document.querySelector<HTMLElement>('main section[aria-label]:not([hidden])')!;
        document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { key, code: altKey ? `Digit${key}` : '', altKey, bubbles: true, cancelable: true }));
        for (let i = 0; i < 200 && !shown.hidden; i++) await Promise.resolve();
        const first = places();
        await new Promise((done) => setTimeout(done, 400));
        return [first, places()];
      }, [key, altKey] as const);
      expect(first.length, key).toBeGreaterThan(1);
      // A control may still arrive, like the message field. None that shows moves.
      expect(then, key).toEqual(expect.arrayContaining(first));
    }
    release();
  });
}
