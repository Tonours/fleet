import { expect, test, type Browser, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { open } from './rig';

/**
 * P6 of docs/performance.md. SPEED_BUILDS lists builds as name=dist, separated by commas.
 * Their trials alternate, so a busy machine slows both sides alike.
 */
const builds = (process.env.SPEED_BUILDS ?? 'head=dist').split(',').map((build) => build.split('=') as [string, string]);
const TRIALS = 40;
/** Mean answer of `desktop-snapshot` on macbook-work, the 7 days before 2026-12-21. */
const SNAPSHOT_MS = 98;

/** What the owner reads first in each space, and how many of it fit a 1280x800 window. */
const CONTENT = {
  Fleet: { selector: '[data-part=ask-decision] label:has(input:enabled)', count: 2 },
  'Mes PR': { selector: '[data-part=workspace] [data-item]', count: 8 },
  Reviews: { selector: '[data-part=workspace] [data-item]', count: 1, text: 'Corriger les exemples' },
};
type Content = { selector: string; count: number; text?: string };

declare global {
  interface Window {
    usable?: number;
    settled?: number;
    pressed?: HTMLElement;
    before?: boolean;
    detail?: string | null;
    reachable: (content: Content) => HTMLElement[] | undefined;
    chosen: () => boolean | undefined;
  }
}

/** The content, once enough of it is on screen and answers a click, not merely in the page. */
function reachable({ selector, count, text }: Content) {
  const found: HTMLElement[] = [];
  for (const el of document.querySelectorAll<HTMLElement>(selector)) {
    if (text && !el.textContent?.includes(text)) continue;
    if (el.matches(':disabled') || el.closest('[aria-busy=true]')) continue;
    const box = el.getBoundingClientRect();
    const hit = document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2);
    if (el.contains(hit) && el.checkVisibility({ opacityProperty: true })) found.push(el);
  }
  return found.length >= count ? found : undefined;
}

/** Whether the app took the click: a row opens or becomes the current one, a decision gets its answer. */
function chosen() {
  const el = window.pressed!;
  if (el.matches('summary')) return (el.parentElement as HTMLDetailsElement).open;
  return el.querySelector('input')?.checked ?? el.getAttribute('aria-current') === 'true';
}

/** Not the row a space selects by itself, so that only a click can choose it. */
function secondReview(board: Reading) {
  const requests = board.prs!.requests!;
  requests.push({ ...structuredClone(requests[0]), number: 43, title: 'Corriger les exemples du guide' });
}

/** As many rows as the owner has: 30 live threads, 30 open pull requests. */
function busy(board: Reading) {
  const rows = <T>(items: T[], change: (item: T, i: number) => T) =>
    Array.from({ length: 30 }, (_, i) => change(structuredClone(items[i % items.length]), i));
  board.threads.items = rows(board.threads.items, (thread, i) => ({ ...thread, id: 't' + i }));
  const group = board.prs!.groups![0];
  group.items = rows(group.items, (pr, i) => ({ ...pr, number: 100 + i }));
  board.prs!.total = board.prs!.read = 30;
}

function report(name: string, samples: number[]) {
  expect(samples.length).toBeGreaterThanOrEqual(30);
  const sorted = [...samples].sort((a, b) => a - b);
  const at = (rank: number) => sorted[Math.ceil(rank * sorted.length) - 1].toFixed(1);
  console.log(`| ${name} | ${samples.length} | ${at(0.5)} ms | ${at(0.95)} ms |`);
}

async function launch(browser: Browser, dist: string, probe: boolean) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  await page.addInitScript(`window.reachable = ${reachable}; window.chosen = ${chosen}`);
  await page.addInitScript((content) => {
    // The first frame that starts with the content on screen follows the one that painted it.
    const check = () => {
      const found = window.reachable(content);
      if (!found) return requestAnimationFrame(check);
      window.usable = performance.now();
      window.pressed = found[0];
      window.before = window.chosen();
      window.pressed.click();
    };
    requestAnimationFrame(check);
  }, CONTENT.Fleet as Content);
  const adjust = (board: Reading) => {
    busy(board);
    if (probe) secondReview(board);
  };
  await open(page, adjust, true, true, { dist, snapshotMs: SNAPSHOT_MS });
  await page.waitForFunction(() => window.usable !== undefined);
  // The click came at the measured moment: a list that only looked ready ignored it.
  expect(await page.evaluate(() => window.before), 'before the click').toBe(false);
  await expect.poll(() => page.evaluate(() => window.chosen())).toBe(true);
  await expect(page.locator('[data-part=ask-decision]').getByRole('button', { name: 'Continuer' })).toBeEnabled();
  await page.evaluate(() => (document.activeElement as HTMLElement).blur());
  return { context, page, opened: await page.evaluate(() => window.usable!) };
}

/**
 * From the key press to the first frame that shows the other space. A probe also
 * clicks the last item at the measured moment and requires its effect.
 */
async function change(page: Page, key: string, label: keyof typeof CONTENT, probe: boolean) {
  await page.evaluate(([name, content, probe]) => {
    window.settled = undefined;
    addEventListener(
      'keydown',
      (event) => {
        const check = () =>
          requestAnimationFrame(() => {
            const shown = document.querySelector('nav [aria-current=page]')?.textContent?.startsWith(name);
            const found = shown && window.reachable(content);
            if (!found) return check();
            const { port1, port2 } = new MessageChannel();
            port1.onmessage = () => {
              window.settled = performance.now() - event.timeStamp;
              window.detail = document.querySelector('[aria-label="Détail de la review"]')?.textContent;
              if (!probe) return;
              window.pressed = found.at(-1)!;
              window.before = window.chosen();
              window.pressed.click();
            };
            port2.postMessage(null);
          });
        check();
      },
      { once: true, capture: true },
    );
  }, [label, CONTENT[label], probe] as const);
  await page.keyboard.press(key);
  await page.waitForFunction(() => window.settled !== undefined);
  // Reviews opens on its first request: the list alone is not the space.
  if (label === 'Reviews') expect(await page.evaluate(() => window.detail), 'the open review').toContain('#42');
  if (probe) expect(await page.evaluate(() => window.before), label + ' before the click').toBe(false);
  if (probe) await expect.poll(() => page.evaluate(() => window.chosen()), label).toBe(true);
  if (probe && label === 'Mes PR') await expect(page.locator('summary[data-item]', { hasText: /#1[0-2]\d/ })).toHaveCount(30);
  if (probe && label === 'Reviews') await expect(page.getByLabel('Détail de la review')).toContainText('#43');
  return page.evaluate(() => window.settled!);
}

test('P6 · opening and changing space', { tag: '@speed' }, async ({ browser }) => {
  test.setTimeout(900_000);
  const opened = builds.map((): number[] => []);
  const spaces = [['p', 'Mes PR'], ['2', 'Reviews'], ['1', 'Fleet']] as const;
  const changed = builds.map(() => spaces.map((): number[] => []));
  // The first round warms the browser and the file cache, and proves that each space answers.
  for (let trial = 0; trial <= TRIALS; trial++)
    for (const [i, [, dist]] of builds.entries()) {
      const app = await launch(browser, dist, !trial);
      const times: number[] = [];
      for (const [key, label] of spaces) times.push(await change(app.page, key, label, !trial));
      await app.context.close();
      if (!trial) continue;
      opened[i].push(app.opened);
      times.forEach((time, space) => changed[i][space].push(time));
    }
  console.log('| Measure | n | p50 | p95 |\n|---|---|---|---|');
  for (const [i, [name]] of builds.entries()) {
    report(`P6 open to usable list, ${name}`, opened[i]);
    report(`P6 change space, ${name}`, changed[i].flat());
    for (const [space, [, label]] of spaces.entries()) report(`P6 change to ${label}, ${name}`, changed[i][space]);
  }
});
