import { test, expect, type Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import fixture from './board.json' with { type: 'json' };
import type { Failure, Snapshot, Target } from '../src/board';

type Read = (target: Target) => Snapshot | Failure | Promise<Snapshot | Failure>;

// Load the built assets offline and replace only Tauri's IPC entrypoint.
async function open(page: Page, read: Read) {
  await page.route('http://fleet.test/**', async route => {
    const path = new URL(route.request().url()).pathname;
    const asset = path === '/' ? '/index.html' : path;
    const contentType = asset.endsWith('.js') ? 'text/javascript'
      : asset.endsWith('.css') ? 'text/css' : 'text/html';
    await route.fulfill({ contentType, body: await readFile('dist' + asset) });
  });
  await page.exposeFunction('readSnapshot', read);
  await page.addInitScript(() => {
    const native = window as Window & typeof globalThis & {
      readSnapshot: Read;
      __TAURI_INTERNALS__: { invoke: (cmd: string, args: { target: Target }) => Promise<Snapshot> };
    };
    native.__TAURI_INTERNALS__ = {
      async invoke(cmd, { target }) {
        if (cmd !== 'snapshot') throw new Error('Unexpected command');
        const result = await native.readSnapshot(target);
        if (typeof result === 'string') throw result;
        return result;
      },
    };
  });
  await page.goto('http://fleet.test/');
}

test('prioritizes the open question and distinguishes own PRs and requested reviews', { tag: '@component' }, async ({ page }) => {
  await open(page, () => fixture);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(fixture.needsYou.questions.items[0].text);
  await expect(page.locator('dl div').first()).toHaveText('Mes PR3');
  await expect(page.locator('dt').last()).toHaveText('Reviews demandées');
  await expect(page.locator('dd').last()).toHaveText('1 parmi les 50 plus anciennes');
  await expect(page.getByRole('article').first()).toContainText('navigation');
  await expect(page.getByRole('button')).toHaveCount(1);
  await page.keyboard.press('Tab');
  await expect(page.getByRole('combobox')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('button')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('main')).toBeFocused();
  await expect(page.locator('img')).toHaveJSProperty('complete', true);
  expect(await page.locator('img').evaluate(img => img instanceof HTMLImageElement ? img.naturalWidth : 0)).toBeGreaterThan(0);
});

test('polling preserves the dated snapshot and scroll anchor through a restart', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 380, height: 480 });
  const first = structuredClone(fixture);
  first.threads.items = Array.from({ length: 25 }, (_, i) => ({
    ...fixture.threads.items[0], id: String(i), slug: 'sujet-' + i,
  }));
  const next = structuredClone(first);
  next.threads.items.unshift(fixture.threads.items[1]);
  next.at = '2026-12-12T08:13:00.000Z';
  let n = 0;
  await open(page, () => [first, 'offline' as const, next][Math.min(2, n++)]);
  const main = page.getByRole('main');
  const status = page.getByRole('status');
  await expect(status).toHaveText('Lecture seule');
  // Font metrics differ on CI. Exercise the extra line during an outage on every host.
  await page.addStyleTag({ content: '[data-part=status] [data-tone=warning] { flex-basis: 100% }' });
  await main.evaluate(el => { el.scrollTop = 470; });
  const position = () => page.getByRole('article').filter({ hasText: 'sujet-6' })
    .evaluate(el => el.getBoundingClientRect().top);
  const y = await position();
  await page.clock.fastForward(5100);
  await expect(status).toHaveText('Connexion interrompue');
  await expect(page.locator('[data-part=status] time')).toHaveAttribute('datetime', first.at);
  await expect(page.getByRole('article')).toHaveCount(25);
  expect(Math.abs((await position()) - y)).toBeLessThan(2);
  await page.clock.fastForward(10100);
  await expect(status).toHaveText('Lecture seule');
  await expect(page.locator('[data-part=status] time')).toHaveAttribute('datetime', next.at);
  await expect(page.getByRole('article')).toHaveCount(26);
  expect(Math.abs((await position()) - y)).toBeLessThan(2);
});

test('late response never replaces the selected source', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let complete!: (value: Snapshot) => void;
  const delayed = new Promise<Snapshot>(resolve => { complete = resolve; });
  const targets: Target[] = [];
  await open(page, t => {
    targets.push(t);
    return t === 'local' ? delayed : { ...fixture, paused: true, prs: null };
  });
  await expect.poll(() => targets).toEqual(['local']);
  await page.getByRole('combobox').selectOption('macbook-work');
  await expect(page.getByRole('status')).toHaveText('Fleet en pause');
  complete(fixture);
  // Give the old read a full polling cycle. A stale completion must not
  // start a second timer, even if the new source replaces its data again.
  await page.clock.fastForward(5100);
  await expect.poll(() => targets).toEqual(['local', 'macbook-work', 'macbook-work']);
  await expect(page.getByRole('button', { name: 'Actualiser' })).toBeEnabled();
  await page.clock.fastForward(5100);
  await expect.poll(() => targets).toEqual(['local', 'macbook-work', 'macbook-work', 'macbook-work']);
  await expect(page.getByRole('status')).toHaveText('Fleet en pause');
  await expect(page.getByText('Indisponible')).toHaveCount(2);
});

for (const [failure, message] of [
  ['incompatible', 'Version de Fleet incompatible'], ['refused', 'Accès refusé par Fleet'],
] as const) {
  test(failure + ' clears previous data and waits for an explicit retry', { tag: '@flow' }, async ({ page }) => {
    let calls = 0;
    await page.clock.install();
    await open(page, () => ++calls === 2 ? failure : fixture);
    await expect(page.getByRole('article')).toHaveCount(3);
    await page.getByRole('button', { name: 'Actualiser' }).click();
    await expect(page.getByRole('status')).toHaveText(message);
    await expect(page.getByRole('article')).toHaveCount(0);
    await page.clock.fastForward(60000);
    expect(calls).toBe(2);
    await page.getByText('Réessayer').click();
    await expect(page.getByRole('article')).toHaveCount(3);
  });
}

test('stale and incomplete data is explicit even on a narrow display', { tag: '@component' }, async ({ page }) => {
  await page.setViewportSize({ width: 350, height: 460 });
  const stale = structuredClone(fixture);
  stale.needsYou.questions.items = [];
  stale.sources[0].stale = true;
  stale.prs.read = 2;
  stale.threads.items[0].slug = 'x'.repeat(160);
  await open(page, () => stale);
  await expect(page.getByText(/actualiser · github/)).toBeVisible();
  await expect(page.getByText('2 PR lues sur 3.')).toBeVisible();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Dernier état connu');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(350);
});

test('a new note keeps the partly scrolled question visible', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 380, height: 420 });
  const next = structuredClone(fixture);
  next.threads.items.unshift({ ...fixture.threads.items[1], id: 'new', slug: 'récent' });
  let calls = 0;
  await open(page, () => ++calls === 1 ? fixture : next);
  await expect(page.getByRole('article')).toHaveCount(3);
  const main = page.getByRole('main');
  await main.evaluate(el => { el.scrollTop = 10; });
  await page.getByRole('button', { name: 'Actualiser' }).click();
  await expect(page.getByRole('article')).toHaveCount(4);
  expect(await main.evaluate(el => el.scrollTop)).toBe(10);
});

test('a busy daemon retains the snapshot and retries quickly', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let calls = 0;
  await open(page, () => ++calls === 2 ? 'unavailable' : fixture);
  const status = page.getByRole('status');
  await expect(status).toHaveText('Lecture seule');
  await page.clock.fastForward(5100);
  await expect(status).toHaveText('Relevé indisponible');
  await expect(page.locator('[data-part=status] time')).toHaveAttribute('datetime', fixture.at);
  await page.clock.fastForward(1100);
  await expect(status).toHaveText('Lecture seule');
});

test('oversized replies explain the limit instead of blaming SSH', { tag: '@component' }, async ({ page }) => {
  await open(page, () => 'tooLarge');
  await expect(page.getByRole('status')).toHaveText('Relevé trop volumineux');
  await expect(page.getByText(/16 Mio/)).toBeVisible();
});

test('the review sample never claims an exact GitHub total', { tag: '@component' }, async ({ page }) => {
  const cases: [number | null, string][] = [
    [0, '0 parmi les 50 plus anciennes'],
    [49, '49 parmi les 50 plus anciennes'],
    [50, '50+ · liste limitée aux 50 plus anciennes'],
    [null, 'Indisponible'],
  ];
  let count: number | null = 0;
  await open(page, () => ({
    ...fixture,
    prs: { ...fixture.prs, requests: count === null ? null : Array.from({ length: count }, (_, number) => ({ repo: 'a/b', number })) },
  }));
  const description = page.locator('dd').last();
  for (const [size, label] of cases) {
    count = size;
    if (size !== 0) await page.getByRole('button', { name: 'Actualiser' }).click();
    await expect(description).toHaveText(label);
  }
});

for (const name of ['Actualiser', 'Réessayer'] as const) {
  test(name + ' retains focus through a poll and ignores duplicate reads', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    let finish!: (value: Snapshot) => void;
    const pending = new Promise<Snapshot>(resolve => { finish = resolve; });
    let calls = 0;
    const retry = name === 'Réessayer';
    await open(page, () => {
      if (++calls === 1 && retry) return 'offline';
      return calls === 2 ? pending : fixture;
    });
    const button = page.getByRole('button', { name, exact: true });
    await button.focus();
    await page.clock.fastForward(retry ? 10100 : 5100);
    await expect.poll(() => calls).toBe(2);
    await expect(button).toBeFocused();
    await page.keyboard.press('Enter');
    finish(fixture);
    await expect(page.getByRole('status')).toHaveText('Lecture seule');
    await expect(page.getByRole('button', { name: 'Actualiser' })).toBeEnabled();
    expect(calls).toBe(2);
    if (retry) {
      await expect(page.getByRole('main')).toBeFocused();
    } else {
      await expect(button).toBeFocused();
      await page.keyboard.press('Enter');
      await expect.poll(() => calls).toBe(3);
    }
  });
}

test('recovery leaves focus on the source if the user moved there', { tag: '@flow' }, async ({ page }) => {
  let finish!: (value: Snapshot) => void;
  const pending = new Promise<Snapshot>(resolve => { finish = resolve; });
  let calls = 0;
  await open(page, () => ++calls === 1 ? 'refused' : pending);
  await page.getByRole('button', { name: 'Réessayer' }).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => calls).toBe(2);
  const source = page.getByRole('combobox');
  await source.focus();
  finish(fixture);
  await expect(page.getByRole('article')).toHaveCount(3);
  await expect(source).toBeFocused();
});

test('retry delays reset on recovery and when the failure class changes', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-01-01T10:00:00Z') });
  await page.clock.pauseAt(new Date('2026-01-01T10:01:00Z'));
  const busy = 'unavailable';
  const reads: (Failure | Snapshot)[] = [busy, busy, busy, busy, 'offline', busy, fixture, busy, fixture];
  let calls = 0;
  await open(page, () => reads[calls++]);
  const button = page.getByRole('button', { name: 'Actualiser' });
  await expect(page.getByRole('status')).toHaveText('Relevé indisponible');
  for (const delay of [1000, 2000, 4000, 8000, 10000, 1000, 5000, 1000]) {
    const before = calls;
    await page.clock.fastForward(delay - 1);
    expect(calls).toBe(before);
    await page.clock.fastForward(1);
    await expect.poll(() => calls, { timeout: 1500 }).toBe(before + 1);
    await expect(button).toBeEnabled();
  }
  await expect(page.getByRole('status')).toHaveText('Lecture seule');
});

test('switching a live source clears its snapshot and cancels its scheduled poll', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const targets: Target[] = [];
  let finish!: (value: Failure) => void;
  const remote = new Promise<Failure>(resolve => { finish = resolve; });
  await open(page, target => {
    targets.push(target);
    return target === 'local' ? fixture : remote;
  });
  await expect(page.getByRole('article')).toHaveCount(3);
  const source = page.getByRole('combobox');
  await source.selectOption('macbook-work');
  await expect(page.getByRole('status')).toHaveText('Connexion…');
  await expect(page.getByRole('article')).toHaveCount(0);
  await expect(page.locator('[data-part=status] time')).toHaveCount(0);
  await page.clock.fastForward(15000);
  finish('refused');
  await expect(page.getByRole('status')).toHaveText('Accès refusé par Fleet');
  expect(targets).toEqual(['local', 'macbook-work']);
  await source.selectOption('local');
  await expect(page.getByRole('article')).toHaveCount(3);
  expect(targets).toEqual(['local', 'macbook-work', 'local']);
});

for (const [failure, initial, button] of [
  ['unavailable', 1000, 'Actualiser'],
  ['offline', 10000, 'Réessayer'],
] as const) {
  test(button + ' restarts the retry delay after repeated failures', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-01-01T10:00:00Z') });
    await page.clock.pauseAt(new Date('2026-01-01T10:01:00Z'));
    let calls = 0;
    await open(page, () => ++calls === 4 ? fixture : failure);
    const retry = page.getByRole('button', { name: button });
    await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();
    await page.clock.fastForward(initial);
    await expect.poll(() => calls).toBe(2);
    await retry.click();
    await expect.poll(() => calls).toBe(3);
    await expect(retry).toBeEnabled();
    await page.clock.fastForward(initial - 1);
    expect(calls).toBe(3);
    await page.clock.fastForward(1);
    await expect(page.getByRole('status')).toHaveText('Lecture seule', { timeout: 1500 });
    expect(calls).toBe(4);
  });
}

test('a poll preserves user scrolling queued during anchor measurement', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 380, height: 480 });
  const board = structuredClone(fixture);
  board.threads.items = Array.from({ length: 25 }, (_, id) => ({
    ...fixture.threads.items[0], id: String(id),
  }));
  let calls = 0;
  await open(page, () => ({ ...board, paused: ++calls > 1 }));
  await expect(page.getByRole('status')).toHaveText('Lecture seule');
  const main = page.getByRole('main');
  const topBefore = await main.evaluate(el => el.getBoundingClientRect().top);
  await main.evaluate(el => {
    el.scrollTop = 470;
    // Schedule one scroll at the next microtask boundary after measuring
    // the viewport. A deferred commit would undo this user movement.
    const measure = el.getBoundingClientRect.bind(el);
    el.getBoundingClientRect = () => {
      el.getBoundingClientRect = measure;
      queueMicrotask(() => { el.scrollTop += 40; });
      return measure();
    };
  });
  await page.getByRole('button', { name: 'Actualiser' }).click();
  await expect(page.getByRole('status')).toHaveText('Fleet en pause');
  // Font metrics differ on CI: if the warning status wraps onto a second line,
  // anchor restoration shifts scrollTop by the header growth plus the +40 scroll.
  const shift = Math.round((await main.evaluate(el => el.getBoundingClientRect().top)) - topBefore);
  expect(await main.evaluate(el => el.scrollTop)).toBe(510 + shift);
});

test('hidden windows pause polling and resume once on return', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let reads = 0;
  await open(page, () => ({ ...fixture, at: new Date(1700000000000 + ++reads * 60000).toISOString() }));
  const time = page.locator('[data-part=status] time');
  await expect(time).toHaveAttribute('datetime', new Date(1700000060000).toISOString());
  const hidden = (value: boolean) => page.evaluate((value) => {
    Object.defineProperty(document, 'hidden', { value, configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  }, value);
  await hidden(true);
  await page.clock.fastForward(30000);
  expect(reads).toBe(1);
  await hidden(false);
  await expect(time).toHaveAttribute('datetime', new Date(1700000120000).toISOString());
  expect(reads).toBe(2);
});

test('manual retry joins a pending automatic retry and resets its delay', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-01-01T10:00:00Z') });
  await page.clock.pauseAt(new Date('2026-01-01T10:01:00Z'));
  let finish!: (failure: Failure) => void;
  const pending = new Promise<Failure>(resolve => { finish = resolve; });
  let calls = 0;
  await open(page, () => ++calls === 2 ? pending : calls === 1 ? 'offline' : fixture);
  const retry = page.getByRole('button', { name: 'Réessayer' });
  await expect(retry).toBeEnabled();
  await page.clock.fastForward(10000);
  await expect.poll(() => calls).toBe(2);
  await retry.click();
  await expect(retry).toBeDisabled({ timeout: 1500 });
  finish('offline');
  await expect(retry).toBeEnabled();
  await page.clock.fastForward(9999);
  expect(calls).toBe(2);
  await page.clock.fastForward(1);
  await expect(page.getByRole('status')).toHaveText('Lecture seule', { timeout: 1500 });
  expect(calls).toBe(3);
});

test(
  'S2.1 · limited board shows non-question verifications and refuses false all-clear on partial PR read',
  { tag: '@component' },
  async ({ page }) => {
    let phase: 'trust' | 'partial-empty' = 'trust';
    await open(page, () => {
      const snap: Snapshot = structuredClone(fixture);
      snap.needsYou.questions = { items: [], more: 0 };
      if (phase === 'trust') {
        snap.needsYou.trust = {
          items: [{ project: 'api' }, { project: 'web' }, { project: 'billing' }, { project: 'docs' }],
          more: 0,
        };
      } else {
        snap.prs!.read = 2;
        snap.prs!.total = 3;
      }
      return snap;
    });
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('api');
    await expect(page.getByText('3 autres en attente')).toBeVisible();
    await expect(page.getByText(/fleet control ou fleet topo/)).toBeVisible();
    await expect(page.getByText('Aucune décision en attente')).toHaveCount(0);

    phase = 'partial-empty';
    await page.getByRole('button', { name: 'Actualiser' }).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Dernier état connu');
    await expect(page.getByText('Aucune décision en attente')).toHaveCount(0);
  },
);
