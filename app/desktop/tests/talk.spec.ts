import { expect, test, type Locator, type Page } from '@playwright/test';
import { writeFile } from 'node:fs/promises';
import { afterWorkspaceResize, climb, drag, headline, journal, laidOut, lift, open, poll, roll, seedMessages, visit } from './rig';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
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
      const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 20) });
      if (width < 900) await page.locator('[data-part=open-exchange]').click();
      const turns = page.locator('[data-part=message]');
      await expect(turns).toHaveCount(20);

      /** The Chief headline stays pinned over its transcript, and the latest exchange is at the bottom. */
      const chiefHead = page.locator('#main-pane [data-part=opening] h1');
      await expect(chiefHead).toBeInViewport({ ratio: 1 });
      await expect(turns.last()).toBeInViewport();
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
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
      await poll(page);
      await expect(turns.last()).toContainText('Un tour venu d’ailleurs');
      await expect(page.getByText('Messages précédents')).toBeAttached();
      await expect(turns).toHaveCount(20);
      expect(Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
      await expect(turns.last()).not.toBeInViewport();
      await expect(composer(page)).toBeInViewport({ ratio: 1 });
      const bottom = await page.locator('[data-part=composer]').evaluate((el) => el.getBoundingClientRect().bottom);
      const mainBottom = await page.getByRole('main').evaluate((el) => el.getBoundingClientRect().bottom);
      expect(Math.abs(bottom - mainBottom)).toBeLessThan(1.5);
      // Nothing is under the field, at any width, but the bar of a phone.
      const bar = await page.getByRole('banner').evaluate((el) => el.getBoundingClientRect().top);
      expect(Math.abs(bottom - (width === 360 ? bar : height))).toBeLessThan(1.5);

      // Enter sends directly; Shift+Enter adds a newline.
      await composer(page).fill('Première ligne');
      await composer(page).press('Shift+Enter');
      await page.keyboard.type('Deuxième ligne');
      await expect(composer(page)).toHaveValue('Première ligne\nDeuxième ligne');
      await composer(page).press('Enter');
      await expect(turns.last()).toContainText('Première ligne\nDeuxième ligne');
      /** The view is at the end, from where the reader had scrolled up. */
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
      await expect(turns.last()).toBeInViewport({ ratio: 1 });
    },
  );

test('an older page reads down to the way back, above the opening on one page', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  // All of it is said after the opening.
  seedMessages(rig.chat, 25);
  await rig.refresh();
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(20);
  await page.getByRole('button', { name: 'Messages précédents' }).press('Enter');
  await expect(turns).toHaveCount(5);
  const back = page.getByRole('button', { name: 'Messages suivants' });
  /** How far the second one starts under the first one. */
  const under = (first: Locator, second: Locator) =>
    expect.poll(async () => (await second.boundingBox())!.y - (await first.boundingBox())!.y);
  await under(turns.last(), back).toBeGreaterThan(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.locator('[data-part=open-exchange]').click();
  await page.getByRole('button', { name: 'Messages précédents' }).press('Enter');
  await expect(turns).toHaveCount(5);
  await under(page.locator('#main-pane [data-part=opening] h1'), back).toBeGreaterThan(0);
  await under(turns.last(), back).toBeGreaterThan(0);
});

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

/** The page keeps the last twenty exchanges: the oldest one leaves as another comes. */
async function full(page: Page, up = 0) {
  await laidOut(page);
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 24) });
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(20);
  await expect(page.locator('[data-part=return]')).toBeAttached();
  await view(page, 1e6);
  if (up) await view(page, (await view(page)) - up);
  return { rig, turns };
}

for (const [from, up] of [['the end', 0], ['far above it', 600]] as const)
  test(`what is sent in a full conversation leads down to it, from ${from}`, { tag: '@flow' }, async ({ page }) => {
    const { turns } = await full(page, up);
    await composer(page).fill('Classe le dossier.');
    await composer(page).press('Enter');
    await expect(turns.first()).toContainText('Tour 5');
    await expect(turns.last()).toContainText('Classe le dossier.');
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

test('a reader just above the end of a full conversation stays there as an exchange comes', { tag: '@flow' }, async ({ page }) => {
  const { rig, turns } = await full(page, 100);
  const read = turns.filter({ hasText: 'Tour 22' });
  const { y } = (await read.boundingBox())!;
  seedMessages(rig.chat, 25);
  await rig.refresh();
  await expect(turns.first()).toContainText('Tour 5');
  expect((await read.boundingBox())!.y).toBeCloseTo(y, 0);
});

/** A reply, as `climb` finds the last one. */
const reply = '[data-part=message]';

test('an owner who goes up slowly while a reply is written stays there, until they are back at its end', { tag: '@flow' }, async ({ page }) => {
  await full(page);
  const main = page.getByRole('main');
  for (const [rest, busy] of [[700, 0], [0, 0], [0, 600], [700, 600]]) {
    expect(await climb(main, reply, [2, 1], { rest, busy }), `a rest of ${rest} ms, busy for ${busy} ms`).toEqual({ by: 12, left: 12 + 2 * 28 });
    await roll(main, 60, 5);
  }
  expect(await climb(main, reply, [0])).toEqual({ by: -28, left: 0 });
});

for (const busy of [0, 600])
  test(`a key that leads up while a reply is written goes all its way${busy ? ', in a busy window' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await full(page);
    expect(await lift(page.getByRole('main'), reply, [0, 1, 9, 30, 60], { busy })).toEqual({ by: 100, left: 100 + 5 * 28 });
  });

test('a key that leads up another box does not leave the reply', { tag: '@flow' }, async ({ page }) => {
  await full(page);
  expect(await lift(page.getByRole('main'), reply, [0])).toEqual({ by: -28, left: 0 });
});

test('a wheel that turns back by one notch as it stops does not leave the reply', { tag: '@flow' }, async ({ page }) => {
  await full(page);
  expect((await climb(page.getByRole('main'), reply, [1])).left).toBe(0);
});

test('a wheel turned up where all shows does not leave the reply', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 1) });
  await expect(page.locator(reply)).toHaveCount(1);
  expect(await fromEnd(page)).toBe(0);
  const seen = await climb(page.getByRole('main'), reply, [2], { line: 1500 });
  expect(seen.by).toBeLessThan(-500);
  expect(seen.left).toBe(0);
});

test('what comes at the end leaves alone a page that is read above', { tag: '@flow' }, async ({ page }) => {
  await full(page, 600);
  /** On a Mac, a page told to stay where it is ends the scroll that a key has begun. */
  const told = await page.getByRole('main').evaluate(async (el, reply) => {
    const { get, set } = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!;
    let told = 0;
    Object.defineProperty(el, 'scrollTop', { configurable: true, get, set: (to) => (told++, set!.call(el, to)) });
    [...el.querySelectorAll<HTMLElement>(reply)].at(-1)!.style.paddingBottom = '90px';
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    return told;
  }, reply);
  expect(told).toBe(0);
});

test('a reader at the end follows an exchange that is shorter than the one that leaves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, {
    prepare: (chat) => {
      seedMessages(chat, 20);
      Object.assign(chat.turns[0], { state: 'answered', reply: 'Un passage de plus.\n\n'.repeat(20), finished: Date.now() });
    },
  });
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(20);
  await expect(turns.first()).toContainText('Un passage de plus.');
  await view(page, 1e6);
  seedMessages(rig.chat, 21);
  await rig.refresh();
  await expect(turns.last()).toContainText('Tour 20');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

test('a reply that ends shows to its last line as its steps fold', { tag: '@flow' }, async ({ page }) => {
  const { rig, turns } = await full(page);
  const steps = [1, 2, 3, 4, 5, 6].map((n) => ({ id: `s${n}`, kind: 'tool' as const, title: `$ étape ${n}`, status: 'done' as const }));
  const last = rig.chat.turns.at(-1)!;
  Object.assign(last, { state: 'pending', reply: null, finished: null, live: { text: 'Je regarde.', steps } });
  await rig.refresh();
  await expect(turns.last()).toContainText('étape 6');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  Object.assign(last, { state: 'answered', reply: 'Je regarde.' + '\n\nUn passage de plus.'.repeat(3), finished: Date.now(), live: null, steps });
  await rig.refresh();
  await expect(turns.last()).toContainText('Un passage de plus.');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

test('a reader at the end keeps the last answer above a field that grows', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 12);
  await rig.refresh();
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  const height = async () => (await page.locator('[data-part=composer]').boundingBox())!.height;
  const before = await height();
  await composer(page).fill('Première ligne\nDeuxième ligne\nTroisième ligne');
  await expect.poll(height).toBeGreaterThan(before);
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

for (const what of ['a field', 'an answer'])
  test(`a reader at the end follows ${what} that grows before the browser tells of the scroll`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, clock(), true, true);
    seedMessages(rig.chat, 12);
    await rig.refresh();
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    await composer(page).focus();
    /** All in one task, as when a frame comes late: the scroll to the end is told once the page has grown under it. */
    const grown = await page.getByRole('main').evaluate((main, field) => {
      main.scrollTop = 0;
      main.scrollTop = main.scrollHeight;
      const before = main.scrollHeight;
      if (field) document.execCommand('insertText', false, 'Première ligne\nDeuxième ligne\nTroisième ligne');
      else [...main.querySelectorAll<HTMLElement>('[data-part=message]')].at(-1)!.style.paddingBottom = '60px';
      return main.scrollHeight - before;
    }, what === 'a field');
    /** Two more lines of the field, 22 px each. */
    expect(grown).toBeGreaterThanOrEqual(44);
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

for (const way of ['down', 'up'])
  test(`a reader who jumps ${way} stays there when a message grows before the browser tells of the scroll`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, clock(), true, true);
    seedMessages(rig.chat, 12);
    await rig.refresh();
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    const moved = await page.getByRole('main').evaluate(async (main, down) => {
      const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const rows = [...main.querySelectorAll('[data-part=message]')];
      main.scrollTop = down ? 0 : main.scrollHeight;
      await frames();
      /** The jump, then what an update does: all in one task, as when a frame comes late. */
      rows[6].scrollIntoView({ block: 'start' });
      const { top } = rows[6].getBoundingClientRect();
      const more = document.createElement('p');
      more.style.height = '150px';
      rows[0].append(more);
      await frames();
      return rows[6].getBoundingClientRect().top - top;
    }, way === 'down');
    expect(Math.abs(moved)).toBeLessThan(1);
  });

/** Too low to pin the field: it scrolls with the page, and leaves the view with the caret in it. */
const low = { width: 1280, height: 420 };

async function onePage(page: Page, size = low) {
  await page.setViewportSize(size);
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const turns = page.locator('[data-part=message]');
  await expect(turns).toHaveCount(12);
  await expect(page.locator('[data-part=return]')).toBeAttached();
  return { ...rig, turns };
}

test('a reader who left the field, but for its edge, stays there when a message comes', { tag: '@flow' }, async ({ page }) => {
  const { chat, turns } = await onePage(page);
  await composer(page).click();
  await composer(page).evaluate((field) => {
    const main = field.closest('main')!;
    main.scrollTop += field.getBoundingClientRect().top + 10 - main.getBoundingClientRect().bottom;
  });
  await expect(composer(page)).toBeInViewport();
  await expect(composer(page)).not.toBeInViewport({ ratio: 0.5 });
  const read = turns.nth(11);
  const y = (await read.boundingBox())!.y;
  seedMessages(chat, 13);
  await poll(page);
  await expect(turns).toHaveCount(13);
  await expect(composer(page)).toBeFocused();
  expect((await read.boundingBox())!.y).toBeCloseTo(y, 0);
});

test('a reader who jumps from the caret to a message, and back, stays there when another grows before the browser tells of the scroll', { tag: '@flow' }, async ({ page }) => {
  await onePage(page);
  await composer(page).click();
  const [message, caret] = await page.getByRole('main').evaluate(async (main) => {
    const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const rows = [...main.querySelectorAll('[data-part=message]')];
    /** The jump, then what an update does: all in one task, as when a frame comes late. */
    const moved = async (to: Element) => {
      to.scrollIntoView({ block: 'nearest' });
      const { top } = to.getBoundingClientRect();
      const more = document.createElement('p');
      more.style.height = '150px';
      rows.at(-1)!.append(more);
      await frames();
      return to.getBoundingClientRect().top - top;
    };
    await frames();
    return [await moved(rows[6]), await moved(document.activeElement!)];
  });
  expect(message).toBeCloseTo(0, 0);
  expect(caret).toBeCloseTo(0, 0);
});

test('what was sent leads to the end when the browser tells late that the field got shorter', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const { ResizeObserver: Told } = window;
    window.ResizeObserver = class extends Told {
      constructor(tell: ResizeObserverCallback) {
        super((sizes, one) => void setTimeout(() => tell(sizes, one), 400));
      }
    };
  });
  const { chat, turns } = await onePage(page, { width: 900, height: 720 });
  const { handle } = chat;
  chat.handle = (q) => {
    const answer = handle(q);
    if (q.message) Object.assign(chat.turns.at(-1)!, { state: 'pending', live: { text: 'Je regarde.', steps: [] } });
    return answer;
  };
  await composer(page).fill('Classe le dossier.\nPréviens-moi.');
  await page.waitForTimeout(900);
  await composer(page).press('Enter');
  await expect(turns.last()).toContainText('Je regarde.');
  await page.waitForTimeout(900);
  expect(await fromEnd(page)).toBeLessThan(2);
});

for (const size of [low, { width: 900, height: 720 }])
  test(`what was sent leads to the end, and a long reply is followed there, on one page of ${size.height} px`, { tag: '@flow' }, async ({ page }) => {
    const { chat, turns } = await onePage(page, size);
    const { handle } = chat;
    const reply = { text: 'Je regarde.', steps: [] };
    chat.handle = (q) => {
      const answer = handle(q);
      if (q.message) Object.assign(chat.turns.at(-1)!, { state: 'pending', live: reply });
      return answer;
    };
    const last = turns.last();
    await composer(page).fill('Classe le dossier.\nPréviens-moi.');
    await composer(page).press('Enter');
    await expect(last).toContainText('Je regarde.');
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    reply.text += '\n\nUn passage de plus.'.repeat(40);
    await expect(last).toContainText('Un passage de plus.');
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

/** Where the view is once the page is drawn, after a scroll if there is one. */
const view = (page: Page, to?: number) =>
  page.getByRole('main').evaluate(async (el, to) => {
    if (to !== undefined) el.scrollTop = to;
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    return el.scrollTop;
  }, to);

/** What is sent shows with the next reading of the conversation. It waits for what the owner does `meanwhile`. */
async function sent<T>(page: Page, { chat, holdRequest }: Awaited<ReturnType<typeof open>>, meanwhile: () => Promise<T>) {
  const turns = page.locator('[data-part=message]');
  const before = await turns.count();
  const reading = holdRequest('conversation');
  await composer(page).fill('Classe le dossier.');
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('');
  const done = await meanwhile();
  reading.release(chat.handle({ conversation: { epoch: 'test', conversation: 'global' } }));
  await expect(turns).toHaveCount(before + 1);
  return done;
}

for (const [way, leads] of [
  ['up', false],
  ['up, before the browser tells of the scroll,', false],
  ['up and back', true],
] as const)
  test(`an owner who goes ${way} before what they sent shows ${leads ? 'is led to it' : 'stays there'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await onePage(page, { width: 900, height: 720 });
    if (way.includes('before'))
      await page.evaluate(() => addEventListener('scroll', (told) => told.stopImmediatePropagation(), { capture: true }));
    const place = await sent(page, rig, async () => {
      const up = await view(page, 200);
      return leads ? view(page, 1e6) : up;
    });
    if (leads) await expect(rig.turns.last()).toBeInViewport({ ratio: 1 });
    else expect(await view(page)).toBe(place);
  });

for (const [where, size, leads] of [
  ['beside the day', { width: 900, height: 720 }, true],
  ['beside the conversation', { width: 1280, height: 900 }, true],
] as const)
  test(`an owner who goes to what waits ${where} before what they sent shows ${leads ? 'is led to it' : 'stays there'}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(size);
    const rig = await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 12) });
    const main = page.getByRole('main');
    const turns = page.locator('[data-part=message]');
    await expect(turns).toHaveCount(12);
    await expect(page.locator('[data-part=return]')).toBeAttached();
    await view(page, 0);
    const place = await sent(page, rig, async () => {
      await main.focus();
      await main.press('0');
      return view(page);
    });
    if (leads) await expect(turns.last()).toBeInViewport({ ratio: 1 });
    else expect(await view(page)).toBe(place);
  });

for (const [what, pending, width] of [
  ['leaves at once', false, 1280],
  ['waits for the Chief', true, 1280],
  ['leaves at once', false, 900],
  ['waits for the Chief', true, 900],
] as const)
  test(`a message that ${what} leads down to the end, from far above it, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 720 });
    const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
    const turns = page.locator('[data-part=message]');
    await expect(turns).toHaveCount(12);
    const last = rig.chat.turns.at(-1)!;
    if (pending) {
      Object.assign(last, { state: 'pending', reply: null, finished: null });
      await rig.refresh();
      await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
    }
    await view(page, 0);
    expect(await fromEnd(page)).toBeGreaterThan(200);
    await composer(page).fill('Classe le dossier.');
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    /** On one page what waits is the end, until the message is there. */
    if (width < 1200) await expect(headline(page)).toBeInViewport({ ratio: 1 });
    else await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    if (pending) Object.assign(last, { state: 'answered', reply: 'Terminé', finished: Date.now() });
    await rig.refresh();
    await expect(turns.last()).toContainText('Classe le dossier.');
    await expect(turns.last()).toBeInViewport();
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

for (const [what, again, busy] of [
  ['does not leave its answer', false, false],
  ['does not leave its answer in a busy window', false, true],
  ['gives way to a new one', true, false],
  ['gives way to a new one that comes at once', true, false],
] as const)
  test(`a scroll that ends by itself after a message is sent ${what}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
    const main = page.getByRole('main');
    const turns = page.locator('[data-part=message]');
    await expect(turns).toHaveCount(12);
    await composer(page).fill('Classe le dossier.');
    const rolls = roll(main, -60, 40, busy);
    await expect.poll(() => fromEnd(page)).toBeGreaterThan(100);
    await composer(page).press('Enter');
    await rolls;
    await expect(turns).toHaveCount(13);
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    if (again) {
      /** The fingers come back to the trackpad. */
      if (!what.endsWith('at once')) await page.waitForTimeout(200);
      await roll(main, -80, 4);
    }
    Object.assign(rig.chat.turns.at(-1)!, { state: 'answered', reply: 'Un passage de plus.\n\n'.repeat(40), finished: Date.now() });
    await rig.refresh();
    await expect(turns.last()).toContainText('Un passage de plus.');
    if (again) expect(await fromEnd(page)).toBeGreaterThan(200);
    else await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

test('the scroll bar moves the page while a scroll still ends', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await composer(page).fill('Classe le dossier.');
  const rolls = roll(main, -60, 20);
  await expect.poll(() => fromEnd(page)).toBeGreaterThan(100);
  await composer(page).press('Enter');
  await rolls;
  await drag(main, -40, 15);
  expect(await fromEnd(page)).toBeGreaterThan(300);
});

test('one short move of the scroll bar right after a scroll stays', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await composer(page).fill('Classe le dossier.');
  const rolls = roll(main, -60, 70);
  await expect.poll(() => fromEnd(page)).toBeGreaterThan(100);
  await composer(page).press('Enter');
  await rolls;
  await drag(main, -55, 1);
  await page.waitForTimeout(200);
  expect(await fromEnd(page)).toBeGreaterThan(50);
});

test('the scroll bar moves the page before the last step of a scroll does', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await composer(page).fill('Classe le dossier.');
  const rolls = roll(main, -60, 20);
  await expect.poll(() => fromEnd(page)).toBeGreaterThan(100);
  await composer(page).press('Enter');
  await rolls;
  /** The wheel asks for its next 8 px. The bar moves the page by 45 px, and only then does the page do what the wheel asked. */
  await main.evaluate((el) => el.dispatchEvent(new WheelEvent('wheel', { deltaY: -8, bubbles: true })));
  await drag(main, -45, 1);
  await main.evaluate((el) => { el.scrollTop -= 8; });
  await page.waitForTimeout(200);
  expect(await fromEnd(page)).toBeGreaterThan(50);
});

test('a scroll that ends by itself leaves the request in view, once a message waits under it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  Object.assign(rig.chat.turns.at(-1)!, { state: 'pending', reply: null, finished: null });
  await rig.refresh();
  await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
  await composer(page).fill('Classe le dossier.');
  /** The key comes with the first step. */
  await main.evaluate((el) =>
    el.addEventListener('wheel', () => document.querySelector('form')!.requestSubmit(), { once: true }));
  const place = await view(page);
  await roll(main, -60, 30);
  await expect(composer(page)).toHaveValue('');
  expect(await fromEnd(page)).toBeLessThan(2);
  expect(await view(page)).toBeGreaterThanOrEqual(place);
});

test('a message refused while the page scrolls does not hold it back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await composer(page).fill('x'.repeat(7900));
  const saving = rig.holdRequest('save_attachments');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  /** The key comes with the first step: the view still follows the end. */
  await main.evaluate((el) =>
    el.addEventListener('wheel', () => document.querySelector('form')!.requestSubmit(), { once: true }));
  const rolled = roll(main, -30, 30);
  await expect.poll(saving.waiting).toBe(true);
  /** It fitted, but for a path this long. */
  saving.release([{ name: 'notes.txt', mime: 'text/plain', size: 1, path: '/' + 'x'.repeat(400) }]);
  await rolled;
  await expect(page.getByText('Message trop long, 8 Ko au plus.')).toBeVisible();
  expect(await fromEnd(page)).toBeGreaterThan(150);
});

test('a message too long for its file waits with it, and leaves the reader where they are', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  const long = 'x'.repeat(8 * 1024);
  const send = page.getByRole('button', { name: 'Envoyer', exact: true });
  await composer(page).fill(long);
  await expect(send, 'it fits alone').toBeEnabled();
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await expect(page.getByText(/^\d+ caractères de trop, 8 Ko au plus$/)).toBeVisible();
  await expect(send).toBeDisabled();
  await view(page, 0);
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue(long);
  expect(await page.getByRole('main').evaluate((el) => el.scrollTop)).toBeLessThan(2);
  await page.getByRole('button', { name: 'Retirer notes.txt' }).click();
  await expect(send).toBeEnabled();
  expect(rig.attachmentsSaved).toEqual([]);
});

test('what is typed while a message leaves with its file is counted without it', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await composer(page).fill('Lis ces notes.');
  const sending = rig.holdRequest('message');
  await composer(page).press('Enter');
  await expect.poll(sending.waiting).toBe(true);
  await expect(composer(page)).toHaveValue('');
  await composer(page).fill('a'.repeat(8 * 1024 + 1));
  await expect(page.getByText(/de trop/)).toHaveText('1 caractère de trop, 8 Ko au plus');
});

test('an owner who goes up while their file is kept stays there', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await composer(page).fill('Lis ces notes.');
  const saving = rig.holdRequest('save_attachments');
  await composer(page).press('Enter');
  await expect.poll(saving.waiting).toBe(true);
  await view(page, 300);
  saving.release([{ name: 'notes.txt', mime: 'text/plain', size: 1, path: '/tmp/notes.txt' }]);
  await expect(composer(page)).toHaveValue('');
  expect(await view(page)).toBeCloseTo(300, 0);
});

for (const ends of ['', 'keydown', 'pointerdown'])
  test(`a scroll that ends by itself while a file is kept does not leave the message${ends && `, even with a ${ends}`}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
    const main = page.getByRole('main');
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
    await composer(page).fill('Lis ces notes.');
    const saving = rig.holdRequest('save_attachments');
    const rolls = roll(main, -60, 40);
    await expect.poll(() => fromEnd(page)).toBeGreaterThan(100);
    await composer(page).press('Enter');
    await rolls;
    /** The first key of the next message, or a press: it asks for no other place. */
    if (ends) await main.dispatchEvent(ends);
    await expect.poll(saving.waiting).toBe(true);
    /** Longer than a scroll lasts after its last step. */
    await page.waitForTimeout(1100);
    expect(await fromEnd(page)).toBeGreaterThan(200);
    saving.release([{ name: 'notes.txt', mime: 'text/plain', size: 1, path: '/tmp/notes.txt' }]);
    await expect(composer(page)).toHaveValue('');
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  });

test('an owner who goes up as they send is led to what they sent', { tag: '@flow' }, async ({ page }) => {
  const rig = await onePage(page, { width: 900, height: 720 });
  /** The browser tells of the scroll a frame after the key. */
  await page.evaluate(() =>
    addEventListener('keydown', () => { document.querySelector('main')!.scrollTop = 200; }, { capture: true, once: true }));
  await sent(page, rig, () => view(page));
  await expect(rig.turns.last()).toBeInViewport({ ratio: 1 });
});

test('an owner who goes up as they send a file is led to it, though they press the page meanwhile', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await page.locator('input[type=file]').setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('x') });
  await composer(page).fill('Lis ces notes.');
  const saving = rig.holdRequest('save_attachments');
  /** The browser tells of the scroll a frame after the key, and the press comes sooner. */
  await page.evaluate(() => {
    const main = document.querySelector('main')!;
    addEventListener('keydown', () => { main.scrollTop = 200; }, { capture: true, once: true });
    addEventListener('keydown', () => main.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })), { once: true });
  });
  await composer(page).press('Enter');
  await expect.poll(saving.waiting).toBe(true);
  expect(await view(page)).toBe(200);
  saving.release([{ name: 'notes.txt', mime: 'text/plain', size: 1, path: '/tmp/notes.txt' }]);
  await expect(composer(page)).toHaveValue('');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
});

for (const [what, from, to] of [['come', 479, 480], ['leave', 480, 479]] as const)
  test(`a reader who jumps as the columns ${what} stays there`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: from });
    await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    await expect(page.locator('[data-part=return]')).toBeAttached();
    const jump = await page.getByRole('main').evaluateHandle(async (main) => {
      const frames = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const row = main.querySelectorAll('[data-part=message]')[2];
      /** What has the keyboard in the opening would show on in the new room. */
      (document.activeElement as HTMLElement).blur();
      main.scrollTop = main.scrollHeight - main.clientHeight - 240;
      await frames();
      return {
        moved: new Promise<number>((done) => {
          addEventListener('resize', async () => {
            /** The jump, then what an update does: the page is told of it before the scroll. */
            row.scrollIntoView({ block: 'start' });
            const { top } = row.getBoundingClientRect();
            main.querySelector('[data-part=workspace]')!.append('');
            await frames();
            done(row.getBoundingClientRect().top - top);
          }, { once: true });
        }),
      };
    });
    await page.setViewportSize({ width: 1280, height: to });
    expect(Math.abs(await jump.evaluate(({ moved }) => moved))).toBeLessThan(1);
  });

for (const height of [420, 900])
  test(`a reader back at the end follows what comes in the same frame, and a text without room moves nobody, in a window of ${height} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height });
    const rig = await open(page, clock(), true, true);
    seedMessages(rig.chat, 12);
    await rig.refresh();
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    for (const [what, up] of [['a message', 0], ['an image', 0], ['an image that goes', 0], ['a text without room', 40]] as const) {
      /**
       * Two tasks, the scroll then what comes. It says whether both came in one frame, which is what this test needs,
       * and starts again when one falls between them. That is no result: where the reader is then is asserted below.
       */
      const together = () => page.getByRole('main').evaluate(async (main, [what, up]) => {
        const settled = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        const task = () => new Promise((done) => {
          const { port1, port2 } = new MessageChannel();
          port1.onmessage = done;
          port2.postMessage(null);
        });
        const box = (height: number) => {
          const el = document.createElement('div');
          el.style.height = `${height}px`;
          return el;
        };
        const last = [...main.querySelectorAll('[data-part=message]')].at(-1)!;
        const image = box(what === 'an image that goes' ? 60 : 0);
        last.append(image);
        /** The app hears of a message or a text at once. Of an image it hears the size, after the scroll. */
        const comes = {
          'a message': () => last.append(box(60)),
          'an image': () => (image.style.height = '60px'),
          'an image that goes': () => (image.style.height = '0'),
          'a text without room': () => last.append(''),
        };
        main.scrollTop = up ? main.scrollHeight : 0;
        await settled();
        await task();
        let told = false;
        main.addEventListener('scroll', () => (told = true), { once: true });
        main.scrollTop = main.scrollHeight - main.clientHeight - up;
        await task();
        comes[what]();
        const same = !told;
        await settled();
        // An end that came nearer is still the end: what comes next is followed.
        if (what === 'an image that goes') last.append(box(60));
        await settled();
        return same;
      }, [what, up] as const);
      await expect.poll(together).toBe(true);
      await expect.poll(() => fromEnd(page), what).toBeCloseTo(up, 0);
    }
  });

for (const width of [900, 1280])
  for (const when of ['before the view leaves', 'on its way', 'as it gets there'])
    test(`the view goes to the end, and on to what comes ${when}, ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 720 });
      const rig = await open(page, clock(), true, true);
      seedMessages(rig.chat, 14);
      await rig.refresh();
      await expect(page.locator('[data-part=message]')).toHaveCount(14);
      const main = page.getByRole('main');
      await main.focus();
      await main.evaluate(async (el, when) => {
        const task = () => new Promise((done) => {
          const { port1, port2 } = new MessageChannel();
          port1.onmessage = done;
          port2.postMessage(null);
        });
        const comes = () => {
          const more = document.createElement('p');
          more.style.height = '120px';
          [...el.querySelectorAll('[data-part=message]')].at(-1)!.append(more);
        };
        el.scrollTop = 0;
        await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
        await task();
        /** The browser takes some frames for one key, and goes where the page ended when it was pressed. */
        if (when === 'before the view leaves') el.addEventListener('keydown', () => void task().then(comes), { once: true });
        else if (when === 'on its way') el.addEventListener('scroll', comes, { once: true });
        else {
          /** What a flick does as a frame comes late: it goes to the end that shows, and the page has just grown. */
          const drawn = el.scrollHeight - el.clientHeight;
          el.dispatchEvent(new WheelEvent('wheel', { deltaY: 120 }));
          comes();
          await null;
          el.scrollTop = drawn;
        }
      }, when);
      if (when !== 'as it gets there') await page.keyboard.press('End');
      await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    });

test('End follows a reply even when one scroll step passes its old end', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 14) });
  await expect(page.locator('[data-part=message]')).toHaveCount(14);
  const main = page.getByRole('main');
  await main.focus();
  for (const action of ['wheel', 'End then click', 'End']) {
    const gap = await main.evaluate(async (el, action) => {
      const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const end = () => el.scrollHeight - el.clientHeight;
      el.scrollTop = 0;
      await drawn();
      if (action === 'wheel') el.dispatchEvent(new WheelEvent('wheel', { deltaY: 120 }));
      else el.dispatchEvent(new KeyboardEvent('keydown', { key: 'End', bubbles: true }));
      el.scrollTop = end() / 2;
      await drawn();
      const more = document.createElement('p');
      more.style.height = '120px';
      [...el.querySelectorAll('[data-part=message]')].at(-1)!.append(more);
      await drawn();
      if (action === 'End then click') el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
      el.scrollTop = end() - 35;
      await drawn();
      return end() - el.scrollTop;
    }, action);
    expect(gap, action).toBeCloseTo(action === 'End' ? 0 : 35, 0);
  }
});

for (const width of [900, 1280])
  test(`a view that stays where it is, is not told to, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 720 });
    const rig = await open(page, clock(), true, true);
    seedMessages(rig.chat, 14);
    await rig.refresh();
    await expect(page.locator('[data-part=message]')).toHaveCount(14);
    /** Told so, Safari ends the scroll that a key has begun. */
    const told = await page.getByRole('main').evaluate(async (el) => {
      const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const { get, set } = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!;
      const told: number[] = [];
      const last = [...el.querySelectorAll('[data-part=message]')].at(-1)!;
      for (const place of [0, el.scrollHeight]) {
        el.scrollTop = place;
        last.append(document.createElement('p'));
        await drawn();
        let idle = 0;
        Object.defineProperty(el, 'scrollTop', {
          configurable: true,
          get,
          set(to: number) {
            const from = get!.call(this);
            set!.call(this, to);
            if (Math.abs(get!.call(this) - from) < 1) idle++;
          },
        });
        for (let i = 0; i < 5; i++) {
          last.lastElementChild!.append(' et');
          await drawn();
        }
        Reflect.deleteProperty(el, 'scrollTop');
        told.push(idle);
      }
      return told;
    });
    expect(told, 'at the top, then at the end').toEqual([0, 0]);
  });

test('a reader back where the End key led stays there when more comes', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 14);
  await rig.refresh();
  await expect(page.locator('[data-part=message]')).toHaveCount(14);
  const main = page.getByRole('main');
  await main.evaluate((el) => (el.scrollTop = 0));
  await main.press('End');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  const [followed, stayed] = await main.evaluate(async (el) => {
    const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const comes = async () => {
      const more = document.createElement('p');
      more.style.height = '120px';
      [...el.querySelectorAll('[data-part=message]')].at(-1)!.append(more);
      await drawn();
    };
    const ended = el.scrollTop;
    await comes();
    const followed = el.scrollTop - ended;
    /** The scroll bar tells no key and no wheel. */
    el.scrollTop = ended;
    await drawn();
    await comes();
    return [followed, el.scrollTop - ended];
  });
  expect(followed).toBeGreaterThan(119);
  expect(stayed).toBeCloseTo(0, 0);
});

test('a reader back where the page ended stays there, after a key in the field, a wheel up or a click', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  seedMessages(rig.chat, 14);
  await rig.refresh();
  await expect(page.locator('[data-part=message]')).toHaveCount(14);
  const main = page.getByRole('main');
  const last = page.locator('[data-part=message]').last();
  for (const [what, act] of [
    ['a key in the field', () => composer(page).press('Delete')],
    ['a wheel up', async () => {
      await last.hover();
      await page.mouse.wheel(0, -40);
      await expect.poll(() => fromEnd(page)).toBeCloseTo(40, 0);
    }],
    ['a click, once at the end', async () => {
      await main.press('End');
      await last.click();
    }],
  ] as const) {
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    await act();
    const moved = await main.evaluate(async (el) => {
      const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const ended = el.scrollHeight - el.clientHeight;
      const more = document.createElement('p');
      more.style.height = '120px';
      [...el.querySelectorAll('[data-part=message]')].at(-1)!.append(more);
      await drawn();
      el.scrollTop = ended;
      await drawn();
      return el.scrollTop - ended;
    });
    expect(moved, what).toBeCloseTo(0, 0);
    await page.getByRole('button', { name: 'Dernier message' }).click();
  }
});

test('each space has one title', { tag: '@component' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['atelier'] });
    },
  });
  for (const [key, pane] of [['0', '#day-pane'], ['f', '#day-pane'], ['n', '#day-pane']] as const) {
    await page.getByRole('main').focus();
    await page.keyboard.press(key);
    await expect(page.locator('#main-pane h1:visible'), `${key} chief`).toHaveCount(1);
    await expect(page.locator(`${pane} h1:visible`), `${key} ${pane}`).toHaveCount(1);
  }
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(page.locator('h1:visible'), 'personal PR sheet').toHaveCount(1);
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(page.locator('h1:visible'), 'review sheet').toHaveCount(1);
});

test('T24 · stopping a watch asks first', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, clock(), true, true);
  rig.chat.watches.push({ ...watch });
  const calls = journal(rig.chat);
  const stops = () => calls.filter((q) => q.watch).map((q) => q.watch!.change);
  await rig.refresh();
  await page.getByText('Ce que je suis pour toi').click();
  const trigger = page.getByRole('button', { name: 'Arrêter le suivi' });
  const dialog = page.getByRole('alertdialog', { name: 'Arrêter le suivi de « Simplifier les menus » ?' });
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
  await expect(dialog).toHaveCount(0);
  await expect.poll(stops).toEqual([{ kind: 'stop', conversation: 'thread:t1' }]);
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

test('A file can be dropped on the blank of the column, and the way there says so all along', { tag: '@flow' }, async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const rig = await open(page, (board) => {
    board.needsYou.questions.items = [];
  }, true, true);
  const file = info.outputPath('notes.txt');
  await writeFile(file, 'À lire');
  const session = await page.context().newCDPSession(page);
  // The browser itself finds what is under the pointer, and tells it what comes and what leaves.
  const drag = async (type: 'dragEnter' | 'dragOver' | 'drop', at: { x: number; y: number }) => {
    await session.send('Input.dispatchDragEvent', { type, ...at, data: { items: [], files: [file], dragOperationsMask: 1 } });
  };
  const over = (at: { x: number; y: number }) =>
    page.evaluate(({ x, y }) => !!document.elementFromPoint(x, y)!.closest('[data-part=message], [data-part=composer], [data-part=head]'), at);
  const overlay = page.locator('[data-part=drop-overlay]');
  const files = page.locator('[data-part=attachment-chip]');
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toBeEditable();

  // An empty conversation, in the middle of the Chief rail.
  const rail = (await page.getByRole('main').boundingBox())!;
  const cx = Math.round(rail.x + rail.width / 2);
  const middle = { x: cx, y: 430 };
  expect(await over(middle)).toBe(false);
  await drag('dragEnter', middle);
  await drag('dragOver', middle);
  await expect(overlay).toBeVisible();
  await drag('drop', middle);
  await expect(files).toHaveCount(1);
  await expect(overlay).toHaveCount(0);

  // From a message to the blank over it, then to the field.
  seedMessages(rig.chat, 1);
  await rig.refresh();
  const box = (await page.locator('[data-part=message]').boundingBox())!;
  const message = { x: cx, y: box.y + box.height / 2 };
  const blank = { x: cx, y: box.y - 24 };
  expect([await over(message), await over(blank)]).toEqual([true, false]);
  await drag('dragEnter', message);
  await expect(overlay).toBeVisible();
  await overlay.evaluate((el) => el.setAttribute('data-first', ''));
  for (const at of [message, blank, { x: cx, y: 760 }, blank]) {
    await drag('dragOver', at);
    // The same one: it never left.
    await expect(page.locator('[data-part=drop-overlay][data-first]')).toBeVisible();
  }
  await drag('drop', blank);
  await expect(files).toHaveCount(2);
});

for (const change of ['pause', 'offline', 'late', 'decision'] as const) {
  test(`Reading history stays anchored when ${change === 'offline' ? 'an' : 'a'} ${change} update grows what is above it`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 900, height: 640 });
    const now = Date.parse('2026-03-10T12:00:00Z');
    let changed = false;
    const rig = await open(page, (board) => {
      board.at = new Date(now + (changed ? 10000 : 0)).toISOString();
      board.paused = change === 'pause' && changed;
      board.sources[0].stale = change === 'late' && changed;
      if (change === 'decision' && !changed) board.needsYou.questions.items = [];
    }, true, true, { now });
    seedMessages(rig.chat, 20);
    await rig.refresh();
    const priority = page.locator('#main-pane [data-part=opening]');
    const row = page.locator('[data-part=message]').nth(7);
    await expect(row).toBeAttached();
    if (change !== 'decision') await expect(page.getByRole('radio').first()).toBeVisible();
    // The line above the field, or the one under the bar.
    const line = change === 'late' ? '[data-part=late] > *' : change === 'decision' ? '[data-part=ask-decision]' : '[data-part=stopped]';
    await page.addStyleTag({ content:
      `body:has(${line}) #main-pane [data-part=opening]::after { content: ""; display: block; height: 150px }
      /* The line under the bar moves the whole page. Only what grows inside it is read here. */
      [data-part=late][role=status] > * { display: none }`,
    });
    const height = (await priority.boundingBox())!.height;
    await afterWorkspaceResize(page);
    /** The app knows where one reads once the browser has told it: what comes sooner is taken for what was there. */
    await row.evaluate((el) => new Promise<void>((told) => {
      el.closest('main')!.addEventListener('scroll', () => told(), { once: true });
      el.scrollIntoView({ block: 'start' });
    }));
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

test('A line that comes over the page before it tells of its last scroll moves nothing that is read', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 20) });
  const row = page.locator('[data-part=message]').nth(7);
  await expect(row).toBeAttached();
  await afterWorkspaceResize(page);
  const [over, was, is] = await row.evaluate(async (el) => {
    const drawn = () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    const top = () => el.getBoundingClientRect().top;
    const main = el.closest('main')!;
    await drawn();
    const stood = main.getBoundingClientRect().top;
    const line = document.createElement('p');
    line.style.cssText = 'height: 41px; margin: 0';
    document.addEventListener('scroll', () => document.querySelector('[data-part=late]')!.append(line), { capture: true, once: true });
    el.scrollIntoView({ block: 'start' });
    const was = top();
    await drawn();
    const over = main.getBoundingClientRect().top - stood;
    await drawn();
    return [over, was, top()];
  });
  expect(over, 'the page starts lower').toBe(41);
  expect(Math.abs(is - was)).toBeLessThan(2);
});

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
  await expect(row).toContainText('11 mars');
  await session.send('Emulation.setTimezoneOverride', { timezoneId: 'America/New_York' });
  await page.clock.fastForward(5000);
  await expect(row).toContainText('10 mars');
});

test('Growing live text follows the bottom until the reader scrolls up', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 14) });
  const rows = page.locator('[data-part=message]');
  await expect(rows).toHaveCount(14);
  seedMessages(rig.chat, 15);
  const last = rig.chat.turns.at(-1)!;
  last.state = 'pending';
  last.live = { text: 'Début', steps: [] };
  await rig.refresh();
  await expect(rows.last()).toContainText('Début');
  last.live.text += '\n\nSuite de la réponse.'.repeat(35);
  await rig.refresh();
  await expect(rows.last()).toContainText('Suite de la réponse.');
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  await page.getByRole('main').evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  last.live.text += '\n\nUn passage de plus.'.repeat(5);
  await rig.refresh();
  await expect(rows.last()).toContainText('Un passage de plus.');
  await expect.poll(() => fromEnd(page)).toBeLessThan(2);
  const read = rows.nth(5);
  await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  const y = (await read.boundingBox())!.y;
  last.live.text += '\n\nEncore une ligne.';
  await rig.refresh();
  await expect(rows.last()).toContainText('Encore une ligne.');
  expect(Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
});

for (const kept of [true, false])
  test(`a message shows as soon as it is sent, and ${kept ? 'stays in its place once it is received' : 'its words come back when it is refused'}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 12) });
    const turns = page.locator('[data-part=message]');
    await expect(turns).toHaveCount(12);
    await view(page, 0);
    const { handle } = rig.chat;
    let answer: (() => void) | undefined;
    rig.chat.handle = (q) =>
      q.message ? (new Promise((done) => (answer = () => done(kept ? handle(q) : 'rejected'))) as never) : handle(q);
    await composer(page).fill('Classe le dossier.');
    await composer(page).press('Enter');
    await expect(turns).toHaveCount(13);
    await expect(turns.last()).toContainText('Classe le dossier.');
    await expect(turns.last()).toContainText('Envoi…');
    await expect(composer(page)).toHaveValue('');
    await expect(composer(page)).toBeFocused();
    await expect.poll(() => fromEnd(page)).toBeLessThan(2);
    const bubble = await turns.last().elementHandle();
    await expect.poll(() => !!answer).toBe(true);
    answer!();
    if (kept) {
      await expect(turns.last()).not.toContainText('Envoi…');
      await expect(turns).toHaveCount(13);
      expect(await bubble!.evaluate((el) => el.isConnected)).toBe(true);
      await expect(composer(page)).toHaveValue('');
    } else {
      await expect(turns).toHaveCount(12);
      await expect(page.getByText('Envoi refusé.')).toBeVisible();
      await expect(composer(page)).toHaveValue('Classe le dossier.');
    }
  });

for (const kept of [true, false])
  test(`what is typed while a message leaves stays in the field, ${kept ? 'alone once it is received' : 'after its words when it is refused'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, clock(), true, true, { prepare: (chat) => seedMessages(chat, 2) });
    const { handle } = rig.chat;
    let answer: (() => void) | undefined;
    rig.chat.handle = (q) =>
      q.message ? (new Promise((done) => (answer = () => done(kept ? handle(q) : 'rejected'))) as never) : handle(q);
    await composer(page).fill('Classe le dossier.');
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    await composer(page).pressSequentially('Puis préviens-moi.');
    await composer(page).press('Enter');
    await expect(composer(page), 'it waits for the first one').toHaveValue('Puis préviens-moi.');
    await expect.poll(() => !!answer).toBe(true);
    answer!();
    await expect(composer(page)).toHaveValue(kept ? 'Puis préviens-moi.' : 'Classe le dossier.\n\nPuis préviens-moi.');
    await expect(composer(page)).toBeFocused();
    await composer(page).pressSequentially(' Merci.');
    await expect(composer(page)).toHaveValue(/Puis préviens-moi\. Merci\.$/);
  });
