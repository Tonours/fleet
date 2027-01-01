import { expect, test, type Browser, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { order } from './factory';
import { large } from './phone';
import { open } from './rig';

/**
 * P6 and P11 of docs/performance.md. SPEED_BUILDS lists builds as name=dist, separated by commas.
 * Their trials alternate, so a busy machine slows both sides alike.
 */
const builds = (process.env.SPEED_BUILDS ?? 'head=dist').split(',').map((build) => build.split('=') as [string, string]);
const TRIALS = 40;
/** Mean answer of `desktop-snapshot` on macbook-work, the 7 days before 2026-12-21. */
const SNAPSHOT_MS = 98;

/** What the owner reads first in each space, and how many of it fit a 1280x800 window. */
const CONTENT = {
  'Aujourd’hui': { selector: '[data-part=ask-decision] label:has(input:enabled)', count: 2 },
  'Ce qu’il fait pour toi': { selector: '[data-part=chief-page] [role=checkbox]', count: 1 },
};
type Content = { selector: string; count: number; text?: string };

declare global {
  interface Window {
    usable?: number;
    settled?: number;
    pressed?: HTMLElement;
    before?: boolean;
    detail?: string | null;
    first?: number;
    /** What the page has asked and waits for, and when it asked last. */
    reads: { open: number; begun: number };
    took: number[];
    drawn: () => boolean;
    after: (from: number, shown: () => boolean) => Promise<number>;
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
  if (el.matches('[role=checkbox]')) return el.getAttribute('aria-checked') === 'true';
  if (el.matches('button[data-item]')) return !!document.querySelector('section[aria-label="Ordre"]');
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

function report(name: string, samples: number[], least = 30) {
  expect(samples.length).toBeGreaterThanOrEqual(least);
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
  }, CONTENT['Aujourd’hui'] as Content);
  const adjust = (board: Reading) => {
    busy(board);
    if (probe) secondReview(board);
  };
  const now = Date.parse('2026-12-16T08:45:00Z');
  await open(page, adjust, true, true, {
    dist,
    snapshotMs: SNAPSHOT_MS,
    now,
    prepare(chat) {
      chat.factory.enabled = true;
      chat.factory.orders = Array.from({ length: 30 }, (_, i) =>
        order('o' + i, 'building', now, { title: 'Ordre ' + i }),
      );
    },
  });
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
  if (probe) expect(await page.evaluate(() => window.before), label + ' before the click').toBe(false);
  if (probe) await expect.poll(() => page.evaluate(() => window.chosen()), label).toBe(true);
  return page.evaluate(() => window.settled!);
}

test('P6 · opening and changing space', { tag: '@speed' }, async ({ browser }) => {
  test.setTimeout(900_000);
  const opened = builds.map((): number[] => []);
  const spaces = [['f', 'Ce qu’il fait pour toi'], ['0', 'Aujourd’hui']] as const;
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

/** Replies of this many KB, with the shapes that the agents write. The uneven ones go from a line to a long page. */
const uneven = [0.1, 6, 1, 20, 0.5, 12, 2, 0.1, 9, 4];
const SIZES = {
  '0 messages': [],
  '20 messages of 4 KB': Array<number>(20).fill(4),
  '20 uneven messages': [...uneven, ...uneven],
};
function reply(n: number, size: number) {
  let text = `Réponse ${n}.`;
  for (let i = 0; text.length < size * 1024; i++)
    text += `

## Étape ${n}.${i}

Le fil \`t${i}\` a terminé la **vérification** de atelier/portail#${100 + i}, voir https://github.com/atelier/portail/pull/${100 + i}.

- Premier point avec \`du code\` et une _nuance_
- Deuxième point : les droits sont relus par **deux** personnes

| Contrôle | État | Durée |
| --- | --- | --- |
| lint | vert | ${i} s |
| tests | vert | ${i * 3} s |

\`\`\`ts
export const step${n}_${i} = (input: string) => input.split('\\n').map((row) => row.trim());
\`\`\``;
  return text;
}

const slowed = Number(process.env.SPEED_CPU ?? 1);
const phone = !!process.env.SPEED_PHONE;
const delay = Number(process.env.SPEED_DELAY ?? 0);
const rounds = Number(process.env.SPEED_ROUNDS ?? 6);
/** Longer than the time between two reads of an answer that comes, in ms. */
const ENDED = 500;

for (const [size, sizes] of Object.entries(SIZES))
  test(`P11 · the conversation, ${size}`, { tag: '@speed' }, async ({ browser }) => {
    test.setTimeout(900_000);
    const times = builds.map((): Record<string, number[]> => ({}));
    for (let round = 0; round < rounds; round++)
      for (const i of round % 2 ? [...builds.keys()].reverse() : builds.keys()) {
        const keep = (what: string, ...all: number[]) => (times[i][what] ??= []).push(...all);
        const viewport = { width: 1280, height: 800 };
        const context = await browser.newContext(phone ? large : { viewport });
        const page = await context.newPage();
        const cdp = await context.newCDPSession(page);
        await cdp.send('Emulation.setCPUThrottlingRate', { rate: slowed });
        await cdp.send('Performance.enable');
        await page.addInitScript((messages) => {
          /** No message that shows is a blank. */
          window.drawn = () => {
            const main = document.querySelector('main');
            const all = document.querySelectorAll('[data-part=transcript] > article');
            if (!main || all.length < messages) return false;
            const { top, bottom } = main.getBoundingClientRect();
            return [...all].every((one) => {
              const at = one.getBoundingClientRect();
              return at.bottom <= top || at.top >= bottom || !!one.firstElementChild?.checkVisibility({ contentVisibilityAuto: true });
            });
          };
          /** Until the frame that shows it has been drawn. */
          window.after = (from, shown) =>
            new Promise((done) => {
              const check = () =>
                requestAnimationFrame(() => {
                  if (!shown() || !window.drawn()) return check();
                  const { port1, port2 } = new MessageChannel();
                  port1.onmessage = () => done(performance.now() - from);
                  port2.postMessage(null);
                });
              check();
            });
          window.took = [];
          addEventListener('keydown', async ({ timeStamp }) => window.took.push(await window.after(timeStamp, () => true)), { capture: true });
          void window.after(0, () => !!document.querySelector('[data-part=composer] textarea')).then((at) => (window.first = at));
        }, sizes.length);
        const rig = await open(page, busy, true, false, {
          dist: builds[i][1],
          snapshotMs: delay,
          prepare(chat) {
            sizes.forEach((size, n) =>
              chat.turns.push({
                operation: 'op' + n, conversation: 'global', previous: n, seq: n + 1, recipient: 'chief',
                message: 'Question ' + n, sent: n * 1000, state: 'answered', reply: reply(n, size), finished: n * 1000 + 500,
              }));
            const { handle } = chat;
            if (delay) chat.handle = ((query) => new Promise((done) => setTimeout(done, delay, handle(query)))) as typeof handle;
          },
        });
        await page.waitForFunction(() => window.first !== undefined);
        keep('first opening', await page.evaluate(() => window.first!));
        await page.evaluate(() => {
          type Invoke = (name: string, query: unknown) => Promise<unknown>;
          const { __TAURI_INTERNALS__: native } = window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } };
          const { invoke } = native;
          window.reads = { open: 0, begun: performance.now() };
          native.invoke = (name, query) => {
            window.reads.open++;
            window.reads.begun = performance.now();
            return invoke(name, query).finally(() => window.reads.open--);
          };
        });

        /** What the main thread does for one step, in ms. */
        const work = async (step: () => Promise<unknown>) => {
          const spent = async () => (await cdp.send('Performance.getMetrics')).metrics.find(({ name }) => name === 'TaskDuration')!.value * 1000;
          const from = await spent();
          await step();
          return (await spent()) - from;
        };
        /**
         * What the page has asked is answered and drawn, so none of it is counted in the next step. While an answer comes
         * the page asks every 350 ms, and never stops for longer: `quiet` is for once it has ended.
         */
        const rest = (quiet = 0) =>
          page.evaluate(async (quiet) => {
            const asks = () => window.reads.open > 0 || performance.now() - window.reads.begun < quiet;
            do {
              while (asks()) await new Promise((done) => setTimeout(done, 5));
              await window.after(0, () => true);
            } while (asks());
          }, quiet);
        /** The page reads again until its last message says it, and looks by itself: each question of the test costs it more than a frame. */
        const shows = (text: string) =>
          page.evaluate(async (text) => {
            const list = document.querySelector('[data-part=transcript]')!;
            await new Promise<void>((done) => {
              const says = () => list.querySelector(':scope > article:last-of-type')?.textContent?.includes(text);
              /** The app also reads by itself while an answer comes: the text can be there first. */
              if (says()) return done();
              const read = () => void document.dispatchEvent(new Event('visibilitychange'));
              const again = setInterval(read, 2000);
              const watch = new MutationObserver(() => {
                if (!says()) return;
                watch.disconnect();
                clearInterval(again);
                done();
              });
              watch.observe(list, { childList: true, characterData: true, subtree: true });
              read();
            });
            await window.after(0, () => true);
          }, text);
        const field = page.locator('[data-part=composer] textarea');
        await field.click();
        for (const key of 'unephrase') {
          const typed = await page.evaluate(() => window.took.length);
          await page.keyboard.press(key);
          await page.waitForFunction((typed) => window.took.length > typed, typed);
        }
        /** The first letter draws the button that sends. */
        keep('a key', ...(await page.evaluate(() => window.took)).slice(1));
        await field.fill('');

        await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).first().click();
        await expect(page.locator('section[aria-label="Ta PR"]')).toBeVisible();
        await page.keyboard.press('0');
        await expect(page.locator(phone ? '[data-part=composer]' : '[data-part=transcript]')).toBeVisible();

        const space = (spec: string, name: string) =>
          page.evaluate(([spec, name, phone]) => {
            const altKey = spec.startsWith('Alt+');
            const key = altKey ? spec.slice(4) : spec;
            const code = altKey && /^\d$/.test(key) ? `Digit${key}` : '';
            const from = performance.now();
            document.body.dispatchEvent(new KeyboardEvent('keydown', { key, code, altKey, bubbles: true }));
            const seen = phone ? '[data-part=composer]' : '[data-part=transcript]';
            return window.after(from, () => !!document.querySelector('nav [aria-current=page]')?.textContent?.startsWith(name) &&
              !!document.querySelector(seen)?.getClientRects().length === (name === 'Aujourd’hui'));
          }, [spec, name, phone] as const);
        for (let turn = 0; turn < 6; turn++) {
          await space('Alt+1', 'Affiner les droits');
          keep('back to Aujourd’hui', await space('0', 'Aujourd’hui'));
        }

        for (let turn = 0; turn < 6; turn++) {
          const size = phone ? [{ width: 915, height: 412 }, large.viewport] : [{ width: 1480, height: 800 }, viewport];
          const resized = page.evaluate(() => new Promise<number>((done) => addEventListener('resize', () => done(window.after(performance.now(), () => true)), { once: true })));
          await page.setViewportSize(size[turn % 2]);
          keep('a change of width', await resized);
        }

        await rest(ENDED);
        for (let turn = 0; sizes.length && turn < 6; turn++) {
          const n = 100 + turn;
          keep('a new message, main thread', await work(() => {
            rig.chat.turns.push({
              operation: 'op' + n, conversation: 'global', previous: n, seq: n + 1, recipient: 'chief',
              message: 'Question ' + n, sent: n * 1000, state: 'pending', reply: null, finished: null, live: { text: 'Je lis.', steps: [] },
            });
            return shows('Question ' + n);
          }));
          const live = rig.chat.turns.at(-1)!;
          /** The page asks for the answer every 350 ms: held, an earlier read would end inside a tick. */
          for (let tick = 0; !delay && tick < 2; tick++) {
            await rest();
            keep('a tick of the answer, main thread', await work(() => {
              live.live = { text: `${live.live!.text}\n\nEncore le passage ${tick} qui arrive.`, steps: [] };
              return shows(`passage ${tick} qui`);
            }));
          }
          Object.assign(live, { state: 'answered', reply: live.live!.text + '\n\nTerminé.', live: null, finished: n * 1000 + 500 });
          /** Its end is no part of the next one: once it shows, the page reads the whole conversation again. */
          await shows('Terminé.');
          await rest(ENDED);
        }
        await context.close();
      }
    const how = (phone ? ', phone' : '') + (slowed > 1 ? `, CPU ${slowed}x slower` : '') + (delay ? `, answers after ${delay} ms` : '');
    for (const what of Object.keys(times[0]))
      for (const [i, [build]] of builds.entries()) report(`P11 ${what}, ${size}${how}, ${build}`, times[i][what], rounds);
  });
