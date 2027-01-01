import { expect, test, type Page } from '@playwright/test';
import { afternoon, cause, day, portal } from './beside';
import { order } from './factory';
import { finger, goBack, pocket, small } from './phone';
import { here, open, poll } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
test.use({ timezoneId: 'Europe/Paris' });

/**
 * Browser-agnostic touch swipe (Chromium + WebKit) using real `TouchEvent`s on a target element.
 * When `release` is false, stops after the last move without lifting so callers can inspect mid-drag state.
 */
async function touchSwipe(
  page: Page,
  selector: string,
  {
    dx,
    dy = 0,
    steps = 6,
    stepMs = 16,
    release = true,
    cancel = false,
    restMs = 0,
    lockFirst = 0,
  }: {
    dx: number;
    dy?: number;
    steps?: number;
    stepMs?: number;
    release?: boolean;
    cancel?: boolean;
    restMs?: number;
    lockFirst?: number;
  },
) {
  await page.evaluate(
    async ({ selector, dx, dy, steps, stepMs, release, cancel, restMs, lockFirst }) => {
      const el = document.querySelector<HTMLElement>(selector);
      if (!el) throw new Error(`Missing target ${selector}`);
      const r = el.getBoundingClientRect();
      const x0 = r.left + r.width / 2;
      const y0 = r.top + r.height / 2;
      const target = (document.elementFromPoint(x0, y0) as Element | null) ?? el;
      const make = (x: number, y: number, id = 1) => {
        try {
          return new Touch({ identifier: id, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y });
        } catch {
          return { identifier: id, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y } as unknown as Touch;
        }
      };
      const fire = (type: string, x: number, y: number, active: boolean) => {
        const t = make(x, y);
        const list = active ? [t] : [];
        let ev: Event;
        try {
          ev = new TouchEvent(type, {
            bubbles: true,
            cancelable: type !== 'touchcancel',
            composed: true,
            touches: list,
            targetTouches: list,
            changedTouches: [t],
          });
        } catch {
          ev = new Event(type, { bubbles: true, cancelable: type !== 'touchcancel', composed: true });
          Object.defineProperties(ev, {
            touches: { value: list },
            targetTouches: { value: list },
            changedTouches: { value: [t] },
          });
        }
        target.dispatchEvent(ev);
      };
      const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
      fire('touchstart', x0, y0, true);
      let baseX = x0;
      if (lockFirst) {
        await pause(stepMs);
        baseX = x0 + lockFirst;
        fire('touchmove', baseX, y0, true);
      }
      let cx = baseX;
      let cy = y0;
      for (let i = 1; i <= steps; i++) {
        await pause(stepMs);
        cx = baseX + (dx * i) / steps;
        cy = y0 + (dy * i) / steps;
        fire('touchmove', cx, cy, true);
      }
      if (restMs) await pause(restMs);
      if (release) {
        await pause(stepMs);
        fire(cancel ? 'touchcancel' : 'touchend', cx, cy, false);
      }
    },
    { selector, dx, dy, steps, stepMs, release, cancel, restMs, lockFirst },
  );
}

async function releaseTouch(page: Page, selector: string, xOffset: number, cancel = false) {
  await page.evaluate(
    ({ selector, xOffset, cancel }) => {
      const el = document.querySelector<HTMLElement>(selector)!;
      const r = el.getBoundingClientRect();
      const x = r.left + r.width / 2 + xOffset;
      const y = r.top + r.height / 2;
      const target = (document.elementFromPoint(r.left + r.width / 2, y) as Element | null) ?? el;
      let t: Touch;
      try {
        t = new Touch({ identifier: 1, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y });
      } catch {
        t = { identifier: 1, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y } as unknown as Touch;
      }
      const type = cancel ? 'touchcancel' : 'touchend';
      let ev: Event;
      try {
        ev = new TouchEvent(type, {
          bubbles: true,
          cancelable: !cancel,
          composed: true,
          touches: [],
          targetTouches: [],
          changedTouches: [t],
        });
      } catch {
        ev = new Event(type, { bubbles: true, cancelable: !cancel, composed: true });
        Object.defineProperties(ev, {
          touches: { value: [] },
          targetTouches: { value: [] },
          changedTouches: { value: [t] },
        });
      }
      target.dispatchEvent(ev);
    },
    { selector, xOffset, cancel },
  );
}

const seedOrders = () => [
  order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' }),
  order('theme', 'building', now - 60_000, { title: 'Thème sombre', threadId: 't-theme' }),
  order('imports', 'building', now - 120_000, { title: 'Importer les contacts', threadId: 't-imports' }),
];

async function setupPhone(page: Page, extraOrders = seedOrders()) {
  await pocket(page);
  return day(page, {
    today: true,
    asks: [],
    subjects: [
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' },
      { ...portal, id: 't-theme', agent: 'Hugo', slug: 'theme', state: 'working', said: 'En cours.' },
      { ...portal, id: 't-imports', agent: 'Nora', slug: 'imports', state: 'working', said: 'En cours.' },
      ...afternoon().subjects,
    ],
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: extraOrders });
    },
  });
}

async function openWorksFromDay(page: Page, titles: string[]) {
  for (const title of titles) {
    await page.locator('[data-part=day] [data-work]').filter({ hasText: title }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible();
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  }
}

async function mutateStoredTabs(page: Page, fn: (tabs: any[]) => any[]) {
  await page.evaluate((src) => {
    const mutate = new Function('tabs', `return (${src})(tabs);`) as (tabs: any[]) => any[];
    const entry = Object.entries(localStorage).find(([k]) => k.startsWith('fleet:in-hand:'));
    if (!entry) throw new Error('Missing fleet:in-hand storage key');
    const [key, raw] = entry;
    const next = JSON.stringify(mutate(JSON.parse(raw)));
    localStorage.setItem(key, next);
    window.dispatchEvent(new StorageEvent('storage', { key, newValue: next, oldValue: raw, storageArea: localStorage }));
  }, fn.toString());
}

test.describe('bar swipe on a phone (motion on)', () => {
  test.use({ ...small, viewport: { width: 390, height: 844 }, reducedMotion: 'no-preference' });

  test('horizontal swipe on the bottom bar moves edge-to-edge between works, commits past 40 % or on quick throw, and matches tab history', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // Hold halfway dragging left on the bar from Aujourd'hui towards Exporter les factures.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 20, release: false });
    const midFromDay = await page.evaluate(() => {
      const dayPane = document.getElementById('day-pane')!;
      const mainPane = document.getElementById('main-pane')!;
      return {
        dayTransform: getComputedStyle(dayPane).transform,
        mainTransform: getComputedStyle(mainPane).transform,
        dayRect: Math.round(dayPane.getBoundingClientRect().left),
      };
    });
    expect(midFromDay.dayRect).toBeLessThan(-80);
    expect(midFromDay.mainTransform).not.toBe('none');

    // Release past 40 % -> switches to Exporter les factures.
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Exporter les factures');
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Quick throw left (< 40 % width, high speed) -> switches to Thème sombre.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -95, steps: 3, stepMs: 12 });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');

    // Back button after bar swipe behaves identically to pressing the tab (goes back to Aujourd'hui).
    await goBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Swipe left back to Exporter les factures, then swipe right with warm Today visible behind edge-to-edge.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 6, stepMs: 16, release: false });
    const midToDay = await page.evaluate(() => {
      const front = document.getElementById('factory-pane')!;
      const under = document.getElementById('day-pane')!;
      return {
        frontLeft: Math.round(front.getBoundingClientRect().left),
        frontRadius: getComputedStyle(front).borderRadius,
        underOpacity: getComputedStyle(under).opacity,
        underLeft: Math.round(under.getBoundingClientRect().left),
      };
    });
    expect(midToDay.frontLeft).toBeGreaterThan(100);
    expect(midToDay.frontRadius).toBe('0px');
    expect(midToDay.underOpacity).toBe('1');
    expect(midToDay.underLeft).toBeLessThan(0);

    await releaseTouch(page, 'nav[data-part=thumb]', 240);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-layer]')).toHaveCount(0);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    // Chief pane and day pane must both settle cleanly back to x = 0 with no stray inline transform.
    expect(
      await page.evaluate(() => ({
        dayTransform: document.getElementById('day-pane')!.style.transform,
        mainTransform: document.getElementById('main-pane')!.style.transform,
        dayLeft: Math.round(document.getElementById('day-pane')!.getBoundingClientRect().left),
        mainLeft: Math.round(document.getElementById('main-pane')!.getBoundingClientRect().left),
      })),
    ).toEqual({ dayTransform: '', mainTransform: '', dayLeft: 0, mainLeft: 0 });
  });

  test('release animates both the leaving and arriving surfaces and settles Chief pane transform', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    const installProbe = () =>
      page.evaluate(() => {
        const w = window as any;
        w.animTargets = [] as { id: string; leave: boolean; part: string | null }[];
        if (w.probeInstalled) return;
        w.probeInstalled = true;
        const orig = Element.prototype.animate;
        Element.prototype.animate = function (...args: any[]) {
          w.animTargets.push({
            id: (this as HTMLElement).id || '',
            leave: (this as HTMLElement).hasAttribute('data-back-leave'),
            part: (this as HTMLElement).getAttribute('data-part'),
          });
          return orig.apply(this, args as any);
        };
      });

    // 1. day -> order: both leaving (#day-pane + #main-pane or [data-back-leave]) and arriving (#factory-pane) animate.
    await installProbe();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    const dayToOrder = await page.evaluate(() => (window as any).animTargets as { id: string; leave: boolean }[]);
    expect(dayToOrder.some((t) => t.leave || t.id === 'day-pane')).toBe(true);
    expect(dayToOrder.some((t) => t.id === 'factory-pane')).toBe(true);
    await expect(page.locator('[data-flying]')).toHaveCount(0);
    expect(await page.evaluate(() => document.getElementById('main-pane')!.style.transform)).toBe('');

    // 2. order -> order: leaving picture ([data-back-leave]) and arriving (#factory-pane) both animate.
    await page.evaluate(() => ((window as any).animTargets = []));
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    const orderToOrder = await page.evaluate(() => (window as any).animTargets as { id: string; leave: boolean }[]);
    expect(orderToOrder.some((t) => t.leave)).toBe(true);
    expect(orderToOrder.some((t) => t.id === 'factory-pane')).toBe(true);

    // 3. order -> day: leaving picture ([data-back-leave]) and arriving (#day-pane + #main-pane) animate, and Chief settles at x = 0.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.evaluate(() => ((window as any).animTargets = []));
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-flying]')).toHaveCount(0);
    const orderToDay = await page.evaluate(() => (window as any).animTargets as { id: string; leave: boolean }[]);
    expect(orderToDay.some((t) => t.leave)).toBe(true);
    expect(orderToDay.some((t) => t.id === 'day-pane')).toBe(true);
    expect(orderToDay.some((t) => t.id === 'main-pane')).toBe(true);
    expect(
      await page.evaluate(() => ({
        mainTransform: document.getElementById('main-pane')!.style.transform,
        mainLeft: Math.round(document.getElementById('main-pane')!.getBoundingClientRect().left),
      })),
    ).toEqual({ mainTransform: '', mainLeft: 0 });
  });

  for (const vp of [
    { width: 390, height: 844 },
    { width: 844, height: 390 },
  ]) {
    test(`a question on Aujourd’hui stays on the leaving page throughout the slide towards an order and an agent (${vp.width}x${vp.height})`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(vp);
      await pocket(page);
      await day(page, {
        today: true,
        ...afternoon(),
        asks: [cause],
        subjects: [
          { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'En cours.' },
          ...afternoon().subjects,
        ],
        prepare(chat) {
          Object.assign(chat.factory, {
            enabled: true,
            acts: true,
            projects: ['portail'],
            orders: [order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' })],
          });
        },
      });
      // Open an order and an agent so both are in the bar, then test leaving Aujourd'hui towards each.
      for (const target of ['Exporter les factures', 'Calendrier partage']) {
        await page.locator('[data-part=day] [data-work]').filter({ hasText: target }).getByRole('button').first().tap();
        await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
        await expect(here(page)).toHaveText(/^Aujourd’hui/);
      }

      const freeze = async (on: boolean) =>
        page.evaluate((on) => {
          const w = window as any;
          if (!w.frzWrapped) {
            w.frzWrapped = true;
            w.heldAnims = [];
            const orig = Element.prototype.animate;
            Element.prototype.animate = function (...args: any[]) {
              const a = orig.apply(this, args as any);
              if (w.frzOn) {
                a.pause();
                a.currentTime = 0;
                w.heldAnims.push(a);
              }
              return a;
            };
          }
          w.frzOn = on;
          if (!on) {
            for (const a of w.heldAnims) a.play();
            w.heldAnims = [];
          }
        }, on);

      const dx = -Math.round(vp.width * 0.46);
      for (const destIndex of [0, 1]) {
        if (destIndex === 1) {
          // Put the agent tab first so swiping left from Aujourd'hui goes directly to the agent.
          await mutateStoredTabs(page, (tabs) => [tabs[1], tabs[0]]);
        }
        const restHeight = await page.locator('#day-pane [data-part=day]').evaluate((el) => el.scrollHeight);
        expect(await page.locator('#day-pane [data-part=ask-decision]').count()).toBe(1);

        await touchSwipe(page, 'nav[data-part=thumb]', { dx, steps: 6, stepMs: 16, release: false });
        await freeze(true);
        await releaseTouch(page, 'nav[data-part=thumb]', dx);
        await page.waitForTimeout(50);

        const duringFly = await page.evaluate(() => {
          const dayEl = document.querySelector<HTMLElement>('[data-back-leave] [data-part=day], #day-pane [data-part=day]');
          return {
            height: dayEl?.scrollHeight ?? 0,
            hasAsk: !!dayEl?.querySelector('[data-part=ask-decision]'),
          };
        });
        await freeze(false);
        await page.waitForTimeout(350);

        expect(duringFly.hasAsk).toBe(true);
        expect(Math.abs(duringFly.height - restHeight)).toBeLessThanOrEqual(4);

        await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
        await expect(here(page)).toHaveText(/^Aujourd’hui/);
      }
    });
  }

  test('swiping back to Aujourd’hui keeps its scroll position without jumping on arrival', { tag: '@flow' }, async ({ page }) => {
    const many = [
      order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' }),
      ...Array.from({ length: 24 }, (_, i) => order(`pad${i}`, 'building', now - (i + 1) * 60_000, { title: `Travail ${i + 1}`, threadId: `t-p${i}` })),
    ];
    await setupPhone(page, many);

    // Open Exporter les factures from its row, then return so focus rests on that row button.
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Scroll Aujourd'hui to the bottom while focus stays on the top row button (well above the viewport), then swipe left to the order.
    await page.locator('[data-part=day]').evaluate((el) => {
      const btn = el.querySelector<HTMLElement>('[data-work] button');
      btn?.focus({ preventScroll: true });
      el.scrollTop = el.scrollHeight;
    });
    const wantedTop = await page.locator('[data-part=day]').evaluate((el) => Math.round(el.scrollTop));
    expect(wantedTop).toBeGreaterThan(200);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    // Drag right halfway: warm Aujourd'hui behind is at wantedTop; releasing must NOT let scrollIntoView jump it back up.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 6, stepMs: 16, release: false });
    const midTop = await page.locator('#day-pane [data-part=day]').evaluate((el) => Math.round(el.scrollTop));
    await releaseTouch(page, 'nav[data-part=thumb]', 240);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    const landedTop = await page.locator('#day-pane [data-part=day]').evaluate((el) => Math.round(el.scrollTop));
    expect(landedTop).toBe(midTop);
    expect(landedTop).toBe(wantedTop);
  });

  test('a failure while cloning, appending, or animating never leaves a picture or data-flying behind, and never touches another gesture’s picture', { tag: '@flow' }, async ({ page }) => {
    const errs: string[] = [];
    page.on('pageerror', (e) => errs.push(e.message));
    await setupPhone(page);
    // Open a personal PR so leaving Aujourd'hui towards it uses pinPictures (2 panes: #day-pane and #main-pane).
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Affiner les droits' }).getByRole('button').first().tap();
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Place a sentinel picture from another gesture in flight: our failure cleanup must NEVER remove it.
    await page.evaluate(() => {
      const split = document.querySelector('[data-part=split]')!;
      const sentinel = document.createElement('div');
      sentinel.setAttribute('data-back-leave', 'foreign-gesture');
      sentinel.dataset.sentinel = '1';
      split.append(sentinel);

      const w = window as any;
      w.fault = null;
      w.n = {};
      const wrap = (obj: any, key: string, name: string) => {
        const orig = obj[key];
        obj[key] = function (...args: any[]) {
          if (w.fault?.startsWith(name)) {
            w.n[name] = (w.n[name] ?? 0) + 1;
            if (w.fault === name + w.n[name]) {
              w.fault = null;
              throw new Error('injected ' + name + w.n[name]);
            }
          }
          return orig.apply(this, args);
        };
      };
      wrap(Node.prototype, 'cloneNode', 'clone');
      wrap(Element.prototype, 'append', 'append');
      wrap(Element.prototype, 'animate', 'anim');
    });

    for (const fault of ['clone2', 'clone3', 'append2', 'append3', 'anim1', 'anim2']) {
      await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
      await expect(here(page)).toHaveText(/^Aujourd’hui/);
      await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16, release: false });
      await page.evaluate((fault) => {
        const w = window as any;
        w.n = {};
        w.fault = fault;
      }, fault);
      await releaseTouch(page, 'nav[data-part=thumb]', -240);
      await page.waitForTimeout(350);

      // Zero pictures belonging to this gesture, zero data-flying, and the foreign sentinel is untouched.
      await expect(page.locator('[data-back-leave]:not([data-sentinel])')).toHaveCount(0);
      await expect(page.locator('[data-flying]')).toHaveCount(0);
      await expect(page.locator('[data-sentinel]')).toHaveCount(1);
    }

    // A normal swipe still succeeds right afterwards.
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Affiner les droits');
    await expect(page.locator('[data-back-leave]:not([data-sentinel])')).toHaveCount(0);
  });

  test('slow swipe returns at 38 % of width and commits at 42 % of width', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures']);

    // 38 % slow drag + rest -> stays on Aujourd'hui.
    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -Math.round(390 * 0.38), steps: 8, stepMs: 25, restMs: 180 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // 42 % slow drag + rest -> switches to Exporter les factures.
    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -Math.round(390 * 0.42), steps: 8, stepMs: 25, restMs: 180 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });

  test('cancelled swipe and boundary resistance keep drafts, caret, scroll, focus, and marks untouched', { tag: '@flow' }, async ({ page }) => {
    const orders = [
      order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' }),
      order('theme', 'building', now - 60_000, { title: 'Thème sombre', threadId: 't-theme' }),
      ...Array.from({ length: 12 }, (_, i) => order(`pad${i}`, 'building', now - (i + 2) * 60_000, { title: `Travail ${i + 1}`, threadId: `t-p${i}` })),
    ];
    const rig = await setupPhone(page, orders);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // Mark Exporter les factures as waiting for the owner so its tab carries a call mark.
    Object.assign(rig.chat.factory.orders.find((o) => o.id === 'export')!, { who: 'owner', hold: 'plan', action: 'accept the plan' });
    await poll(page);

    // Scroll Aujourd'hui before swiping right against its boundary.
    await page.locator('[data-part=day]').evaluate((el) => {
      el.scrollTop = 120;
    });
    const scrollBefore = await page.locator('[data-part=day]').evaluate((el) => Math.round(el.scrollTop));
    expect(scrollBefore).toBeGreaterThan(0);

    // First work (Aujourd'hui): swiping right resists and returns, preserving scroll.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 6, stepMs: 20, release: false });
    const resistFirst = await page.evaluate(() => Math.round(document.getElementById('day-pane')!.getBoundingClientRect().left));
    expect(resistFirst).toBeGreaterThan(0);
    expect(resistFirst).toBeLessThan(40);
    await releaseTouch(page, 'nav[data-part=thumb]', 240);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    expect(await page.locator('[data-part=day]').evaluate((el) => Math.round(el.scrollTop))).toBe(scrollBefore);

    // Go to last work (Thème sombre), write a draft in its composer, keep caret, focus, and the other tab's call mark.
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Thème sombre' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await page.getByRole('button', { name: 'Échange', exact: true }).tap();
    const field = page.locator('#factory-pane textarea').first();
    await field.fill('Brouillon à garder intact');
    await field.evaluate((el: HTMLTextAreaElement) => {
      el.focus();
      el.setSelectionRange(9, 9);
    });
    const marksBefore = await page.evaluate(() =>
      Array.from(document.querySelectorAll<HTMLElement>('nav[data-part=thumb] .tab')).map((el) => ({
        tab: el.querySelector<HTMLElement>('[data-tab]')?.dataset.tab,
        calls: el.hasAttribute('data-calls'),
        marked: el.hasAttribute('data-marked'),
      })),
    );
    expect(marksBefore.some((m) => m.marked)).toBe(true);

    // Swipe left past the last work: resists and returns, keeping draft, caret, focus, and marks.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 20, release: false });
    const resistLast = await page.evaluate(() => Math.round(document.getElementById('factory-pane')!.getBoundingClientRect().left));
    expect(resistLast).toBeLessThan(0);
    expect(resistLast).toBeGreaterThan(-40);
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');
    await expect(field).toBeVisible();
    expect(await field.inputValue()).toBe('Brouillon à garder intact');
    expect(await field.evaluate((el: HTMLTextAreaElement) => ({ focused: document.activeElement === el, start: el.selectionStart }))).toEqual({ focused: true, start: 9 });

    // Short slow swipe right (< 40 % width): springs back, stays on Thème sombre, draft, caret, and marks intact.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 90, steps: 8, stepMs: 30, restMs: 120 });
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');
    await expect(field).toBeVisible();
    expect(await field.inputValue()).toBe('Brouillon à garder intact');
    expect(await field.evaluate((el: HTMLTextAreaElement) => el.selectionStart)).toBe(9);
    const marksAfter = await page.evaluate(() =>
      Array.from(document.querySelectorAll<HTMLElement>('nav[data-part=thumb] .tab')).map((el) => ({
        tab: el.querySelector<HTMLElement>('[data-tab]')?.dataset.tab,
        calls: el.hasAttribute('data-calls'),
        marked: el.hasAttribute('data-marked'),
      })),
    );
    expect(marksAfter).toEqual(marksBefore);
  });

  test('target merged, closed, replaced, emptied, or current tab closed under the finger gives up cleanly with zero error and zero stuck picture', { tag: '@flow' }, async ({ page }) => {
    const errs: string[] = [];
    page.on('pageerror', (e) => errs.push(e.message));

    // Case 1: target tab merged into current tab by a reading arriving under the finger (zz4 replay).
    const orders = [
      order('export', 'building', now, { title: 'Exporter les factures', threadId: 't-export' }),
      order('theme', 'building', now - 60_000, { title: 'Thème sombre', threadId: 't-none' }),
    ];
    const rig = await setupPhone(page, orders);
    for (const text of ['Theme', 'Thème sombre']) {
      await page.locator('[data-part=day] [data-work]').filter({ hasText: new RegExp('^' + text) }).getByRole('button').first().tap();
      await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
      await expect(here(page)).toHaveText(/^Aujourd’hui/);
    }
    // Swipe to first tab (thread:t-theme), then start dragging left toward order:theme.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.locator('nav[data-part=thumb] [data-lit] [data-tab]')).toHaveAttribute('data-tab', 'thread:t-theme');
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 16, release: false });
    // Reading merges order:theme into thread:t-theme while finger is still down.
    Object.assign(rig.chat.factory.orders.find((o) => o.id === 'theme')!, { threadId: 't-theme' });
    await poll(page);
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await page.waitForTimeout(350);
    expect(errs).toEqual([]);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-flying]')).toHaveCount(0);
    await expect(page.locator('nav[data-part=thumb] [data-lit] [data-tab]')).toHaveAttribute('data-tab', 'thread:t-theme');

    // Reset to day with three tabs for cases 2-5.
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await openWorksFromDay(page, ['Exporter les factures']);

    // Case 2: target closed under the finger.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 16, release: false });
    await mutateStoredTabs(page, (tabs) => tabs.slice(1));
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await page.waitForTimeout(350);
    expect(errs).toEqual([]);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-flying]')).toHaveCount(0);

    // Case 3: neighbour replaced by another tab while the original target still exists elsewhere in the bar (catches missing target check at release).
    await openWorksFromDay(page, ['Thème sombre']);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 16, release: false });
    await mutateStoredTabs(page, (tabs) => [tabs[1], tabs[0]]);
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await page.waitForTimeout(350);
    expect(errs).toEqual([]);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Case 4: whole tab list emptied under the finger.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 16, release: false });
    await mutateStoredTabs(page, () => []);
    await releaseTouch(page, 'nav[data-part=thumb]', -240);
    await page.waitForTimeout(350);
    expect(errs).toEqual([]);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Case 5: current tab closed under the finger.
    await openWorksFromDay(page, ['Exporter les factures']);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 6, stepMs: 16, release: false });
    await mutateStoredTabs(page, () => []);
    await releaseTouch(page, 'nav[data-part=thumb]', 240);
    await page.waitForTimeout(350);
    expect(errs).toEqual([]);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    await expect(page.locator('[data-flying]')).toHaveCount(0);
  });

  test('pressing a tab or « + » immediately after a swipe works, while a swipe starting on a tab or « + » presses nothing', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // Starting a given-up swipe directly on a tab does not activate that tab.
    await touchSwipe(page, 'nav[data-part=thumb] [data-tab="order:theme"]', { dx: 60, steps: 5, stepMs: 25, restMs: 100 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Starting a swipe on « + » does not open the new-work view.
    await touchSwipe(page, 'nav[data-part=thumb] [data-part=new-work]', { dx: 60, steps: 5, stepMs: 25, restMs: 100 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Pressing « Aujourd'hui » 30 ms after a committed swipe works (never eaten by a click guard).
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.waitForTimeout(30);
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Pressing a tab 30 ms after a given-up swipe works.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 60, steps: 4, stepMs: 25, restMs: 80 });
    await page.waitForTimeout(30);
    await page.locator('nav[data-part=thumb] [data-tab="order:export"]').tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    // Pressing « + » 30 ms after a swipe works.
    await page.locator('nav[data-part=thumb] [data-tab=day]').tap();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.waitForTimeout(30);
    await page.locator('nav[data-part=thumb] [data-part=new-work]').tap();
    await expect(page.getByRole('heading', { level: 1, name: /Nouveau travail|Usine|3 ordres/ })).toBeVisible();
  });

  test('focus after a bar swipe matches a tab press (never body, never opening the keyboard)', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures']);

    const readFocus = () =>
      page.evaluate(() => {
        const a = document.activeElement as HTMLElement | null;
        return { tag: a?.tagName ?? null, tab: a?.dataset.tab ?? null, text: (a?.textContent ?? '').trim().slice(0, 24), inert: !!a?.closest('[inert]') };
      });

    // Open the order's talk, focus its composer (as a real reader typing), then leave by swiping to Aujourd'hui.
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.getByRole('button', { name: 'Échange', exact: true }).tap();
    const orderField = page.locator('#factory-pane textarea').first();
    await expect(orderField).toBeVisible();
    await orderField.fill('Brouillon en cours');
    await orderField.focus();

    // Measure where a real tab press puts focus when returning to an order whose talk was left from its composer.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await page.locator('nav[data-part=thumb] [data-tab="order:export"]').tap();
    await expect(orderField).toBeVisible();
    const focusedByTap = await readFocus();

    // Leave again from the composer by swiping to Aujourd'hui, focus the Chief textarea, then swipe back to the order's talk.
    await orderField.focus();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await page.locator('#main-pane textarea').first().focus();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Exporter les factures');
    const focusedOnTalk = await readFocus();
    expect(focusedOnTalk.tag).not.toBe('BODY');
    expect(focusedOnTalk.tag).not.toBe('TEXTAREA');
    expect(focusedOnTalk.tag).not.toBe('INPUT');
    expect(focusedOnTalk.inert).toBe(false);
    expect(focusedOnTalk).toEqual(focusedByTap);

    // Swipe back to Aujourd'hui: focus lands inside the page, never on body or a text field.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    const focusedOnDay = await page.evaluate(() => {
      const a = document.activeElement as HTMLElement | null;
      return { tag: a?.tagName ?? null, inert: !!a?.closest('[inert]') };
    });
    expect(focusedOnDay.tag).not.toBe('BODY');
    expect(focusedOnDay.tag).not.toBe('TEXTAREA');
    expect(focusedOnDay.inert).toBe(false);
  });

  test('two fingers abort a swipe, and Android back gesture and bar swipe never collide', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures']);

    // Two fingers during a bar swipe abort cleanly without switching.
    await page.evaluate(async () => {
      const el = document.querySelector<HTMLElement>('nav[data-part=thumb]')!;
      const r = el.getBoundingClientRect();
      const x0 = r.left + r.width / 2;
      const y0 = r.top + r.height / 2;
      const target = (document.elementFromPoint(x0, y0) as Element | null) ?? el;
      const mk = (id: number, x: number) => {
        try {
          return new Touch({ identifier: id, target, clientX: x, clientY: y0, pageX: x, pageY: y0, screenX: x, screenY: y0 });
        } catch {
          return { identifier: id, target, clientX: x, clientY: y0, pageX: x, pageY: y0, screenX: x, screenY: y0 } as unknown as Touch;
        }
      };
      const send = (type: string, touches: Touch[], changed: Touch[]) => {
        let ev: Event;
        try {
          ev = new TouchEvent(type, { bubbles: true, cancelable: true, composed: true, touches, targetTouches: touches, changedTouches: changed });
        } catch {
          ev = new Event(type, { bubbles: true, cancelable: true, composed: true });
          Object.defineProperties(ev, { touches: { value: touches }, targetTouches: { value: touches }, changedTouches: { value: changed } });
        }
        target.dispatchEvent(ev);
      };
      const t1 = mk(1, x0);
      send('touchstart', [t1], [t1]);
      await new Promise((done) => setTimeout(done, 16));
      const t1b = mk(1, x0 - 40);
      send('touchmove', [t1b], [t1b]);
      await new Promise((done) => setTimeout(done, 16));
      // Second finger touches down mid-swipe.
      const t2 = mk(2, x0 + 30);
      send('touchstart', [t1b, t2], [t2]);
      const t1c = mk(1, x0 - 200);
      send('touchmove', [t1c, t2], [t1c]);
      send('touchend', [t2], [t1c]);
      send('touchend', [], [t2]);
    });
    await page.waitForTimeout(300);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Go to Exporter les factures; start a bar swipe, then Android back starts -> bar swipe aborts cleanly.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 120, steps: 4, stepMs: 16, release: false });
    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'start', progress: 0, edge: 1, y: 400 } }));
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'progress', progress: 0.3, edge: 1, y: 400 } }));
    });
    await releaseTouch(page, 'nav[data-part=thumb]', 120);
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'cancel' } })));
    await page.waitForTimeout(350);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Reverse: Android back gesture is active, bar swipe is ignored cleanly.
    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'start', progress: 0, edge: 1, y: 400 } }));
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'progress', progress: 0.3, edge: 1, y: 400 } }));
    });
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 240, steps: 5, stepMs: 16 });
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'cancel' } })));
    await page.waitForTimeout(350);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });

  for (const last of ['the page', 'the bar'])
    test(`a second finger on the page gives the swipe up: ${last} is left last`, { tag: '@flow' }, async ({ page }) => {
      await setupPhone(page);
      await openWorksFromDay(page, ['Exporter les factures']);
      await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16, release: false });
      await expect(page.locator('#main-pane')).toHaveAttribute('style', /translateX\(-/);
      await page.evaluate((last) => {
        const bar = document.querySelector<HTMLElement>('nav[data-part=thumb]')!;
        const aside = document.querySelector<HTMLElement>('[data-part=day]')!;
        const r = bar.getBoundingClientRect();
        const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
        const on = document.elementFromPoint(x, y) ?? bar;
        const first = new Touch({ identifier: 1, target: on, clientX: x - 240, clientY: y });
        const second = new Touch({ identifier: 2, target: aside, clientX: 100, clientY: 300 });
        const send = (type: string, target: Element, touches: Touch[], changed: Touch) =>
          target.dispatchEvent(new TouchEvent(type, { bubbles: true, cancelable: true, composed: true, touches, targetTouches: touches.filter((t) => t.target === target), changedTouches: [changed] }));
        send('touchstart', aside, [first, second], second);
        if (last === 'the page') {
          send('touchend', on, [second], first);
          send('touchend', aside, [], second);
        } else {
          send('touchend', aside, [first], second);
          send('touchend', on, [], first);
        }
      }, last);
      await page.waitForTimeout(350);
      await expect(here(page)).toHaveText(/^Aujourd’hui/);
      await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    });

  test('a finger that swipes from a tab or from « + » presses neither', { tag: '@flow' }, async ({ page, browserName }) => {
    test.skip(browserName !== 'chromium', 'only Chromium plays a whole finger');
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);
    const hand = await finger(page);
    for (const from of ['[data-tab="order:theme"]', '[data-part=new-work]']) {
      const box = (await page.locator(`nav[data-part=thumb] ${from}`).boundingBox())!;
      await hand.down({ x: box.x + box.width / 2, y: box.y + box.height / 2 });
      await hand.by(0, 6, -60);
      hand.rest(200);
      await hand.by(0, 1, -1);
      await hand.up();
      await page.waitForTimeout(350);
      await expect(here(page)).toHaveText(/^Aujourd’hui/);
      await expect(page.locator('[data-back-leave]')).toHaveCount(0);
    }
  });

  test('columns stay in place under a swipe of the bar', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures']);
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -600, steps: 6, stepMs: 16, release: false });
    await expect(page.locator('#main-pane')).not.toHaveAttribute('style', /translateX/);
    await releaseTouch(page, 'nav[data-part=thumb]', -600);
    await page.waitForTimeout(350);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });

  test('swiping on page content never switches works, and bar tap and close cross still work', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // Horizontal swipe on the page content does nothing to the active tab.
    await touchSwipe(page, '[data-part=day]', { dx: -200, steps: 6, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Tap on a tab in the bar still switches to it.
    await page.locator('nav[data-part=thumb] [data-tab]').filter({ hasText: 'Thème sombre' }).tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();

    // Tap on the lit tab opens « Travaux ouverts » where its close button works.
    await page.locator('nav[data-part=thumb] [data-lit] [data-tab]').tap();
    const list = page.getByRole('dialog', { name: 'Travaux ouverts' });
    await expect(list).toBeVisible();
    await list.getByRole('button', { name: /Fermer l’onglet Thème sombre/ }).tap();
    await expect(page.locator('nav[data-part=thumb]')).not.toContainText('Thème sombre');
  });

  test('works collapsed behind « N autres » are reachable by swiping the bar and the phone bar never scrolls horizontally', { tag: '@flow' }, async ({ page }) => {
    const six = Array.from({ length: 6 }, (_, i) =>
      order(`w${i}`, 'building', now - i * 60_000, { title: `Travail ${i + 1}`, threadId: `t-w${i}` }),
    );
    await setupPhone(page, six);
    await openWorksFromDay(page, ['Travail 1', 'Travail 2', 'Travail 3', 'Travail 4']);

    await expect(page.locator('nav[data-part=thumb] [data-tab=others]')).toBeVisible();
    const barScroll = await page.locator('nav[data-part=thumb]').evaluate((el) => ({ scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }));
    expect(barScroll.scrollWidth).toBeLessThanOrEqual(barScroll.clientWidth);

    // Step through Aujourd'hui -> Travail 1 -> Travail 2 -> Travail 3 (behind N autres).
    for (const expected of ['Travail 1', 'Travail 2', 'Travail 3']) {
      await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 5, stepMs: 16 });
      await expect(page.getByRole('heading', { level: 1, name: expected })).toBeVisible();
      await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText(expected);
    }
  });

  test('sideways phone (844x390) swipes between works on the bottom bar', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -380, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -380, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: 12, dx: 380, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
  });
});

test.describe('bar swipe with reduced motion', () => {
  test.use({ ...small, viewport: { width: 390, height: 844 }, reducedMotion: 'reduce' });

  test('switches works at once past 40 % and returns at 38 % without sliding layers or exit pictures', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -Math.round(390 * 0.38), steps: 8, stepMs: 25, restMs: 180 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    await touchSwipe(page, 'nav[data-part=thumb]', { lockFirst: -12, dx: -Math.round(390 * 0.42), steps: 8, stepMs: 25, restMs: 180, release: false });
    expect(await page.evaluate(() => getComputedStyle(document.getElementById('day-pane')!).transform)).toBe('none');
    await releaseTouch(page, 'nav[data-part=thumb]', -Math.round(390 * 0.42) - 12);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });
});

test.describe('bar swipe on a computer', () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: false, hasTouch: false, reducedMotion: 'no-preference' });

  test('has no effect on a computer even when the narrow thumb bar is mounted', { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true, {
      now,
      today: true,
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: seedOrders() });
      },
    });
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().click();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.locator('nav[data-part=thumb] [data-tab=day]').click();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // ThumbTabs is mounted on this narrow computer window, yet pointer: fine keeps bar swipe inactive.
    await expect(page.locator('nav[data-part=thumb]')).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -240, steps: 6, stepMs: 16 });
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });
});
