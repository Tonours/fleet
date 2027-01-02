import { expect, test, type Page, type Route } from '@playwright/test';
import { large } from './phone';
import { open, plus, poll, today } from './rig';

/** From a line to a long page, and each way for a reply to end. */
const uneven = [1, 9, 2, 14, 4, 1, 6];
const ends = [
  'Fin.', '- un\n- deux', '| a | b |\n| --- | --- |\n| 1 | 2 |', '```\ncode\n```', '> cité', '## Titre', '---',
  '- un\n  - deux\n    1. trois\n- quatre\n  - cinq', '> - cité', '- un\n\n  | a |\n  | --- |\n  | 1 |', 'https://github.com/atelier/portail/pull/102',
];
const part = 'Le fil a terminé la vérification, voir https://github.com/atelier/portail/pull/101 et ce qui le suit dans la page.\n\n';
const reply = (n: number) => `Repère${n}x. ${part.repeat(uneven[n % 7])}${ends[n % ends.length]}`;
const turn = (n: number, message = 'Question ' + n) => ({
  operation: 'op' + n, conversation: 'global', previous: n, seq: n + 1, recipient: 'chief' as const,
  message, sent: n * 1000, state: 'answered' as const, reply: reply(n), finished: n * 1000 + 500,
});

const messages = (page: Page) => page.locator('[data-part=transcript] > article');

async function start(page: Page, change: (turns: ReturnType<typeof turn>[]) => void = () => {}, onDay = false) {
  let tick = 0;
  const rig = await open(page, (board) => {
    board.at = new Date(Date.parse(board.at) + 1000 * ++tick).toISOString();
  }, true, false, {
    today: onDay,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['web'] });
      const turns = Array.from({ length: 20 }, (_, n) => turn(n));
      change(turns);
      chat.turns.push(...turns);
    },
  });
  await expect(messages(page)).toHaveCount(20);
  await drawn(page);
  return rig;
}

/** An engine that would cut the tint of a control at the edge of its message. It draws them all. */
const drawsAll = (page: Page) =>
  page.addInitScript(() => {
    const supports = CSS.supports.bind(CSS) as (...what: string[]) => boolean;
    CSS.supports = (...what: string[]) => what[0] !== 'overflow-clip-margin' && supports(...what);
  });

const drawn = (page: Page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(done)))));

/** Where the messages stand, where they would if all of them were drawn as plain blocks, and how many are not drawn. */
const places = (page: Page) =>
  page.evaluate(() => {
    const all = [...document.querySelectorAll('[data-part=transcript] > article')];
    const main = document.querySelector('main')!;
    const read = () => [...all.map((one) => Math.round(one.getBoundingClientRect().top + main.scrollTop)), main.scrollHeight];
    const skipped = all.filter((one) => !one.firstElementChild!.checkVisibility({ contentVisibilityAuto: true })).length;
    const stand = read();
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('[data-part=transcript] > article { content-visibility: visible !important; display: block !important }');
    document.adoptedStyleSheets.push(sheet);
    const real = read();
    document.adoptedStyleSheets.pop();
    return { skipped, stand, real };
  });

/** Off screen, some are not drawn, and none has another height than its own. */
async function honest(page: Page) {
  await drawn(page);
  const { skipped, stand, real } = await places(page);
  /** The measure leaves the messages in view undrawn until the next frame. */
  await drawn(page);
  expect(skipped).toBeGreaterThan(5);
  expect(stand).toEqual(real);
}

/** Reads from the middle of the conversation, and says where the first message in view stands from then on. */
async function read(page: Page, n = 11) {
  await page.getByRole('main').evaluate(async (main, n) => {
    const one = document.querySelectorAll('[data-part=transcript] > article')[n];
    main.scrollTop += one.getBoundingClientRect().top - main.getBoundingClientRect().top - 60;
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  }, n);
  const name = await messages(page).nth(n).getAttribute('data-turn-seq');
  return () => page.locator(`[data-turn-seq="${name}"]`).evaluate((one) => Math.round(one.getBoundingClientRect().top));
}

/** The frames that left a blank in place of a message, from now on. */
async function blanks(page: Page) {
  await page.evaluate(() => {
    const seen: string[] = ((window as unknown as { blanks: string[] }).blanks = []);
    const main = document.querySelector('main')!;
    const look = () => {
      const { top, bottom } = main.getBoundingClientRect();
      for (const one of document.querySelectorAll('[data-part=transcript] > article')) {
        const at = one.getBoundingClientRect();
        if (at.bottom > top && at.top < bottom && !one.firstElementChild!.checkVisibility({ contentVisibilityAuto: true })) seen.push(one.textContent!.slice(0, 20));
      }
      requestAnimationFrame(look);
    };
    look();
  });
  return () => page.evaluate(() => (window as unknown as { blanks: string[] }).blanks);
}

/** How many times a message was given a style from here on. */
async function measured(page: Page) {
  await page.evaluate(() => {
    const counts = window as unknown as { measured: number };
    counts.measured = 0;
    new MutationObserver((all) => (counts.measured += all.length)).observe(document.querySelector('[data-part=transcript]')!, { subtree: true, attributeFilter: ['style'] });
  });
  return () => page.evaluate(() => (window as unknown as { measured: number }).measured);
}

test('a message under the hand is not measured again', { tag: '@flow' }, async ({ page }) => {
  await start(page, (turns) => Object.assign(turns[19], { steps }));
  const line = messages(page).last().locator('summary').first();
  await line.scrollIntoViewIfNeeded();
  await page.mouse.move(2, 2);
  await drawn(page);
  const times = await measured(page);
  await line.hover();
  await page.mouse.down();
  await expect(line).toHaveAttribute('data-press', '');
  await page.mouse.move(2, 2);
  await expect(line).not.toHaveAttribute('data-press');
  await expect(line).not.toHaveAttribute('data-back');
  await page.mouse.up();
  await drawn(page);
  expect(await times()).toBe(0);
});

test('messages at rest are not measured again', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const times = await measured(page);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(messages(page).last()).toBeHidden();
  await page.keyboard.press('0');
  await expect(messages(page).last()).toBeVisible();
  await page.getByRole('main').hover();
  for (let i = 0; i < 10; i++) {
    await page.mouse.wheel(0, -300);
    await drawn(page);
  }
  await poll(page);
  await drawn(page);
  /** What shows after the way back can be drawn once more, never all of them. */
  expect(await times()).toBeLessThan(10);
});

test('one screen in either direction is ready before the next scroll event', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await start(page);
  await read(page);
  await honest(page);
  const deferred = await page.getByRole('main').evaluate((main) => {
    const { top, bottom, height } = main.getBoundingClientRect();
    return [...main.querySelectorAll('[data-part=transcript] > article')].filter((one) => {
      const at = one.getBoundingClientRect();
      return at.bottom > top - height && at.top < bottom + height && getComputedStyle(one).contentVisibility === 'auto';
    }).map((one) => one.getAttribute('data-turn-seq'));
  });
  expect(deferred).toEqual([]);
});

for (const [width, height] of [[1280, 800], [900, 720], [412, 915]] as const)
  test(`messages off screen are not drawn and move nothing, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await start(page);
    await honest(page);
    const main = page.getByRole('main');
    const long = await main.evaluate((el) => el.scrollHeight);
    const blank = await blanks(page);
    await main.hover();
    for (let up = await main.evaluate((el) => el.scrollTop); up > 0; up = await main.evaluate((el) => el.scrollTop)) {
      await page.mouse.wheel(0, -600);
      await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBeLessThan(up);
      expect(await main.evaluate((el) => el.scrollHeight)).toBe(long);
    }
    expect(await blank()).toEqual([]);
    await honest(page);
  });

test('a last message off screen takes the space of the others once one follows it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(large.viewport);
  const rig = await start(page);
  /** It comes after what waits, at the very end, and the owner goes up to read. */
  rig.chat.turns.push(turn(20));
  await poll(page);
  await expect(messages(page).last()).toContainText('Question 20');
  await read(page, 3);
  rig.chat.turns.push(turn(21));
  await poll(page);
  await expect(messages(page).last()).toContainText('Question 21');
  await honest(page);
});

test('the oldest of many answers keeps its distance', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, undefined, true, false, {
    prepare(chat) {
      chat.turns.push(turn(0));
      chat.state.answers = Array.from({ length: 201 }, (_, n) => ({
        id: 'a' + n, at: new Date(2000 + n * 1000).toISOString(), thread: 't0', asker: null, question: 'Je continue ?', answer: 'Oui ' + n, decision: 'd' + n, state: 'delivered' as const,
      }));
    },
  });
  await expect(page.getByText(/réponses au plus/)).toBeAttached();
  await honest(page);
});

test('a message has the same height drawn or not, whatever space ends it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await page.addInitScript(() =>
    addEventListener('DOMContentLoaded', () => {
      const sheet = document.head.appendChild(document.createElement('style'));
      sheet.textContent = '.reading-copy > :last-child { margin-bottom: 40px !important }';
    }));
  await start(page);
  const long = () => page.getByRole('main').evaluate((el) => el.scrollHeight);
  const before = await long();
  await page.getByRole('main').evaluate((el) => (el.scrollTop = 0));
  await drawn(page);
  expect(await long()).toBe(before);
});

test('a jump and a way back to Fleet leave no blank', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await page.keyboard.press('0');
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await page.keyboard.press('f');
  await expect(messages(page).last()).toBeVisible();
  const blank = await blanks(page);
  const main = page.getByRole('main');
  for (const to of [0, 1e6, 3000]) {
    await main.evaluate((el, to) => (el.scrollTop = to), to);
    await drawn(page);
  }
  /** From the top nothing scrolls on the way back. */
  for (const top of [3000, 1e6, 0]) {
    await main.evaluate((el, top) => (el.scrollTop = top), top);
    await drawn(page);
    await page.keyboard.press('Alt+1');
    await expect(messages(page).last()).toBeHidden();
    await page.keyboard.press('f');
    await expect(messages(page).last()).toBeVisible();
    await drawn(page);
  }
  expect(await blank()).toEqual([]);
});

test('messages that come behind another space have their height as soon as Fleet shows', { tag: '@flow' }, async ({ page }) => {
  /** Some engines also tell the size of what does not show: 0. */
  await page.addInitScript(() => {
    window.ResizeObserver = class extends ResizeObserver {
      constructor(private told: ResizeObserverCallback) {
        super(told);
      }
      observe(target: Element, options?: ResizeObserverOptions) {
        super.observe(target, options);
        if (!target.getClientRects().length)
          requestAnimationFrame(() => this.told([{ target, contentRect: new DOMRect() } as unknown as ResizeObserverEntry], this));
      }
    };
  });
  await start(page);
  await page.keyboard.press('0');
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await page.keyboard.press('f');
  await expect(messages(page).last()).toBeVisible();
  const at = await read(page);
  const before = await at();
  await page.keyboard.press('Alt+1');
  await expect(messages(page).last()).toBeHidden();
  /** Nothing is read there, but what the Chief says by itself comes with the board. */
  await messages(page).nth(3).evaluate((one) => {
    for (let i = 0; i < 6; i++) {
      const copy = one.cloneNode(true) as HTMLElement;
      copy.removeAttribute('style');
      copy.removeAttribute('data-turn-seq');
      one.parentElement!.append(copy);
    }
  });
  /** From its first frame on, the page is as long as it stays. */
  const lengths = page.evaluate(async () => {
    const main = document.querySelector('main')!;
    const seen = new Set<number>();
    for (let frames = 0; frames < 10; ) {
      await new Promise(requestAnimationFrame);
      if (!document.querySelector('[data-part=transcript]')!.getClientRects().length) continue;
      seen.add(main.scrollHeight);
      frames++;
    }
    return seen.size;
  });
  await page.keyboard.press('f');
  expect(await lengths).toBe(1);
  await honest(page);
  await expect(messages(page)).toHaveCount(26);
  expect(await at()).toBe(before);
});

for (const [width, height] of [[1280, 800], [900, 720], [412, 915]] as const)
  test(`the first way from the day to Fleet leaves no blank and shows its end, ${width} px`, { tag: '@flow' }, async ({ page, context }) => {
    const whole = await context.newPage();
    await drawsAll(whole);
    const stood: number[][] = [];
    for (const one of [whole, page]) {
      await one.setViewportSize({ width, height });
      await one.bringToFront();
      await start(one, () => {}, true);
      await expect(today(one)).toHaveAttribute('aria-current', 'page');
      const seen = await blanks(one);
      if (width < 900) await one.locator('[data-part=open-exchange]').click();
      else await one.keyboard.press('f');
      await expect(messages(one).last()).toBeVisible();
      await drawn(one);
      expect(await seen()).toEqual([]);
      stood.push(await one.getByRole('main').evaluate((main) => [main.scrollTop, main.scrollHeight]));
    }
    expect(stood[1]).toEqual(stood[0]);
    await honest(page);
  });

for (const [away, key] of [['Aujourd’hui', '0'], ['Nouveau travail', 'n']] as const)
  test(`a phone that turns on ${away} comes back to what was read near the end`, { tag: '@flow' }, async ({ page, context }) => {
    const whole = await context.newPage();
    await drawsAll(whole);
    const stood: number[] = [];
    for (const one of [whole, page]) {
      await one.setViewportSize({ width: 915, height: 412 });
      await one.bringToFront();
      await start(one);
      await one.getByRole('main').evaluate((main) => main.scrollTo(0, main.scrollHeight - main.clientHeight - 150));
      await drawn(one);
      const all = one.locator('[data-part=transcript] > *');
      const first = await all.evaluateAll((all) => all.findIndex((el) => el.getBoundingClientRect().bottom > 120));
      await one.keyboard.press(key);
      if (key === 'n') await expect(one.locator('[data-part=new-work-page]')).toBeVisible();
      await drawn(one);
      await one.setViewportSize({ width: 412, height: 915 });
      await drawn(one);
      const seen = await blanks(one);
      if (key === 'n') await one.locator('[data-part=new-work-page]').getByRole('heading', { level: 1 }).press('Escape');
      await one.keyboard.press('f');
      await drawn(one);
      expect(await seen()).toEqual([]);
      stood.push(await all.nth(first).evaluate((el) => Math.round(el.getBoundingClientRect().top)));
    }
    expect(stood[1]).toBe(stood[0]);
    await honest(page);
  });

type Rig = Awaited<ReturnType<typeof start>>;

/** A file of the page that comes, or fails, once the page was drawn without it. */
async function late(page: Page, address: string, end: (route: Route) => Promise<void>) {
  let send!: () => void;
  const released = new Promise<void>((done) => (send = done));
  let asked!: () => void;
  const waited = new Promise<void>((done) => (asked = done));
  await page.route(address, async (route) => {
    asked();
    await released;
    await end(route);
  });
  return async () => {
    await waited;
    await drawn(page);
    send();
  };
}

/** An image that the owner sent with a message. The rig has no answer that is a text, so its address comes from here. */
async function sent(page: Page, rig: Rig, end: (route: Route) => Promise<void>) {
  await page.evaluate(() => {
    type Invoke = (name: string, query: unknown) => Promise<unknown>;
    const { __TAURI_INTERNALS__: native } = window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke } };
    const { invoke } = native;
    native.invoke = async (name, query) => (name === 'read_attachment_preview' ? '/late.png' : invoke(name, query));
  });
  const send = await late(page, '**/late.png', end);
  rig.chat.turns[6].message = '[Pièce jointe : ecran.png (image/png, 12 Ko) -> /tmp/fleet-test-attachments/op6/01-ecran.png]';
  await poll(page);
  await send();
  await page.waitForFunction(() => document.querySelector<HTMLImageElement>('[data-part=sent-attachment] img')?.complete);
}

const steps = [{ id: 's', kind: 'tool' as const, status: 'complete' as const, title: 'ls', detail: 'un\ndeux\ntrois' }];
const changes: Record<string, (page: Page, rig: Rig) => Promise<unknown>> = {
  'a wider window': (page) => page.setViewportSize({ width: 1440, height: 800 }),
  'a window that loses its columns': (page) => page.setViewportSize({ width: 700, height: 800 }),
  'the keyboard of a phone': (page) => page.setViewportSize({ width: 1280, height: 560 }),
  'a window too low for its columns': (page) => page.setViewportSize({ width: 1280, height: 479 }),
  /** Whatever a rule of the page depends on: no size says it. */
  'another look of the page': (page) =>
    page.evaluate(async () => {
      const sheet = document.head.appendChild(document.createElement('style'));
      sheet.textContent = '[data-look] [data-part=transcript] p { line-height: 2.5rem }';
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      document.documentElement.dataset.look = '';
    }),
  /** Beside the day the conversation has a column of its own, and in a narrow window it is not there. */
  'the day and back': async (page) => {
    await today(page).click();
    await drawn(page);
    await page.setViewportSize({ width: 1440, height: 800 });
    await drawn(page);
    await page.keyboard.press('f');
  },
  'a window that gets narrow on the day': async (page) => {
    await today(page).click();
    await drawn(page);
    await page.setViewportSize({ width: 700, height: 800 });
    await drawn(page);
    await page.keyboard.press('f');
  },
  'a window that gets narrow behind another space': async (page) => {
    await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
    await drawn(page);
    await page.setViewportSize({ width: 700, height: 800 });
    await drawn(page);
    await page.keyboard.press('f');
  },
  'a larger text': (page) => page.evaluate(() => void (document.documentElement.style.fontSize = '20px')),
  'a longer reply': async (page, rig) => {
    rig.chat.turns[4].reply = part.repeat(20);
    await poll(page);
    await expect(messages(page).nth(4).getByRole('link')).toHaveCount(20);
  },
  'a fold that opens': (page) =>
    messages(page).nth(5).locator('details').first().evaluate((el: HTMLDetailsElement) => void (el.open = true)),
  /** Its element says nothing of its height: only its pixels do, once the message was measured without them. */
  'an image that comes late': (page, rig) => sent(page, rig, (route) => route.fulfill({ contentType: 'image/png', path: 'tests/visual/hide.png' })),
  'an image that never comes': (page, rig) => sent(page, rig, (route) => route.abort()),
};
for (const [what, act] of Object.entries(changes))
  test(`${what} leaves what is read where it would be with every message drawn`, { tag: '@flow' }, async ({ page, context }) => {
    const whole = await context.newPage();
    await drawsAll(whole);
    const stood: number[] = [];
    for (const one of [whole, page]) {
      await one.bringToFront();
      const rig = await start(one, (turns) => Object.assign(turns[5], { steps }));
      const at = await read(one);
      const long = () => one.getByRole('main').evaluate((el) => el.scrollHeight);
      const before = await long();
      await act(one, rig);
      await drawn(one);
      stood.push(await at());
      if (!what.includes('keyboard')) expect(await long()).not.toBe(before);
    }
    expect(stood[1]).toBe(stood[0]);
    await honest(page);
  });

test('a column narrower by a part of a pixel wraps a message that is off screen', { tag: '@flow' }, async ({ page }) => {
  await start(page, (turns) => (turns[2].reply = Array.from({ length: 60 }, (_, n) => 'mot' + 'i'.repeat(n % 13)).join(' ')));
  /** A width in pixels where the third message alone gains or loses a line, on both sides of it. */
  const width = await page.evaluate(() => {
    const list = document.querySelector<HTMLElement>('[data-part=transcript]')!;
    const all = [...list.querySelectorAll<HTMLElement>(':scope > article')];
    const sheet = new CSSStyleSheet();
    sheet.replaceSync('[data-part=transcript] > article { content-visibility: visible !important }');
    document.adoptedStyleSheets.push(sheet);
    const at = (width: number) => {
      list.style.width = width + 'px';
      return [list.clientWidth, ...all.map((one) => one.getBoundingClientRect().height)];
    };
    let found = Math.floor(list.clientWidth) - 1;
    for (const least = found - 300; found > least; found--) {
      const wide = at(found + 0.375);
      const less = at(found - 0.375);
      if (wide.every((one, n) => (one === less[n]) !== (n === 3))) break;
    }
    at(found + 0.375);
    document.adoptedStyleSheets.pop();
    return found;
  });
  const look = () => page.locator('[data-part=transcript]').evaluate((list) => [list.clientWidth, document.querySelector('main')!.scrollHeight]);
  await honest(page);
  const [rounded, long] = await look();
  await page.locator('[data-part=transcript]').evaluate((list, width) => void (list.style.width = width + 'px'), width - 0.375);
  await honest(page);
  const [same, longer] = await look();
  expect(same).toBe(rounded);
  expect(longer).not.toBe(long);
});

test('a font that comes late changes a message that is off screen', { tag: '@flow' }, async ({ page }) => {
  /** Only this message has letters of that file. They come from the one of the code: no system has them as wide. */
  const reply = Array.from({ length: 12 }, (_, n) => 'źdźbło łąk żęć śłąż '.repeat(10 + n)).join('\n\n');
  await start(page, (turns) => Object.assign(turns[3], { reply }));
  const send = await late(page, '**/geist-latin-ext-*.woff2', (route) =>
    route.fulfill({ contentType: 'font/woff2', path: 'src/fonts/geist-mono-latin-ext.woff2' }));
  await page.reload();
  await expect(messages(page)).toHaveCount(20);
  await read(page);
  const height = () => messages(page).nth(3).evaluate((el) => el.getBoundingClientRect().height);
  const without = await height();
  const came = page.evaluate(() => new Promise((done) => document.fonts.addEventListener('loadingdone', () => done(null), { once: true })));
  await send();
  await came;
  await honest(page);
  expect(await height()).toBeGreaterThan(without + 100);
});

test('a finger in place of a mouse makes room in a fold off screen', { tag: '@flow' }, async ({ page }) => {
  /** Here the engine also tells of fonts, and takes the scroll bar away. A phone does not have to. */
  await page.addInitScript(() => {
    document.fonts.addEventListener = () => {};
  });
  await start(page, (turns) => Object.assign(turns[5], { steps }));
  await page.addStyleTag({ content: 'main { scrollbar-width: none }' });
  await read(page);
  const fold = messages(page).nth(5);
  const mouse = await fold.evaluate((el) => el.getBoundingClientRect().height);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await honest(page);
  expect(await fold.evaluate((el) => el.getBoundingClientRect().height)).toBeGreaterThan(mouse);
});

test('an answer that comes under what is read, through a lost connection, moves nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const last = rig.chat.turns.at(-1)!;
  Object.assign(last, { state: 'pending', reply: null, finished: null, live: { text: 'Je lis.', steps: [] } });
  await poll(page);
  const at = await read(page, 8);
  const before = await at();
  const grow = async (text: string) => {
    last.live!.text += `\n\n${text}`;
    await poll(page);
  };
  await grow('Premier passage.');
  await expect(messages(page).last()).toContainText('Premier passage.');
  rig.state.offline = true;
  await grow('Passage perdu.');
  await expect(messages(page).last()).not.toContainText('Passage perdu.');
  expect(await at()).toBe(before);
  rig.state.offline = false;
  await grow(part.repeat(12));
  await expect(messages(page).last()).toContainText('Passage perdu.');
  Object.assign(last, { state: 'answered', reply: last.live!.text + '\n\nTerminé.', live: null, finished: 20_000 });
  await poll(page);
  await expect(messages(page).last()).toContainText('Terminé.');
  expect(await at()).toBe(before);
  await honest(page);
});

test('a message whose receipt is lost waits off screen, and moves nothing once it is found', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const { handle } = rig.chat;
  let arrive = () => {};
  rig.chat.handle = (q) => {
    if (q.message) arrive = () => void handle(q);
    return q.message || q.operation ? 'timeout' : handle(q);
  };
  const field = page.getByRole('textbox', { name: 'Message au Chief' });
  await field.fill('Classe le dossier.\n'.repeat(12));
  await field.press('Enter');
  await expect(messages(page).last()).toContainText('À vérifier');
  await page.keyboard.type('Puis préviens-moi.');
  const at = await read(page, 8);
  const before = await at();
  await honest(page);
  arrive();
  rig.chat.handle = handle;
  await poll(page);
  await expect(messages(page).last()).not.toContainText('À vérifier');
  await expect(messages(page).filter({ hasText: 'Classe le dossier.' })).toHaveCount(1);
  Object.assign(rig.chat.turns.at(-1)!, { state: 'answered', reply: part.repeat(12), live: null, finished: 30_000 });
  await poll(page);
  await expect(messages(page).last().getByRole('link')).toHaveCount(12);
  expect(await at()).toBe(before);
  await honest(page);
  await expect(field).toHaveValue('Puis préviens-moi.');
});

test('a message off screen is still found, read aloud, reached by Tab and copied', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const words = Array.from({ length: 20 }, (_, n) => `Repère${n}x`);
  const copied = await page.evaluate(() => {
    const all = document.querySelectorAll('[data-part=transcript] > article');
    getSelection()!.setBaseAndExtent(all[0], 0, all[19], all[19].childNodes.length);
    return getSelection()!.toString();
  });
  expect(words.filter((word) => !copied.includes(word))).toEqual([]);

  const cdp = await page.context().newCDPSession(page);
  const { nodes } = await cdp.send('Accessibility.getFullAXTree');
  const told = nodes.map(({ name }) => name?.value ?? '').join('\n');
  expect(words.filter((word) => !told.includes(word))).toEqual([]);

  const found = await page.evaluate(() => {
    getSelection()!.removeAllRanges();
    const { find } = window as unknown as { find: (...how: unknown[]) => boolean };
    return find('Repère2x', false, false, true) && getSelection()!.anchorNode!.parentElement!.closest('article')!.textContent;
  });
  expect(found).toContain('Question 2');

  const links = messages(page).getByRole('link');
  await links.first().focus();
  await page.keyboard.press('Tab');
  await expect(links.nth(1)).toBeFocused();
  await expect(links.nth(1)).toBeInViewport();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Shift+Tab');
  await links.nth(60).focus();
  await expect(links.nth(60)).toBeInViewport();

  await messages(page).nth(7).evaluate((one) => one.scrollIntoView({ block: 'start' }));
  await expect(messages(page).nth(7)).toBeInViewport();
  await honest(page);
});

test('messages that are taken away, measured or not, are not kept in memory', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  const cdp = await page.context().newCDPSession(page);
  const nodes = async () => {
    await drawn(page);
    for (let i = 0; i < 3; i++) await cdp.send('HeapProfiler.collectGarbage');
    return (await cdp.send('Memory.getDOMCounters')).nodes;
  };
  const clear = async () => {
    await (await plus(page)).getByRole('menuitem', { name: 'Effacer l’affichage' }).click();
    await expect(messages(page)).toHaveCount(0);
    await page.getByRole('button', { name: 'Afficher l’historique' }).click();
    await expect(messages(page)).toHaveCount(20);
    await drawn(page);
  };
  const own = await messages(page).evaluateAll((all) => all.reduce((sum, one) => sum + one.querySelectorAll('*').length, 0));
  await clear();
  const measured = await nodes();
  for (let i = 0; i < 6; i++) await clear();
  /** Less than one conversation, for six that were taken away. */
  expect((await nodes()) - measured).toBeLessThan(own);

  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(messages(page).last()).toBeHidden();
  const waiting = await nodes();
  await messages(page).evaluateAll(async (all) => {
    for (let i = 0; i < 6; i++) {
      const some = all.map((one) => one.cloneNode(true) as Element);
      all[0].parentElement!.append(...some);
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      some.forEach((one) => one.remove());
    }
  });
  expect((await nodes()) - waiting).toBeLessThan(own);
});

test('the tint of a control goes past the edge of its message', { tag: '@flow' }, async ({ browser }) => {
  const page = await browser.newPage({ ...large, reducedMotion: 'reduce' });
  await start(page, (turns) =>
    turns.forEach((one) => Object.assign(one, { reply: 'Fait.', steps: [{ id: 's', kind: 'tool', status: 'complete', title: 'ls', detail: 'un' }] })));
  const exchange = page.locator('[data-part=open-exchange]');
  if (await exchange.isVisible()) await exchange.click();
  const fold = messages(page).nth(19).locator('summary').first();
  await fold.focus();
  await page.keyboard.press('Shift+Tab');
  await page.keyboard.press('Tab');
  await expect(fold).toBeFocused();
  await expect.poll(() => fold.evaluate((el) => getComputedStyle(el, '::after').outlineStyle)).toBe('solid');
  await drawn(page);
  const edge = async () => {
    const { x, y, height } = (await fold.boundingBox())!;
    return page.screenshot({ clip: { x: x - 14, y, width: 14, height } });
  };
  let cut = await edge();
  /** The tint can still be coming: its edge is read once it no longer changes. */
  await expect.poll(async () => {
    const was = cut;
    cut = await edge();
    return was.equals(cut);
  }).toBe(true);
  await page.addStyleTag({ content: '[data-part=transcript] > article { content-visibility: visible !important }' });
  await drawn(page);
  await expect.poll(async () => cut.equals(await edge())).toBe(true);
  await fold.evaluate((el) => el.blur());
  expect(cut.equals(await edge())).toBe(false);
});

test('an engine that would cut that tint draws every message', { tag: '@flow' }, async ({ page }) => {
  await drawsAll(page);
  await start(page);
  expect((await places(page)).skipped).toBe(0);
});
