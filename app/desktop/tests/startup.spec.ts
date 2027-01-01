import { expect, test, type Page } from '@playwright/test';
import { hide, journal, open } from './rig';

const decision = (page: Page) => page.locator('[data-part=ask-decision]');

/** Records what the page asks the daemon, and what it shows by then. */
const watchReads = (page: Page) =>
  page.addInitScript(() => {
    const reads: { name: string; shown: string }[] = [];
    let internals: { invoke: (name: string, query: unknown) => Promise<unknown> };
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      get: () => internals,
      set(value: typeof internals) {
        internals = {
          invoke(name, query) {
            const request = (query as { request?: object }).request;
            const asked = request ? Object.keys(request).join() : name;
            const shown = document.querySelector('nav [aria-current]') ? 'board' : document.querySelector('main') ? 'waiting' : 'nothing';
            reads.push({ name: asked, shown });
            return value.invoke(name, query);
          },
        };
      },
    });
    Object.assign(window, { reads });
  });
const readsOf = (page: Page, name: string) =>
  page.evaluate(
    (name) => (window as unknown as { reads: { name: string; shown: string }[] }).reads.filter((r) => r.name === name),
    name,
  );

test('the first read is asked once, before the interface is drawn', { tag: '@flow' }, async ({ page }) => {
  await watchReads(page);
  const rig = await open(page, undefined, true, true);
  await expect(decision(page).first()).toBeVisible();
  expect(await readsOf(page, 'snapshot')).toEqual([{ name: 'snapshot', shown: 'nothing' }]);
  await rig.refresh();
  expect(await readsOf(page, 'snapshot')).toHaveLength(2);
});

test('the decision Fleet opens on is asked once, before it is drawn', { tag: '@flow' }, async ({ page }) => {
  await watchReads(page);
  await open(page, undefined, true, true);
  await expect(decision(page).getByRole('radio').first()).toBeVisible();
  expect(await readsOf(page, 'decision')).toEqual([{ name: 'decision', shown: 'waiting' }]);
});

test('a window that opens hidden reads nothing until it is shown', { tag: '@flow' }, async ({ page }) => {
  await watchReads(page);
  await page.addInitScript(() =>
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => true }),
  );
  await open(page, undefined, false, false, { drawn: false });
  await expect(page.getByRole('main')).toBeVisible();
  await page.waitForTimeout(300);
  expect(await readsOf(page, 'snapshot')).toEqual([]);
  await hide(page, false);
  await expect(page.locator('nav [aria-current]')).toBeVisible();
  expect(await readsOf(page, 'snapshot')).toHaveLength(1);
});

test('a first read that fails is told, and the next one is a new read', { tag: '@flow' }, async ({ page }) => {
  let reads = 0;
  const failures: string[] = [];
  page.on('pageerror', (error) => failures.push(error.message));
  await open(page, () => {
    if (++reads === 1) throw 'unavailable';
  }, false, false, { drawn: false });
  await expect(page.getByRole('main')).toContainText('le relevé n’est pas disponible');
  expect(reads).toBe(1);
  await page.getByRole('button', { name: 'Réessayer' }).click();
  await expect(page.locator('nav [aria-current]')).toBeVisible();
  expect(reads).toBe(2);
  expect(failures).toEqual([]);
});

test('a decision whose early read fails says so and can be read again', { tag: '@flow' }, async ({ page }) => {
  let refused = true;
  const rig = await open(page, undefined, true, true, {
    prepare(chat) {
      const handle = chat.handle.bind(chat);
      chat.handle = ((request: Parameters<typeof handle>[0]) =>
        refused && request.decision ? 'timeout' : handle(request)) as typeof chat.handle;
    },
  });
  await expect(decision(page).getByText('Lecture impossible. Ton brouillon est conservé.').first()).toBeVisible();
  await expect(decision(page).getByRole('radio')).toHaveCount(0);
  const calls = journal(rig.chat);
  refused = false;
  await rig.refresh();
  await expect(decision(page).getByRole('radio').first()).toBeVisible();
  expect(calls.filter((call) => call.decision).length).toBeGreaterThan(0);
});

test('a space left before the others are ready keeps its state', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    // The other spaces are drawn after a frame: this one never comes.
    window.requestAnimationFrame = () => 0;
  });
  await open(page, undefined, true, true);
  await page.locator('[data-part=day]').getByRole('button', { name: /Navigation mobile/ }).click();
  const detail = page.getByRole('region', { name: 'PR GitHub' });
  await expect(detail.getByRole('heading', { level: 1, name: 'Navigation mobile' })).toBeVisible();
  await page.keyboard.press('0');
  await expect(detail).toBeHidden();
  await page.locator('[data-tab]').filter({ hasText: 'Navigation mobile' }).click();
  await expect(detail.getByRole('heading', { level: 1, name: 'Navigation mobile' })).toBeVisible();
});
