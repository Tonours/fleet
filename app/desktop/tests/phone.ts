import type { JSHandle, Page } from '@playwright/test';

/** The two phones that the interface is checked on. */
export const small = { viewport: { width: 360, height: 780 }, isMobile: true, hasTouch: true };
export const large = { viewport: { width: 412, height: 915 }, isMobile: true, hasTouch: true };

type Commands = Record<string, (query: { code?: string; kind?: string }) => unknown>;
type Reply = { value: unknown } | { failure: string };

/** The commands of a phone, in front of the fake daemon. One that throws a string fails with it. Before `open`. */
export async function pocket(page: Page, commands: Commands = {}) {
  const vibrations: string[] = [];
  const answers: Commands = {
    phone_status: () => ({ paired: true, name: 'atelier' }),
    phone_vibrate: ({ kind }) => {
      if (kind) vibrations.push(kind);
      return null;
    },
    ...commands,
  };
  const calls: string[] = [];
  await page.exposeFunction('pocket', async (name: string, query: { code?: string; kind?: string }): Promise<Reply> => {
    calls.push(name);
    try {
      return { value: (await answers[name](query)) ?? null };
    } catch (failure) {
      if (typeof failure === 'string') return { failure };
      throw failure;
    }
  });
  await page.addInitScript(() => {
    type Invoke = (name: string, query: { code?: string; kind?: string }) => Promise<unknown>;
    const native = window as unknown as { pocket: (...call: Parameters<Invoke>) => Promise<Reply> };
    let internals: { invoke: Invoke };
    Object.defineProperty(window, '__TAURI_INTERNALS__', {
      get: () => internals,
      set(value: typeof internals) {
        internals = {
          async invoke(name, query) {
            if (!name.startsWith('phone_')) return value.invoke(name, query).finally(() => performance.mark(name));
            const reply = await native.pocket(name, query);
            performance.mark(name);
            if ('failure' in reply) throw reply.failure;
            return reply.value;
          },
        };
      },
    });
  });
  return { calls, answers, vibrations };
}

/** Until the page has had `times` answers to this command, and has drawn what comes of the last one. */
export async function heard(page: Page, command: string, times: number) {
  await page.waitForFunction(([name, count]) => performance.getEntriesByName(name).length >= count, [command, times] as const);
  await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
}

/** The back button of the phone, once the page has told the history where it is: its own timer is due before this one. */
export async function goBack(page: Page) {
  await page.evaluate(async () => {
    await new Promise((told) => setTimeout(told, 250));
    const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
    history.back();
    await moved;
  });
}

/**
 * Does this to what a finger touches, until the page has heard of it there. The browser can answer before: a test that
 * then moves the clock is ahead of the page.
 */
export async function hears(on: JSHandle, type: 'touchstart' | 'touchmove' | 'touchend' | 'touchcancel', act: () => Promise<unknown>) {
  const told = await on.evaluateHandle(
    (on: EventTarget, type) => ({ event: new Promise<Event>((done) => on.addEventListener(type, done, { capture: true, passive: true, once: true })) }),
    type,
  );
  await act();
  return told.evaluateHandle(({ event }) => event.then(({ target }) => target!));
}

/** A finger, drawn point by point on a clock of its own: it goes as fast on a busy machine. */
export async function finger(page: Page) {
  const session = await page.context().newCDPSession(page);
  let [x, y, time] = [0, 0, Date.now() / 1000];
  /** It hears of the finger to its end, even once it has left the page. */
  let on: JSHandle;
  const send = (type: 'touchStart' | 'touchMove' | 'touchEnd' | 'touchCancel', there = true) =>
    session.send('Input.dispatchTouchEvent', { type, touchPoints: there ? [{ x, y }] : [], timestamp: time });
  return {
    down: async (at: { x: number; y: number }) => {
      [x, y] = [at.x, at.y];
      on = await hears(await page.evaluateHandle(() => window), 'touchstart', () => send('touchStart'));
    },
    /** That far down, or up, in steps of 16 ms. */
    by: async (way: number, steps: number, aside = 0) => {
      for (let step = 0; step < steps; step++) {
        [x, y, time] = [x + aside / steps, y + way / steps, time + 0.016];
        await send('touchMove');
      }
    },
    /** It stays where it is for so many milliseconds. */
    rest: (ms: number) => void (time += ms / 1000),
    up: async () => void (await hears(on, 'touchend', () => send('touchEnd', false))),
    /** The system takes it away. */
    lost: async () => void (await hears(on, 'touchcancel', () => send('touchCancel', false))),
  };
}

/** The bars that Android draws over the page, in pixels. Before `open`. */
export async function bars(page: Page, insets = { top: 32, bottom: 24 }) {
  const session = await page.context().newCDPSession(page);
  await session.send('Emulation.setSafeAreaInsetsOverride', { insets });
}

/**
 * The text of the system, larger: its letters and its lines grow, nothing else does. Once the page is drawn. The rule
 * of the body gives its own in one `font`, whose parts a rule does not tell: they are read on the body itself.
 */
export const enlarge = (page: Page, by: number) =>
  page.evaluate((by) => {
    const grow = (rules: CSSRuleList) => {
      for (const rule of rules) {
        if ('cssRules' in rule) grow(rule.cssRules as CSSRuleList);
        if (!('style' in rule)) continue;
        const style = rule.style as CSSStyleDeclaration;
        for (const name of ['font-size', 'line-height']) {
          const size = style.getPropertyValue(name);
          if (/rem|px|var/.test(size)) style.setProperty(name, `calc((${size}) * ${by})`, style.getPropertyPriority(name));
        }
      }
    };
    for (const sheet of document.styleSheets) grow(sheet.cssRules);
    const { fontSize, lineHeight } = getComputedStyle(document.body);
    Object.assign(document.body.style, { fontSize: `${parseFloat(fontSize) * by}px`, lineHeight: `${parseFloat(lineHeight) * by}px` });
  }, by);

/**
 * What a finger would miss in the surface on top, the fields that the phone would zoom on, and what goes past the
 * window outside of a box that scrolls for it. A name in a sentence is as high as its line.
 */
export const unfit = (page: Page) =>
  page.evaluate(() => {
    const layers = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const top = layers[layers.length - 1] ?? document.body;
    const shown = (within: ParentNode, parts: string) =>
      [...within.querySelectorAll(parts)].filter(
        (el) => el.checkVisibility({ visibilityProperty: true }) && el.getBoundingClientRect().width > 1,
      );
    const controls = shown(top, 'button, a, summary, input, select, textarea, [role=option], [role^=menuitem]');
    const small = controls.filter((el) => {
      /** A press anywhere in the box of a message writes there. */
      const { width, height } = (el.closest('label, .order-row') || (el.matches('textarea') && el.closest('.composer-box')) || el).getBoundingClientRect();
      return Math.min(width, height) < 43.5 && !el.matches('[data-part=door], [data-part=web-link]');
    });
    const fields = shown(document, 'input:not([type=checkbox], [type=radio]), select, textarea');
    const zooms = fields.filter((el) => parseFloat(getComputedStyle(el).fontSize) < 16);
    const past = controls.filter((el) => {
      const { left, right } = el.getBoundingClientRect();
      return (left < -1 || right > innerWidth + 1) && !el.closest('nav:not([data-part=thumb])');
    });
    const slides = shown(document, '*').filter(
      (el) =>
        el.scrollWidth > el.clientWidth + 1 &&
        /auto|scroll/.test(getComputedStyle(el).overflowX) &&
        !el.matches('pre, nav, textarea, :has(> table)'),
    );
    const name = (el: Element) => `${el.tagName.toLowerCase()} ${el.ariaLabel || el.textContent?.trim().slice(0, 40)}`;
    return Object.entries({ small, zooms, past, slides }).flatMap(([what, all]) => all.map((el) => `${what}: ${name(el)}`));
  });
