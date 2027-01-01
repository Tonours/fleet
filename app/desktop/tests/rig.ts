import { expect, type Locator, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import {
  dialogue,
  readAt,
  scenario,
  syntheticEligibleCapability,
  unverifiedMessageCapability,
  type Query,
} from './scenario.ts';
import type { Reading } from '../src/desktop';

type Rpc = (name: string, query: Query) => unknown;

export const talk = (page: Page) => page.getByRole('region', { name: 'Le Chief' });

/** The button at the end of the bar: the machine, and in its name how fresh its reading is. */
export const source = (page: Page) => page.getByRole('button', { name: /^Machine : / });

/** Under a finger the tools stand in the head of the day: this goes there. */
async function toTools(page: Page) {
  const thumb = await page.evaluate(() => matchMedia('(width <= 32.5rem), (pointer: coarse)').matches);
  if (thumb && (await places(page).count()) && !(await today(page).getAttribute('aria-current'))) await today(page).click();
}

/** The menu of the bar, open: every subject, the machines and the tools. */
export async function menu(page: Page) {
  await toTools(page);
  await source(page).click();
  const open = page.getByRole('menu');
  // It opens on the next frame.
  await open.waitFor();
  return open;
}

/** A tool of the bar. */
export const tool = async (page: Page, name: string | RegExp) =>
  (await menu(page)).getByRole('menuitem', { name }).click();

/** The same from the keyboard: a pointer opens the menu on the next frame, which a stopped clock never gives. */
export async function pressTool(page: Page, name: string | RegExp) {
  await source(page).press('Enter');
  await page.getByRole('menuitem', { name }).press('Enter');
}

/** Read Fleet on another machine. Its page opens once it answers. */
export const choose = async (page: Page, name: string) =>
  (await menu(page)).getByRole('menuitem', { name }).click();

/** The page of a machine, from the menu. */
export async function machine(page: Page, name = 'Ce poste') {
  await choose(page, name);
  const region = page.getByRole('region', { name, exact: true });
  await region.waitFor();
  return region;
}

/** The « + » of the field, open: a file, and the ways to start again. */
export async function plus(page: Page) {
  await page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' }).click();
  return page.getByRole('menu');
}

/** How many times each page read the board. */
const readings = new WeakMap<Page, number>();
export const readingsOf = (page: Page) => readings.get(page) ?? 0;

/**
 * A reading that nobody asked for, as when the window comes back. The focus stays where it is.
 * While a reading of before is on its way the window only waits for that one: ask again until a new one leaves.
 */
export async function poll(page: Page) {
  const before = readings.get(page) ?? 0;
  await expect(async () => {
    await page.evaluate(() => void document.dispatchEvent(new Event('visibilitychange')));
    expect(readings.get(page) ?? 0).toBeGreaterThan(before);
  }).toPass();
}

/** Holds each move of a page at its start, where a test can read it. */
export const still = (page: Page) =>
  page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...how) {
      const move = animate.apply(this, how);
      if (this.matches('[data-part=split], #day-pane, #factory-pane') || this.closest('[data-part=works]')) move.pause();
      return move;
    };
  });
/** What moves, from where, and how long. A mark that turns has no end: it is no move. */
export const moves = (page: Page) =>
  page.evaluate(() =>
    document.getAnimations().flatMap(({ effect }) => {
      if (!(effect instanceof KeyframeEffect) || effect.pseudoElement || !effect.target?.closest('#day-pane, #factory-pane') || effect.getComputedTiming().endTime === Infinity) return [];
      const [{ opacity, translate }, end] = effect.getKeyframes();
      const what = effect.target.id || effect.target.querySelector('.font-medium')?.firstChild?.textContent;
      const how = end.opacity === '0' ? 'leaves' : opacity === '0' ? 'comes' : effect.target.id ? `from ${translate}` : 'glides';
      return [`${what} ${how} in ${effect.getTiming().duration} ms`];
    }).sort(),
  );
export const finish = (page: Page) => page.evaluate(() => document.getAnimations().forEach((move) => move.effect?.getComputedTiming().endTime !== Infinity && move.finish()));

/** Another window covers the app, then leaves it in view. A hidden app reads nothing. */
export const hide = (page: Page, hidden: boolean) =>
  page.evaluate((hidden) => {
    Object.defineProperties(document, {
      hidden: { value: hidden, configurable: true },
      visibilityState: { value: hidden ? 'hidden' : 'visible', configurable: true },
    });
    document.dispatchEvent(new Event('visibilitychange'));
  }, hidden);

/** What stops the owner, where it shows: above the field, or over a list. The cause, what is kept and the way out. */
export const stopped = (page: Page) => page.locator('[data-part=stopped]:visible');

/** The heading of the day. */
export const headline = (page: Page) => page.locator('[data-part=day] h1');

/** What stands open at the top of the day, one request at a time. */
export const request = (page: Page) => page.locator('[data-part=lead]');

/** Opens a verification that waits on the day, matching `words` when several wait. */
export async function openCheck(page: Page, words: string | RegExp = '') {
  const day = page.locator('[data-part=day]');
  const row = words ? day.locator('.work').filter({ hasText: words }).first() : day.locator('[data-group=free] .work').first();
  if (await row.count()) await row.click();
  else await day.locator('[data-part=lead] button').first().click();
  await expect(request(page)).toHaveAccessibleName('À vérifier');
}

/** The card of a work that began to wait while its owner is in another one. */
export const call = (page: Page) => page.locator('[data-part=call]');

/** What the text in the field is about, when the app proposed it. */
export const about = (page: Page) => page.locator('[data-part=composer] [data-part=about]');

/** The places of the bar: the day, then the works in hand, then the view that shows. */
export const places = (page: Page) => page.getByRole('navigation', { name: 'Travaux ouverts' });
/** The one that shows. */
export const here = (page: Page) => places(page).locator('[aria-current=page]');
/** The day, first along the top. It says how many works wait there after its name. */
export const today = (page: Page) => places(page).locator('[data-tab=day]');
/** The views of before. One menu holds them. */
export type View = 'Usine' | 'Reviews';
export const viewOf = (page: Page, view: View) => page.getByRole('menuitem', { name: new RegExp(`^${view}`) });
export const otherViews = (page: Page) => page.getByRole('button', { name: 'Autres vues' });
/** Goes to the day, or to one of the other views. Without an order, Usine writes the first one. */
export async function visit(page: Page, view: View | 'Aujourd’hui') {
  if (view === 'Aujourd’hui') await today(page).click();
  else {
    await toTools(page);
    await otherViews(page).click();
    await viewOf(page, view).click();
    /** It keeps the keys while it leaves. */
    await expect(page.getByRole('menu')).toHaveCount(0);
  }
  if (view === 'Usine' && await projectPage(page).isVisible()) {
    await expect(here(page)).toHaveText(await projectPage(page).getByRole('heading', { level: 1 }).innerText());
    return;
  }
  await expect(here(page)).toHaveText(new RegExp(view === 'Usine' ? '^(Usine|Nouveau travail)' : `^${view}`));
}
export const projectPage = (page: Page) => page.locator('[data-part=project]:visible');

export async function toProject(page: Page, name = 'web') {
  await page.getByRole('button', { name: /^Projets/ }).click();
  await page.getByRole('menuitem').filter({ hasText: name }).click();
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText(name);
  return projectPage(page);
}

/** Reads the menu of the other views, then shuts it. */
async function inViews(page: Page, read: () => Promise<void>) {
  await toTools(page);
  await otherViews(page).click();
  await read();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
}
/** What it says of one of them after its name, and nothing without `words`. */
export const viewSays = (page: Page, view: View, words = '') =>
  inViews(page, () => expect(viewOf(page, view)).toHaveAccessibleName(`${view} ${words}`.trim()));
/** The ones that it offers, in its order. */
export const offered = (page: Page, views: View[]) =>
  inViews(page, () => expect(page.getByRole('menuitem')).toHaveText(views.map((view) => new RegExp(`^${view}`))));

// Playwright's clock advances the polls, but not Chromium's layout cycle.
// Wait for one real delivery after the app's existing resize observers, even when a sheet hides the workspace.
export async function afterWorkspaceResize(page: Page) {
  await page.evaluate(() => new Promise<void>(resolve => {
    const observer = new ResizeObserver(() => {
      observer.disconnect();
      resolve();
    });
    observer.observe(document.documentElement);
  }));
}

/**
 * The owner reads further down. The app keeps the place that the browser has told it: a key pressed sooner loses it.
 * It writes again until the page moves: a page that has nothing to scroll yet says nothing.
 */
export const scrolls = (box: Locator, to: number) =>
  box.evaluate(
    (el, to) =>
      new Promise<void>((told) => {
        let there = false;
        el.addEventListener('scroll', () => {
          there = true;
          told();
        }, { once: true });
        const go = () => {
          if (there) return;
          el.scrollTop = to;
          requestAnimationFrame(go);
        };
        go();
      }),
    to,
  );

/**
 * A trackpad that goes on by itself: each step of the page has its event, and is smaller than the one before. It
 * makes one each 16 ms, however late the window gets it: when `busy`, that one stops for 300 ms once a message comes.
 */
export const roll = (box: Locator, from: number, steps: number, busy = false) =>
  box.evaluate(async (el, [from, steps, busy]) => {
    const began = performance.now();
    const count = () => el.querySelectorAll('[data-part=message]').length;
    const before = count();
    for (let i = 0; i < steps; i++) {
      const deltaY = from * 0.9 ** i;
      const event = new WheelEvent('wheel', { deltaY, bubbles: true });
      Object.defineProperty(event, 'timeStamp', { value: Math.min(began + 16 * i, performance.now()) });
      el.dispatchEvent(event);
      el.scrollTop += deltaY;
      if (busy && count() > before) {
        busy = false;
        for (const until = performance.now() + 300; performance.now() < until; );
      }
      await new Promise(requestAnimationFrame);
    }
  }, [from, steps, busy] as const);

/**
 * A mouse whose wheel is turned slowly up while a reply is written: a line comes at its end with the last notch of
 * each of these `turns`, before the browser tells of the scroll, or after a `rest`. When `busy`, the window does
 * something else for as long after that notch, and tells of it late. How far down that reply went in the window, and
 * how far its end is then. The page counts only the time that is asked for here, and 16 ms a frame: a slow runner can
 * take far longer to tell of a scroll, and the page rightly takes that for another one.
 */
export const climb = (box: Locator, reply: string, turns: number[], { rest = 0, busy = 0, line = 28 } = {}) =>
  box.evaluate(async (el, [reply, turns, rest, busy, line]) => {
    const real = Object.getOwnPropertyDescriptor(performance, 'now');
    let now = performance.now();
    Object.defineProperty(performance, 'now', { configurable: true, value: () => now });
    const frame = () => new Promise<void>((done) => requestAnimationFrame(() => ((now += 16), done())));
    const drawn = async () => {
      await frame();
      await frame();
    };
    const last = [...el.querySelectorAll<HTMLElement>(reply)].at(-1)!;
    const { top } = last.getBoundingClientRect();
    for (const notches of turns) {
      for (let n = 0; n < notches; n++) {
        if (n) await drawn();
        const wheel = new WheelEvent('wheel', { deltaY: -4, bubbles: true });
        Object.defineProperty(wheel, 'timeStamp', { value: now });
        el.dispatchEvent(wheel);
        el.scrollTop -= 4;
      }
      /** Without a pause for the browser, whatever that takes: it tells of the scroll once the line has come. */
      now += busy;
      if (rest) {
        await drawn();
        await new Promise((done) => setTimeout(done, rest));
        now += rest;
      }
      last.style.paddingBottom = `${parseFloat(getComputedStyle(last).paddingBottom) + line}px`;
      await drawn();
    }
    if (real) Object.defineProperty(performance, 'now', real);
    else Reflect.deleteProperty(performance, 'now');
    return {
      by: Math.round(last.getBoundingClientRect().top - top),
      left: Math.round(el.scrollHeight - el.clientHeight - el.scrollTop),
    };
  }, [reply, turns, rest, busy, line] as const);

/**
 * A key that leads up, pressed while a reply is written. A Mac takes the page up by these `steps`, from a moment later,
 * and leaves it there as soon as something says where it is. A line comes before each step. What `climb` tells. When
 * `busy`, the window does something else for as long once it has the key, and draws nothing.
 */
export const lift = (box: Locator, reply: string, steps: number[], { busy = 0, line = 28 } = {}) =>
  box.evaluate(async (el, [reply, steps, busy, line]) => {
    const { get, set } = Object.getOwnPropertyDescriptor(Element.prototype, 'scrollTop')!;
    const last = [...el.querySelectorAll<HTMLElement>(reply)].at(-1)!;
    const { top } = last.getBoundingClientRect();
    let ends = false;
    Object.defineProperty(el, 'scrollTop', { configurable: true, get, set: (to) => ((ends = true), set!.call(el, to)) });
    el.dispatchEvent(new KeyboardEvent('keydown', { key: 'PageUp', bubbles: true }));
    for (const until = performance.now() + busy; performance.now() < until; );
    for (const step of steps) {
      last.style.paddingBottom = `${parseFloat(getComputedStyle(last).paddingBottom) + line}px`;
      await new Promise(requestAnimationFrame);
      if (!ends) set!.call(el, get!.call(el) - step);
    }
    /** What they do next is another act, whatever the time that a frame takes. */
    await new Promise((done) => setTimeout(done, 500));
    for (let n = 0; n < 5; n++) await new Promise(requestAnimationFrame);
    Reflect.deleteProperty(el, 'scrollTop');
    return {
      by: Math.round(last.getBoundingClientRect().top - top),
      left: Math.round(el.scrollHeight - el.clientHeight - el.scrollTop),
    };
  }, [reply, steps, busy, line] as const);

/** The scroll bar: a press on it, then the page moves. */
export const drag = (box: Locator, by: number, steps: number) =>
  box.evaluate(async (el, [by, steps]) => {
    el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
    for (let i = 0; i < steps; i++) {
      el.scrollTop += by;
      await new Promise(requestAnimationFrame);
    }
  }, [by, steps]);

/** Whole in the window, with nothing over it. */
export const clear = (part: Locator) =>
  part.evaluate((el) => {
    const { left, right, top, bottom } = el.getBoundingClientRect();
    return [top + 1, bottom - 1].every((y) => el.contains(document.elementFromPoint((left + right) / 2, y)));
  });

/** Safari can lay a page out in the middle of a change, once what leaves is gone: here it always is. */
export const laidOut = (page: Page) =>
  page.addInitScript(() => {
    const { removeChild } = Node.prototype;
    Node.prototype.removeChild = function <T extends Node>(child: T) {
      removeChild.call(this, child);
      document.querySelector('main')?.scrollTop;
      return child;
    };
  });

/** The files that the owner adds are read when the test says so. */
export const holdFiles = (page: Page) =>
  page.addInitScript(() => {
    const read = FileReader.prototype.readAsDataURL;
    const held: (() => Promise<unknown>)[] = [];
    FileReader.prototype.readAsDataURL = function (file) {
      held.push(() => {
        const ended = new Promise((done) => this.addEventListener('loadend', () => requestAnimationFrame(() => requestAnimationFrame(done))));
        read.call(this, file);
        return ended;
      });
    };
    Object.assign(window, { readFiles: () => Promise.all(held.splice(0).map((go) => go())) });
  });
export const readFiles = (page: Page) => page.evaluate(() => (window as unknown as { readFiles: () => Promise<unknown> }).readFiles());
export const addFile = (page: Page, name: string) =>
  page.locator('input[type=file]').setInputFiles({ name, mimeType: 'text/plain', buffer: Buffer.from('À lire') });

export function seedMessages(chat: ReturnType<typeof dialogue>, count: number) {
  for (let i = 0; i < count; i++)
    chat.handle({
      message: {
        message: 'Tour ' + i,
        conversation: 'global',
        epoch: 'test',
        operation: 'op' + i,
        previous: i,
      },
    });
}

export async function open(
  page: Page,
  adjust?: (board: Reading) => void,
  privateApi = false,
  decisions = false,
  {
    dist = 'dist',
    now,
    compare,
    due,
    eligible = privateApi,
    prepare,
    snapshotMs = 0,
    drawn = true,
    read = true,
    today = false,
  }: {
    dist?: string;
    now?: number;
    compare?: boolean;
    due?: number;
    eligible?: boolean;
    /** Shape the private peer before the first read. */
    prepare?: (chat: ReturnType<typeof dialogue>) => void;
    /** How long the daemon takes to answer a snapshot. */
    snapshotMs?: number;
    /** False for a page that has no board to draw yet. */
    drawn?: boolean;
    /** False for a conversation whose first reading is held. */
    read?: boolean;
    /** Stays on the day, where the window opens. Without it the test is about Fleet, and goes there at each opening. */
    today?: boolean;
  } = {},
) {
  const chat = dialogue(now ?? readAt, { eligible });
  prepare?.(chat);
  if (due != null) {
    chat.decisions.flags.context = {
      waiting: ['t0', 't1'],
      deadline: due,
      cost: 'Après ton choix, les agents pourront lancer les tests de sécurité et livrer la démo.',
    };
  }
  if (compare) {
    // Deliberately reverse the two images. The option key determines placement.
    chat.decisions.item.renders = await Promise.all(['hide', 'grey'].map(async key => {
      const png = await readFile('tests/visual/' + key + '.png', 'base64');
      return { key, png, digest: createHash('sha256').update(png).digest('hex') };
    }));
  }
  const demo = scenario(now);
  const options = { failPage: false, legacy: false, refuse: false, failure: '' };
  const attachmentsSaved: Array<{ operation: string; files: { name: string; mime: string; data: string }[] }> = [];
  const delayed = new Map<string, (answer: () => unknown) => Promise<unknown>>();
  /** With `once`, what is asked after it is answered: the receipt of a send goes by the same method. */
  function holdRequest(method: string, once = false) {
    const held: { answer: () => unknown; give: (reply: unknown) => void }[] = [];
    delayed.set(method, (answer) => {
      if (once) delayed.delete(method);
      return new Promise((give) => held.push({ answer, give }));
    });
    const end = (reply: (answer: () => unknown) => unknown) => {
      delayed.delete(method);
      for (const { answer, give } of held) give(reply(answer));
    };
    return {
      waiting: () => held.length > 0,
      calls: () => held.length,
      release: (reason: unknown = 'refused') => end(() => reason),
      /** Fleet answers each one what it was asked, as if nothing had held it. */
      pass: () => end((answer) => answer()),
      /** Fleet does what it was asked last, and its answer still does not come. */
      does: () => {
        const hold = delayed.get(method);
        delayed.delete(method);
        const last = held.at(-1)!;
        const did = last.answer();
        last.answer = () => did;
        if (hold) delayed.set(method, hold);
      },
    };
  }
  const rpc: Rpc = (method, query) => {
    if (method === 'snapshot') readings.set(page, (readings.get(page) ?? 0) + 1);
    const key = method === 'exchange' ? Object.keys((query as { request: object }).request)[0] : method;
    const hold = delayed.get(key);
    if (hold) return hold(() => rpc(method, query));
    /** A computer. `tests/phone.ts` answers before this for a phone. */
    if (method === 'phone_status') return null;
    if (demo.state.offline) return 'offline';
    if (method === 'exchange' && (privateApi || decisions) && options.refuse) return 'refused';
    if (method === 'exchange' && (privateApi || decisions))
      return chat.handle((query as { request: Parameters<typeof chat.handle>[0] }).request);
    if (method === 'reviews') return demo.reviews();
    if (method === 'feed' && options.legacy) return 'incompatible';
    if (method === 'feed')
      return options.refuse ? 'refused' : options.failPage ? 'timeout' : demo.page(query);
    if (method === 'save_attachments') {
      const { operation, files } = query as unknown as {
        operation: string;
        files: { name: string; mime: string; data: string }[];
      };
      attachmentsSaved.push({ operation, files });
      return files.map((file, i) => ({
        name: file.name,
        mime: file.mime,
        size: Math.floor((file.data.length * 3) / 4),
        path: `/tmp/fleet-test-attachments/${operation}/${String(i + 1).padStart(2, '0')}-${file.name}`,
      }));
    }
    if (method === 'read_attachment_preview') {
      return 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=';
    }
    if (method !== 'snapshot') throw new Error(method);
    if (options.failure) return options.failure;
    const board = demo.snapshot(query);
    board.desktop.dialogue = privateApi;
    board.desktop.chiefActions = privateApi && eligible;
    board.desktop.messageCapability =
      privateApi && eligible ? syntheticEligibleCapability : unverifiedMessageCapability;
    if (decisions) chat.decisions.adapt(board);
    if (chat.queue.enabled) board.desktop.attention = true;
    if (chat.queue.proposals) board.desktop.proposals = true;
    if (chat.access.enabled) board.desktop.access = true;
    if (chat.blockages.enabled) board.desktop.blockages = true;
    if (chat.factory.enabled) board.desktop.orders = true;
    if (chat.factory.acts) board.desktop.lines = true;
    for (const member of chat.factory.threads) {
      board.desktop.missions.push({
        id: 'thread:' + member.id, name: member.project, fact: member.fact, members: [member], decisions: [],
      });
    }
    if (chat.queue.enabled || chat.access.enabled || chat.blockages.enabled || chat.factory.enabled)
      board.daemon = chat.queue.daemon;
    adjust?.(board);
    const answer = options.legacy ? { ...board, desktop: null } : board;
    return snapshotMs ? new Promise((resolve) => setTimeout(resolve, snapshotMs, answer)) : answer;
  };
  // Use a secure origin for the same Web Crypto image checks as the native client.
  await page.route('https://fleet.test/**', async (route) => {
    const path = new URL(route.request().url()).pathname;
    const asset = path === '/' ? '/index.html' : path;
    const contentType = asset.endsWith('.js')
      ? 'text/javascript'
      : asset.endsWith('.css')
        ? 'text/css'
        : 'text/html';
    await route.fulfill({ contentType, body: await readFile(dist + asset) });
  });
  await page.exposeFunction('rpc', rpc);
  await page.addInitScript(() => {
    const native = window as Window & typeof globalThis & { rpc: Rpc; __TAURI_INTERNALS__: { invoke: Rpc } };
    native.__TAURI_INTERNALS__ = {
      async invoke(name, query) {
        const result = await native.rpc(name, query);
        if (typeof result === 'string') throw result;
        return result;
      },
    };
  });
  // The reader has the day of the board: on another day, the app writes every date whole.
  // Playwright's clock would also take the timers and the frames, which some tests hold.
  await page.addInitScript((at) => {
    const ahead = at - Date.now();
    window.Date = new Proxy(Date, {
      construct: (date, args) => (args.length ? Reflect.construct(date, args) : new date(date.now() + ahead)),
      get: (date, key) => (key === 'now' ? () => date.now() + ahead : Reflect.get(date, key)),
    });
  }, now ?? readAt);
  await page.goto('https://fleet.test');
  if (drawn) await expect(page.getByRole('navigation').first()).toBeVisible();
  /** What a test adds from here on is news: the conversation was read once. */
  if (drawn && read) await expect(page.getByText(/^(Lecture de la conversation…|Dialogue indisponible pour le moment\.)$/)).toHaveCount(0);
  /** Over once the menu has gone too: as it leaves, the focus goes back to its button. */
  const refresh = async () => {
    await tool(page, /^Lire à nouveau/);
    await expect(page.getByRole('menu')).toHaveCount(0);
    await expect(page.locator('main')).toHaveAttribute('aria-busy', 'false');
  };
  return { ...demo, refresh, options, chat, holdRequest, attachmentsSaved };
}

export async function draftChoices(page: Page) {
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.getByText('Question 1 sur 3')).toBeVisible();
  await expect(card.getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(card.getByRole('button', { name: 'Continuer' })).toBeDisabled();
  await card.getByText('Comparer les options').click();
  await expect(card.getByText(/reste visible/)).toBeVisible();
  await card.getByRole('radio', { name: /Griser/ }).check();
  await awake(page);
  await card.getByRole('button', { name: 'Ajouter une précision' }).click();
  await card.getByRole('textbox').fill('Même présentation');
  await awake(page);
  await card.getByRole('button', { name: 'Continuer' }).click();
  await expect(card.locator('[data-part=request-stands]')).toHaveText('Question 2 sur 3, envoyées ensemble');
  await card.getByRole('textbox').fill('Infobulle');
  await card.getByRole('button', { name: 'Continuer' }).click();
  await expect(card.locator('[data-part=request-stands]')).toHaveText('Question 3 sur 3, envoyées ensemble');
  return card;
}

/** A question that has taken the place of another hears a press again, and so does an act that came over the answers. */
export async function awake(page: Page) {
  const card = page.locator('[data-part=ask-decision]');
  await expect(card).toHaveAttribute('data-awake', '');
  await expect(card.locator('[data-part=request-acts]:not([data-awake])')).toHaveCount(0);
}

/** What sends the answer to one question: it says which one. */
export const sends = /^Envoyer (« .+ »|ma réponse)$/;
/** What an answer that is picked can carry with it. */
export const precision = 'Précision, lue avec ta réponse';

/** The window that the app opens in: three answers that are read again show whole there, so one press sends them. */
export const appWindow = { width: 1280, height: 820 };

export async function reviewChoices(page: Page) {
  const d = await draftChoices(page);
  await d.getByRole('checkbox', { name: 'Contacts' }).check();
  await d.getByRole('checkbox', { name: 'Dossiers' }).check();
  await awake(page);
  await d.getByText('Relire', { exact: true }).click();
  await expect(d.getByText('Relis tes réponses')).toBeVisible();
  return d;
}

export async function result(page: Page) {
  const rig = await open(page, undefined, true, true);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  const entry = page.getByRole('button', { name: 'Voir le résultat' });
  const sheet = page.locator('[data-part=sheet]');
  await expect(sheet).toBeVisible();
  if (!(await entry.isVisible())) await sheet.locator('.order-foot button').first().click();
  await entry.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  return { ...rig, dialog, entry, peer: rig.chat.proofs };
}

export async function invitation(page: Page) {
  const rig = await result(page);
  const { dialog } = rig;
  const panel = dialog.getByRole('region', { name: 'Première demande de review' });
  await dialog.getByText('Demander une review').click();
  await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await panel.getByLabel('Message de review').fill('Peux-tu vérifier les droits ?');
  await panel.getByText('Relire la demande').click();
  await expect(panel.getByText('Message privé à Léa Martin')).toBeVisible();
  return { ...rig, panel, send: panel.getByText('Confirmer l’envoi dans Slack') };
}

/** Runs an entry of the search, by its name. */
export async function find(page: Page, name: string) {
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill(name);
  await search.getByRole('option', { name }).click();
}

/** The private lists of this machine that the search offers, in its order. */
export async function offers(page: Page) {
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('ce poste');
  const lines = search.getByRole('group', { name: 'Menu' }).getByRole('option');
  await expect(lines.first()).toHaveText('Ce posteMachine');
  const names = await lines.filter({ hasText: /^(Agents bloqués|Accès par dépôt)/ }).locator('span:first-child').allTextContents();
  await page.keyboard.press('Escape');
  await expect(search).toHaveCount(0);
  return names;
}

/** Answer yes to the open question. `name` is the label of its button. */
export const confirm = (page: Page, name: string) =>
  page.getByRole('alertdialog').getByRole('button', { name, exact: true }).click();

/**
 * The second press of a double click, on the button that has just taken the place
 * of the first one. The browser counts it as such, whatever it lands on.
 */
export async function secondClick(page: Page, button: Locator) {
  const box = (await button.boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await page.waitForTimeout(200);
}

/** Puts the caret there. On a Mac, Home and End can scroll the page in its place. */
export const caretAt = (field: Locator, at: number) =>
  field.evaluate((el: HTMLTextAreaElement, at) => el.setSelectionRange(at, at), at);

/** How many of its lines a text shows. */
export const lines = (field: Locator) =>
  field.evaluate((el) => {
    const { paddingTop, paddingBottom, lineHeight } = getComputedStyle(el);
    return Math.round((10 * (el.clientHeight - parseFloat(paddingTop) - parseFloat(paddingBottom))) / parseFloat(lineHeight)) / 10;
  });

/** What shows of each line of a text, 1 when nothing of it fades, what shows over them and under them, and how high its thread is. */
export async function ink(page: Page, field: Locator) {
  const margins = await field.evaluate((el) => {
    const { paddingTop, paddingBottom, lineHeight } = getComputedStyle(el);
    return [paddingTop, paddingBottom, lineHeight].map(parseFloat);
  });
  const paper = await page.context().newPage();
  const draw = async () =>
    paper.evaluate(
      async ([image, [top, bottom, high]]) => {
        const picture = new Image();
        picture.src = 'data:image/png;base64,' + image;
        await picture.decode();
        const { width, height } = picture;
        const canvas = Object.assign(document.createElement('canvas'), { width, height }).getContext('2d')!;
        canvas.drawImage(picture, 0, 0);
        const [ground] = canvas.getImageData(width - 20, height / 2, 1, 1).data;
        const dark = (from: number, to: number, left = 8, right = width - 20) => {
          if (to - from < 1) return 0;
          const { data } = canvas.getImageData(left, Math.round(from), right - left, Math.round(to - from));
          return data.reduce((sum, value, i) => sum + (i % 4 ? 0 : Math.abs(value - ground)), 0);
        };
        const lines = Array.from({ length: Math.round((height - top - bottom) / high) }, (_, i) => dark(top + i * high, top + (i + 1) * high));
        /** Between the corners of its ring. */
        const thread = Array.from({ length: height - 16 }, (_, i) => dark(i + 8, i + 9, width - 8, width)).filter(Boolean).length;
        return { over: dark(2, top), lines, under: dark(height - bottom, height - 2), thread };
      },
      [(await field.screenshot({ caret: 'hide' })).toString('base64'), margins] as const,
    );
  const seen = await draw();
  /** The same letters in the same place: a system draws them in another way once something fades. */
  await field.evaluate((el) => el.style.setProperty('--fade', '0px'));
  const { lines } = await draw();
  await field.evaluate((el) => el.style.removeProperty('--fade'));
  await paper.close();
  return { over: seen.over / lines[0], lines: seen.lines.map((one, i) => one / lines[i]), under: seen.under / lines[0], thread: seen.thread };
}

/** Chromium tells of a font each time that a window is resized, which measures every field again. Not on this page. */
export const deaf = (page: Page) => page.addInitScript(() => (document.fonts.addEventListener = () => {}));

/** Every request sent to the private daemon methods, in order. */
export function journal(chat: ReturnType<typeof dialogue>) {
  const calls: Parameters<typeof chat.handle>[0][] = [];
  const original = chat.handle;
  chat.handle = (q) => {
    calls.push(q);
    return original(q);
  };
  return calls;
}

type Visit = (name: string, main?: string | null) => Promise<void>;

/**
 * Walk the spaces and dialog steps. `main` names the one filled action expected
 * there, `null` means none, and no value means the caller decides.
 */
export async function tour(page: Page, visit: Visit) {
  const rig = await open(page, undefined, true, true);
  const dialog = page.getByRole('dialog');
  const card = page.locator('[data-part=ask-decision]');
  if ((page.viewportSize()?.width ?? 1280) >= 900) await expect(page.locator('[data-part=return]')).toBeVisible();
  await expect(card.getByRole('radio').first()).toBeVisible();
  await visit('Fleet · décision', null);

  await card.getByRole('radio').first().check();
  await visit('Décision · option choisie', 'Continuer');
  await card.getByRole('button', { name: 'Continuer' }).click();
  await card.getByRole('textbox').fill('Infobulle');
  await card.getByRole('button', { name: 'Continuer' }).click();
  await card.getByRole('checkbox').first().check();
  await visit('Décision · dernière étape', 'Relire');
  await card.getByRole('button', { name: 'Relire', exact: true }).click();
  await visit('Décision · relecture', 'Envoyer les 3 réponses');
  // The question changes as the answer leaves: a reading that saw it before would take the button away.
  const { handle } = rig.chat;
  rig.chat.handle = (q) => {
    if (q.answer) rig.chat.decisions.flags.change = 'replace';
    return handle(q);
  };
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByText('Ouvrir la version actuelle')).toBeVisible();
  rig.chat.handle = handle;
  await visit('Décision · conflit', 'Ouvrir la version actuelle');
  await awake(page);
  await card.getByRole('button', { name: 'Ouvrir la version actuelle' }).click();
  await expect(card.getByRole('button', { name: 'Vérifier et continuer' })).toBeVisible();
  await awake(page);
  await card.getByRole('button', { name: 'Vérifier et continuer' }).click();
  await card.getByRole('radio').first().check();
  await card.getByRole('button', { name: 'Continuer' }).click();
  await card.getByRole('button', { name: 'Continuer' }).click();
  await card.getByRole('button', { name: 'Relire', exact: true }).click();
  await expect(card.getByRole('button', { name: 'Envoyer les 3 réponses' })).toBeVisible();
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(page.locator('[data-part=answered]')).toHaveCount(3);
  await visit('Décision · envoyée', null);
  rig.chat.decisions.flags.change = 'none';

  await page.getByRole('main').focus();
  await page.keyboard.press('r');
  await visit('Reviews', null);
  for (const key of ['?', 'Control+k']) {
    await page.keyboard.press(key);
    await visit(key === '?' ? 'Aide' : 'Recherche', null);
    await page.keyboard.press('Escape');
  }

  await page.keyboard.press('0');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await visit('Ta PR · détail', null);
  const entry = page.getByRole('button', { name: 'Voir le résultat' });
  if (!(await entry.isVisible())) await page.locator('[data-part=sheet] .order-foot button').first().click();
  await entry.click();
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  await visit('Résultat', 'Préparer la section Vérifications');
  await dialog.getByText('Compléter', { exact: true }).click();
  await visit('Résultat · observation', null);
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Demander une correction').click();
  await visit('Résultat · correction vide', null);
  await dialog.getByLabel('Ce qui doit changer').fill('Revoir la marge');
  await visit('Résultat · correction', 'Envoyer à l’agent');
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Voir les captures').click();
  await dialog.getByText('Préparer le partage des captures').click();
  await visit('Résultat · partage', 'Partager ces deux captures');
  await dialog.getByText('Retour').click();
  await dialog.getByText('Préparer la section Vérifications').click();
  await visit('Résultat · publication', 'Publier sur la PR');
  rig.chat.proofs.flags.verified = true;
  await dialog.getByText('Publier sur la PR').click();
  await expect(dialog.getByRole('status')).toContainText('Publication confirmée');
  await visit('Résultat · publié', 'Demander une review');
  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await visit('Review · formulaire', 'Relire la demande');
  await dialog.getByText('Relire la demande').click();
  await visit('Review · relecture', 'Confirmer l’envoi dans Slack');
  await dialog.getByText('Confirmer l’envoi dans Slack').click();
  await visit('Review · confirmation', 'Envoyer la demande');
  await confirm(page, 'Envoyer la demande');
  await expect(dialog.getByText('Retirer le suivi')).toBeVisible();
  await visit('Review · livrée', null);
  rig.chat.proofs.push();
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/Aucun scénario vérifié/)).toBeVisible();
  await dialog.getByText('Retour au résultat').click();
  await visit('Résultat · révision sans preuve', 'Ajouter une vérification');
  rig.chat.proofs.flags.offline = true;
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await expect(dialog.getByText(/Impossible de vérifier cette PR/)).toBeVisible();
  await visit('Résultat · indisponible', null);
  await page.keyboard.press('Escape');
  return rig;
}

/** What opens, or goes off after a moment, is measured once it is there. A mark that turns has no end. */
export const settled = (page: Page) =>
  page.evaluate(async () => {
    const ending = document.getAnimations().filter((one) => one.effect?.getComputedTiming().endTime !== Infinity);
    await Promise.allSettled(ending.map((one) => one.finished));
  });

/** After the pointer leaves, the reading area needs a frame to take back the room of a card. */
async function handsOff(page: Page) {
  await page.mouse.move(0, 0);
  await expect
    .poll(() =>
      page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('[data-part=split] [data-part=opening]')]
          .filter((el) => el.getClientRects().length)
          .map((el) => [`${el.offsetHeight}px`, el.closest<HTMLElement>('[data-part=split]')!.style.getPropertyValue('--opening')])
          .filter(([takes, given]) => takes !== given),
      ),
    )
    .toEqual([]);
}

/** Labels of the filled buttons in the top dialog, or else in the columns of the visible space. */
export async function filled(page: Page) {
  await handsOff(page);
  await settled(page);
  return page.evaluate(() => {
    const dialogs = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const probe = document.body.appendChild(document.createElement('i'));
    probe.style.color = 'var(--primary)';
    const full = [getComputedStyle(probe).color, getComputedStyle(document.body).color];
    probe.remove();
    return [...(dialogs[dialogs.length - 1] ?? document.querySelector('[data-part=split]')!).querySelectorAll('button')]
      .filter((b) => b.checkVisibility({ visibilityProperty: true }) && full.includes(getComputedStyle(b).backgroundColor))
      .map((b) => b.getAttribute('aria-label') ?? b.textContent);
  });
}

/**
 * What falls short of the contrast it needs in the top surface: 3:1 for the outline
 * of a field, 4.5:1 for a text or the hint of an empty field, against what is drawn
 * behind it. A button has its word. Without a dialog, the fields of the bar and of the
 * other columns count too.
 */
export function faint(page: Page, what: 'outlines' | 'texts' = 'outlines') {
  return page.evaluate((what) => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    // The canvas resolves every colour syntax the browser may report.
    function over(colors: string[], opacity = 1) {
      canvas.globalCompositeOperation = 'copy';
      canvas.fillStyle = 'white';
      canvas.fillRect(0, 0, 1, 1);
      canvas.globalCompositeOperation = 'source-over';
      colors.forEach((color, i) => {
        // The opacity fades the ink, the last layer, on top of its own alpha.
        canvas.globalAlpha = i === colors.length - 1 ? opacity : 1;
        canvas.fillStyle = color;
        canvas.fillRect(0, 0, 1, 1);
      });
      canvas.globalAlpha = 1;
      return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
    }
    const light = (rgb: number[]) =>
      rgb
        .map((v) => v / 255)
        .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    function ratio(a: number[], b: number[]) {
      const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
      return (high + 0.05) / (low + 0.05);
    }
    /** The ground of each box around, and the shade that the hand lays over it. */
    function backdrop(el: Element | null): string[] {
      if (!el) return [];
      const style = getComputedStyle(el);
      return [...backdrop(el.parentElement), style.backgroundColor, ...(style.backgroundImage === 'none' ? [] : [style.getPropertyValue('--shade')])];
    }
    const dialogs = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const top = dialogs[dialogs.length - 1];
    if (what === 'texts') {
      const surface = top ?? document.body;
      const hints = [...surface.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')]
        .filter((el) => el.placeholder.trim() && el.matches(':placeholder-shown:not(:disabled)'))
        .filter((el) => el.checkVisibility({ visibilityProperty: true }))
        .flatMap((el) => {
          const around = backdrop(el);
          const { color, opacity } = getComputedStyle(el, '::placeholder');
          const value = ratio(over([...around, color], parseFloat(opacity)), over(around));
          return value < 4.5 ? [el.placeholder + ' · ' + value.toFixed(2)] : [];
        });
      const texts = [...surface.querySelectorAll<HTMLElement>('*')]
        .filter((el) => [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent!.trim()))
        .filter((el) => el.checkVisibility({ visibilityProperty: true }) && !el.matches('.sr-only, option'))
        .filter((el) => !el.closest(':disabled, [aria-disabled=true]'))
        .flatMap((el) => {
          const around = backdrop(el);
          const value = ratio(over([...around, getComputedStyle(el).color]), over(around));
          return value < 4.5 ? [el.textContent!.slice(0, 40) + ' · ' + value.toFixed(2)] : [];
        });
      return [...hints, ...texts];
    }
    const surfaces = top ? [top] : [...document.querySelectorAll('header:has(nav), main, #side-pane, #list-pane')];
    const fields = 'input:not([type=checkbox], [type=radio], [type=file]), textarea, select';
    return surfaces.flatMap((surface) =>
      [...surface.querySelectorAll<HTMLElement>(fields)]
        .filter(
          (el) =>
            el.getClientRects().length &&
            !el.matches(':disabled, [aria-disabled=true]') &&
            // Base UI Select adds a clipped form proxy beside the visible trigger.
            !el.matches('input[aria-hidden=true][tabindex="-1"]') &&
            !el.closest('[data-part=composer]'),
        )
        .flatMap((el) => {
          // A composer draws the outline around its field, not on it.
          let box: HTMLElement | null = el;
          while (box && box !== surface && !parseFloat(getComputedStyle(box).borderTopWidth))
            box = box.parentElement;
          const name = el.getAttribute('aria-label') || el.textContent || el.tagName;
          if (!box || box === surface) return [name + ' · aucun contour'];
          const around = backdrop(box.parentElement);
          const value = ratio(over([...around, getComputedStyle(box).borderTopColor]), over(around));
          return value < 3 ? [name + ' · ' + value.toFixed(2)] : [];
        }),
    );
  }, what);
}

/**
 * What takes the focus in the top surface without showing it well: a control has a whole ring of 2 px at 3:1, what is
 * only read has a line. A system that asks for more contrast gets the ring everywhere, in ink.
 */
export async function unmarked(page: Page) {
  await handsOff(page);
  // A script moves the focus like the keyboard once a key was the last thing pressed.
  await page.keyboard.press('Shift');
  await settled(page);
  const usual = await marks(page, false);
  await page.emulateMedia({ contrast: 'more' });
  const asked = await marks(page, true);
  await page.emulateMedia({ contrast: 'no-preference' });
  return [...usual, ...asked];
}

/**
 * How one control says that it has the keyboard: its ring, then the one it has once the system asks for more contrast,
 * as its width, its offset and whether it is in ink. A ring of another colour than `--ring` is none.
 */
export async function focusMark(page: Page, control: Locator) {
  const read = () =>
    control.evaluate((el) => {
      const probe = document.body.appendChild(document.createElement('i'));
      probe.style.color = 'var(--ring)';
      const own = getComputedStyle(probe).color;
      probe.remove();
      const { outlineStyle, outlineWidth, outlineOffset, outlineColor } = getComputedStyle(el);
      if (outlineStyle !== 'solid' || outlineColor !== own) return null;
      return {
        width: parseFloat(outlineWidth),
        offset: parseFloat(outlineOffset),
        ink: outlineColor === getComputedStyle(document.body).color,
      };
    });
  await expect.poll(read).not.toBeNull();
  const ring = await read();
  await page.emulateMedia({ contrast: 'more' });
  const asked = await read();
  await page.emulateMedia({ contrast: 'no-preference' });
  return { ring, asked };
}

/** The line that the reading area draws at its top when the keyboard is in it, or null. */
export const readingLine = (page: Page) =>
  page.locator('[data-part=split] > :has(> main)').evaluate((el) => {
    const line = getComputedStyle(el, '::before');
    if (line.content === 'none') return null;
    return { height: line.height, ink: line.backgroundColor === getComputedStyle(document.body).color };
  });

function marks(page: Page, asked: boolean) {
  return page.evaluate((asked) => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    /** The last colour is as strong as what is drawn there. */
    function over(colors: string[], strength = 1) {
      canvas.globalCompositeOperation = 'copy';
      canvas.fillStyle = 'white';
      canvas.fillRect(0, 0, 1, 1);
      canvas.globalCompositeOperation = 'source-over';
      colors.forEach((color, i) => {
        canvas.globalAlpha = i === colors.length - 1 ? strength : 1;
        canvas.fillStyle = color;
        canvas.fillRect(0, 0, 1, 1);
      });
      canvas.globalAlpha = 1;
      return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
    }
    const strengthOf = (el: Element | null): number =>
      el ? parseFloat(getComputedStyle(el).opacity) * strengthOf(el.parentElement) : 1;
    const light = (rgb: number[]) =>
      rgb
        .map((v) => v / 255)
        .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
        .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    const ratio = (a: number[], b: number[]) => {
      const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
      return (high + 0.05) / (low + 0.05);
    };
    const backdrop = (el: Element | null): string[] =>
      el ? [...backdrop(el.parentElement), getComputedStyle(el).backgroundColor] : [];
    const dialogs = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const surface = dialogs[dialogs.length - 1] ?? document.body;
    const ink = getComputedStyle(document.body).color;
    const main = document.querySelector('main')!;
    const before = document.activeElement as HTMLElement;
    const pointer = main.hasAttribute('data-pointer-focus');
    main.removeAttribute('data-pointer-focus');
    const still = document.head.appendChild(document.createElement('style'));
    still.textContent = '*, *::before, *::after { transition: none !important }';

    // A field shows it on the box around it, a choice on its row, a line of the factory on what covers it, the
    // reading area over its column.
    const boxes = (el: HTMLElement) =>
      [el, el.parentElement, el.parentElement?.parentElement, el.firstElementChild].filter((box) => !!box);
    const parts = (el: HTMLElement) =>
      boxes(el).flatMap((box) =>
        ['', '::before', '::after']
          .map((part) => ({ box, part, style: getComputedStyle(box, part) }))
          .filter(({ part, style }) => !part || style.content !== 'none'),
      );
    /** The side of a ring that its scroller or the window hides, although that side of its box shows. */
    const isCut = (box: Element, part: string, style: CSSStyleDeclaration) => {
      const own = box.getBoundingClientRect();
      const { scrollMarginTop, scrollMarginBottom } = getComputedStyle(box);
      const tall = own.height + parseFloat(scrollMarginTop) + parseFloat(scrollMarginBottom);
      /** A short window can leave less room than a block takes: its ring then needs room in all that scrolls. */
      const fits = (at: Element) => {
        const { overflowY, scrollPaddingTop, scrollPaddingBottom } = getComputedStyle(at);
        return !/auto|scroll/.test(overflowY) || tall <= at.clientHeight - (parseFloat(scrollPaddingTop) || 0) - (parseFloat(scrollPaddingBottom) || 0);
      };
      /** How far it goes past its box, more so when what covers the box draws it. */
      const out = (side: 'left' | 'top' | 'right' | 'bottom') =>
        parseFloat(style.outlineOffset) + parseFloat(style.outlineWidth) - 0.5 - ((part && parseFloat(style[side])) || 0);
      const { clientWidth, clientHeight } = document.documentElement;
      const hides = (left: number, top: number, right: number, bottom: number) =>
        (own.left >= left && own.left - out('left') < left) ||
        (own.top >= top && own.top - out('top') < top) ||
        (own.right <= right && own.right + out('right') > right) ||
        (own.bottom <= bottom && own.bottom + out('bottom') > bottom);
      for (let at: Element | null = box; at; at = at.parentElement) {
        const { overflowX, overflowY, position } = getComputedStyle(at);
        if ((part || at !== box) && (overflowX !== 'visible' || overflowY !== 'visible')) {
          const area = at.getBoundingClientRect();
          const [x, y] = [area.left + at.clientLeft, area.top + at.clientTop];
          const [top, bottom] = fits(at) ? [y, y + at.clientHeight] : [y - at.scrollTop, y - at.scrollTop + at.scrollHeight];
          if (hides(x, top, x + at.clientWidth, bottom)) return true;
        }
        if (position === 'fixed') break;
      }
      return hides(0, 0, clientWidth, clientHeight);
    };
    const rings = (el: HTMLElement) =>
      parts(el).filter(({ style }) => style.outlineStyle === 'solid' && parseFloat(style.outlineWidth) >= 2);
    const fault = (el: HTMLElement) => {
      const [ring] = rings(el);
      if (!ring) return 'sans anneau';
      const { box, part, style } = ring;
      if (asked && style.outlineColor !== ink) return 'sans anneau';
      const around = backdrop(box.parentElement);
      const strength = strengthOf(box);
      const grounds = [over(around), ...(parseFloat(style.outlineOffset) < 0 ? [over(backdrop(box), strength)] : [])];
      const drawn = strength * (part ? parseFloat(style.opacity) : 1);
      const least = Math.min(...grounds.map((ground) => ratio(over([`rgb(${ground})`, style.outlineColor], drawn), ground)));
      if (least < 3) return 'anneau pâle ' + least.toFixed(2);
      return isCut(box, part, style) ? 'anneau coupé' : undefined;
    };
    const look = (el: HTMLElement) =>
      boxes(el).flatMap((box) =>
        ['', '::before', '::after'].map((part) => {
          const style = getComputedStyle(box, part);
          if (part && style.content === 'none') return { colors: [], shadow: 'none' };
          const around = backdrop(part ? box : box.parentElement);
          const ground = [...around, style.backgroundColor];
          return {
            colors: [
              over(ground),
              ...(['Top', 'Right', 'Bottom', 'Left'] as const).map((side) =>
                parseFloat(style[`border${side}Width`]) ? over([...ground, style[`border${side}Color`]]) : [],
              ),
            ],
            shadow: style.boxShadow,
          };
        }),
      );
    /** Eight levels out of 255 on one channel: less than that, nobody sees it. */
    const differs = (a: number[], b: number[]) =>
      a.length !== b.length || a.some((v, i) => Math.abs(v - b[i]) >= 8);
    const bare = [...surface.querySelectorAll<HTMLElement>('button, a[href], input, textarea, select, summary, [tabindex]')]
      // What keeps its place while hidden cannot take the focus.
      .filter((el) => el.checkVisibility({ visibilityProperty: true }) && !el.matches(':disabled') && !el.closest('[inert]'))
      // Base UI hides its guards and the form proxy of a Select. What floats passes the focus on to a control,
      // and `outline-none` is said by a title that needs no mark.
      .filter((el) => !el.matches('[aria-hidden=true], [role=dialog], [role=menu], [role=listbox], [cmdk-root], [tabindex="-1"].outline-none'))
      .flatMap((el) => {
        const name = el.getAttribute('aria-label') || el.textContent || el.tagName;
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        if (parts(el).some(({ style }) => style.outlineStyle !== 'none' && parseFloat(style.outlineWidth))) return [name + ' · anneau sans clavier'];
        const rest = look(el);
        const places: [Element, number, number][] = [];
        for (let at = el.parentElement; at; at = at.parentElement) places.push([at, at.scrollLeft, at.scrollTop]);
        // As the keyboard does it: the browser brings the control into view, with the room that its margins ask for.
        el.focus();
        const read = () => {
          if (asked || !el.matches('main, .order-one, [role=tabpanel], ul, [data-part=subject]')) return fault(el);
          const seen = look(el).some(
            ({ colors, shadow }, i) =>
              colors.some((color, side) => differs(color, rest[i].colors[side] ?? [])) ||
              (shadow !== 'none' && shadow !== rest[i].shadow),
          );
          return seen ? undefined : 'rien ne change';
        };
        const found = read();
        for (const [at, left, top] of places) at.scrollTo(left, top);
        return found ? [`${name} · ${found}`] : [];
      });
    if (before === document.body) (document.activeElement as HTMLElement).blur();
    else before.focus({ preventScroll: true });
    still.remove();
    if (pointer) main.setAttribute('data-pointer-focus', '');
    return bare;
  }, asked);
}

/**
 * What breaks the shapes of the app: texts of 14, 16 and 24 px, corners of 9 px for a card, 8 px for a control, 6 px
 * for what sits inside and 5 px for a key, a round mark, and a shadow under what floats over the page, nowhere else:
 * a hairline has one of 2 px at most. The facts of the day, those of a request or a call, the words of a place in the bar and its
 * name on a phone held sideways have a size, what stands open on the day has another, and so has a title on a phone. A
 * large screen has them all one eighth larger.
 */
export function shapes(page: Page) {
  return page.evaluate(() => {
    const root = parseFloat(getComputedStyle(document.documentElement).fontSize) / 16;
    const small = '[data-part=tab-word], [data-part=call] *' + (matchMedia('(height < 35rem)').matches ? ', [data-part=thumb] [data-part=tab-name]' : '');
    const sizes = (el: Element) =>
      [14, 16, 24, ...(el.closest('#day-pane, [data-part=project], [data-part=sheet]') ? [12.5, 18, 22] : el.closest('[data-part=priority]') ? [12.5, 22] : el.matches(small) ? [12.5] : [])].map((size) => size * root + 'px');
    /** Words of its own, or the ones typed in it. The sign of Fleet is a drawing made of two letters. */
    const writes = (el: Element) =>
      el.matches('input, textarea, select') ||
      [...el.childNodes].some(({ nodeType, textContent }) => nodeType === 3 && !['', 'f_'].includes(textContent!.trim()));
    const floating =
      '[role=dialog], [role=alertdialog], [role=menu], [role=listbox], [role=tooltip], [data-part=follow-latest]';
    return [...document.querySelectorAll<HTMLElement>('body, body *')]
      .filter((el) => el.checkVisibility({ visibilityProperty: true }) && !el.closest('svg'))
      .flatMap((el) => {
        const style = getComputedStyle(el);
        const { width, height } = el.getBoundingClientRect();
        const name = el.tagName.toLowerCase() + ' · ' + (el.getAttribute('aria-label') || el.textContent!.slice(0, 40));
        const [short, long] = [width, height].sort((a, b) => a - b);
        const drawn = style.backgroundColor !== 'rgba(0, 0, 0, 0)' || style.borderTopWidth !== '0px';
        const mark = drawn && short >= 4 * root && long <= 12 * root && !el.textContent!.trim();
        const allowed = (mark ? [] : [0, 5, 6, 8, 9]).map((radius) => radius * root + 'px');
        const round = (radius: string) =>
          (mark || el.matches('[type=radio]')) && parseFloat(radius) >= (radius.endsWith('%') ? 50 : long / 2);
        /** A ground that stops at the clear edge of its button is less round than it. */
        const seen = (radius: string) => (style.backgroundClip === 'padding-box' && style.borderLeftColor === 'rgba(0, 0, 0, 0)' ? parseFloat(radius) - parseFloat(style.borderLeftWidth) + 'px' : radius);
        const corner = [
          style.borderTopLeftRadius,
          style.borderTopRightRadius,
          style.borderBottomRightRadius,
          style.borderBottomLeftRadius,
        ].find((radius) => !allowed.includes(seen(radius)) && !round(radius));
        // Each shadow reads « colour x y blur spread », with `inset` at its end when it is one.
        const cast = style.boxShadow
          .split(/,(?![^(]*\))/)
          .filter((shadow) => shadow !== 'none' && !shadow.includes('inset'))
          .some((shadow) => {
            const [x, y, blur, spread] = shadow.replace(/^\s*\w+\([^)]*\)/, '').trim().split(/\s+/).map(parseFloat);
            // The ground of a line goes on past its two sides, by min(0.75rem, 3.5vw) at most.
            return Math.abs(x) > (el.matches('.bleed') ? Math.min(12 * root, 0.035 * innerWidth) + 0.05 : 1) || Math.abs(y) > 1 || blur > 2 || spread > 1;
          });
        return [
          ...(writes(el) && !sizes(el).includes(style.fontSize) ? [name + ' · texte ' + style.fontSize] : []),
          ...(corner ? [name + ' · coin ' + corner] : []),
          ...(cast && !el.matches(floating) ? [name + ' · ombre'] : []),
        ];
      });
  });
}

/**
 * What wears the attention colour: `pastille` for a dot, the label beside a sign, and
 * `mots · …` for words, which never do: orange is too light for them on a tinted line.
 */
export function attention(page: Page, allowed?: string) {
  return page.evaluate((allowed) => {
    const probe = document.body.appendChild(document.createElement('i'));
    probe.style.color = 'var(--attention)';
    const orange = getComputedStyle(probe).color;
    probe.remove();
    const ok = allowed ? new Set([...document.querySelectorAll(allowed)].map((el) => el.textContent ?? '')) : null;
    return [...document.querySelectorAll('body *')]
      .filter((el) => el.checkVisibility() && !el.parentElement!.closest('svg'))
      .filter((el) => {
        const s = getComputedStyle(el);
        return (
          s.color === orange ||
          s.backgroundColor === orange ||
          (s.borderTopColor === orange && s.borderTopWidth !== '0px') ||
          (s.outlineColor === orange && s.outlineStyle !== 'none')
        );
      })
      .map((el) =>
        el.matches('[data-part=dot]') ? 'pastille' : el.matches('svg') ? el.parentElement!.textContent! : 'mots · ' + el.textContent,
      )
      .filter((text) => !ok?.has(text));
  }, allowed);
}

/**
 * What the screen still says as the daemon writes it: a slug, a ticket in a name, a fact or a state in English, the
 * date of a machine. A tooltip gives the whole name, so a ticket is at home there. Where a page gives one `whole` name
 * too, that name alone is left out, not what stands beside it.
 */
export function raw(page: Page, whole = '') {
  return page.evaluate((whole) => {
    const slug = /\b(?:prd|eng)-\d+-[a-z]/i;
    const rawTicket = /\b(?:prd|eng)-\d+\b/;
    const machine = [
      /\b(?:Working|Idle|Sleeping|Starting|Pane blocked|Answer question|Merged|Finishing after|Failed|Queued|Stopped)\b/,
      /\b(?:Checks (?:running|failed)|Awaiting review|Changes requested|Ready to merge|Conflicts with base|Draft PR)\b/,
      /\b(?:working|sleeping|blocked|resolved|failed|starting|stopped|needs|progress|idle|waiting|pending|running|gone)\b/,
      /\b(?:last tool|note:|le chief décide)/,
      /\b\d\d\/\d\d\/\d{4}\b|\b\d{4}-\d\d-\d\d/,
      // « à hier », « le 08:20 »: the word before a date is not the one of a sentence.
      /(?:^|\s)(?:à|le|au|avant|de) (?:hier|lundi|mardi|mercredi|jeudi|vendredi|samedi|dimanche),|\ble \d\d:\d\d/,
      /(?:^|\s)(?:à|de) \d{1,2}(?:er)? (?:janv|févr|mars|avr|mai|juin|juil|août|sept|oct|nov|déc)/,
    ];
    const left = (text: string) => (whole ? text.replaceAll(whole, ' ') : text);
    return [...document.querySelectorAll<HTMLElement>('body *')]
      .filter((el) => el.checkVisibility({ visibilityProperty: true }))
      .flatMap((el) => {
        const own = [...el.childNodes].filter(({ nodeType }) => nodeType === 3).map((text) => text.textContent).join('');
        const typed = el.matches('input, textarea') ? (el as HTMLInputElement).value : '';
        const texts = [own, typed, ...['aria-label', 'placeholder', 'alt'].map((name) => el.getAttribute(name) ?? '')];
        return [
          ...texts.filter((text) => [slug, /\b(?:PRD|ENG)-\d+\b/i, ...machine].some((rule) => rule.test(left(text)))),
          ...(el.title && [slug, rawTicket, ...machine].some((rule) => rule.test(left(el.title))) ? ['title · ' + el.title] : []),
        ];
      });
  }, whole);
}

/**
 * Visible elements whose ground has a hue. A colour is a sign, a word or a line of code, never
 * what stands behind them: only a mark without a word, 12 px at most, is painted with one, what
 * changed while the owner answered, the card of a work that calls and a changed line. The greys lean to blue
 * by 8 levels of 255 at most, and to nothing else.
 */
export function tinted(page: Page) {
  return page.evaluate(() => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    function hued(color: string) {
      canvas.globalCompositeOperation = 'copy';
      canvas.fillStyle = 'white';
      canvas.fillRect(0, 0, 1, 1);
      canvas.globalCompositeOperation = 'source-over';
      canvas.fillStyle = color;
      canvas.fillRect(0, 0, 1, 1);
      const [r, g, b] = canvas.getImageData(0, 0, 1, 1).data;
      return b < Math.max(r, g) || b - Math.min(r, g) > 8;
    }
    return [...document.querySelectorAll<HTMLElement>('body, body *')]
      .filter((el) => el.checkVisibility() && !el.closest('svg, [data-part=request-news], ins') && !el.matches('[data-part=code-line][data-sign], [data-sign] > [data-part=number], [data-part=call], [data-part=call-open]'))
      .filter((el) => {
        const own = el.getBoundingClientRect();
        return ['', '::before', '::after'].some((part) => {
          const style = getComputedStyle(el, part);
          if (part && style.content === 'none') return false;
          const width = part ? parseFloat(style.width) : own.width;
          const height = part ? parseFloat(style.height) : own.height;
          if (width <= 12 && height <= 12 && !el.textContent!.trim()) return false;
          return hued(style.backgroundColor);
        });
      })
      .map((el) => el.tagName.toLowerCase() + ' · ' + el.textContent!.slice(0, 40));
  });
}

/**
 * What the window really shows, as a calm window counts it. The words are those of each column, without the past of
 * the conversation, the field and its line, nor the sign of Fleet, a drawing made of two letters.
 * The sizes and the height of the bar are in pixels before enlargement.
 */
export function inSight(page: Page) {
  return page.evaluate(() => {
    const root = parseFloat(getComputedStyle(document.documentElement).fontSize) / 16;
    /** Nothing covers its middle. A control stretched over its row has no ground, and covers nothing. */
    const shows = (el: Element, { left, top, width, height }: DOMRect) => {
      const at = document
        .elementsFromPoint(left + width / 2, top + height / 2)
        .find((one) => el.contains(one) || getComputedStyle(one).backgroundColor !== 'rgba(0, 0, 0, 0)');
      return !!at && el.contains(at);
    };
    const seen = (el: Element) => shows(el, el.getBoundingClientRect());
    const name = (el: Element) =>
      el.getAttribute('aria-label') ?? (el as HTMLInputElement).labels?.[0]?.textContent ?? el.textContent!;
    const sizes = new Set<number>();
    const words = (column: Element) => {
      const texts = document.createTreeWalker(column, NodeFilter.SHOW_TEXT);
      const range = document.createRange();
      const read: string[] = [];
      for (let text = texts.nextNode(); text; text = texts.nextNode()) {
        const around = text.parentElement!;
        if (!around.checkVisibility({ visibilityProperty: true }) || around.closest('.sr-only, svg')) continue;
        for (const { index, 0: word } of text.textContent!.matchAll(/\S*[\p{L}\p{N}]\S*/gu)) {
          if (word === 'f_') continue;
          range.setStart(text, index);
          range.setEnd(text, index + word.length);
          if (!shows(around, range.getBoundingClientRect())) continue;
          sizes.add(parseFloat(getComputedStyle(around).fontSize) / root);
          if (!around.closest('[data-part=message], [data-part=composer]')) read.push(word);
        }
      }
      return read;
    };
    const all = (what: string, within: ParentNode = document) => [...within.querySelectorAll(what)].filter(seen).map(name);
    const controls = 'button, a[href], summary, textarea, input';
    const foot = document.querySelector('[data-part=composer]')!.getBoundingClientRect();
    const bar = document.querySelector('header')!.getBoundingClientRect();
    const columns = [...document.querySelectorAll('[data-part=split] > :not([data-part=edge])')];
    return {
      columns: columns.map((column) => words(column).join(' ')),
      sizes: [...sizes],
      clicks: all(controls),
      /** Those of each column. The others are in the bar. */
      inside: columns.map((column) => all(controls, column)),
      fields: all('textarea, input:not([type=radio], [type=checkbox], [type=file])'),
      bar: bar.height / root,
      /** Under a finger the bar stands at the foot of the window: what is written stands on it. */
      under: Math.round((bar.top > foot.top ? bar.top : innerHeight) - foot.bottom),
    };
  });
}
