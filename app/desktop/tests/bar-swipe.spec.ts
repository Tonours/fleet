import { expect, test, type Page } from '@playwright/test';
import { afternoon, day, portal } from './beside';
import { order } from './factory';
import { goBack, pocket, small } from './phone';
import { here, open } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
test.use({ timezoneId: 'Europe/Paris' });

/**
 * Browser-agnostic touch swipe (Chromium + WebKit) using real `TouchEvent`s on a target element.
 * When `holdMid` is true, stops after the last move without lifting so callers can inspect mid-drag state.
 */
async function touchSwipe(
  page: Page,
  selector: string,
  { dx, dy = 0, steps = 6, stepMs = 16, release = true, cancel = false }: { dx: number; dy?: number; steps?: number; stepMs?: number; release?: boolean; cancel?: boolean },
) {
  await page.evaluate(
    async ({ selector, dx, dy, steps, stepMs, release, cancel }) => {
      const el = document.querySelector<HTMLElement>(selector);
      if (!el) throw new Error(`Missing target ${selector}`);
      const r = el.getBoundingClientRect();
      const x0 = r.left + r.width / 2;
      const y0 = r.top + r.height / 2;
      const target = (document.elementFromPoint(x0, y0) as Element | null) ?? el;
      const make = (x: number, y: number) => {
        try {
          return new Touch({ identifier: 1, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y });
        } catch {
          return { identifier: 1, target, clientX: x, clientY: y, pageX: x, pageY: y, screenX: x, screenY: y } as unknown as Touch;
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
      let cx = x0;
      let cy = y0;
      for (let i = 1; i <= steps; i++) {
        await pause(stepMs);
        cx = x0 + (dx * i) / steps;
        cy = y0 + (dy * i) / steps;
        fire('touchmove', cx, cy, true);
      }
      if (release) {
        await pause(stepMs);
        fire(cancel ? 'touchcancel' : 'touchend', cx, cy, false);
      }
    },
    { selector, dx, dy, steps, stepMs, release, cancel },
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
  await day(page, {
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

test.describe('bar swipe on a phone (motion on)', () => {
  test.use({ ...small, viewport: { width: 390, height: 844 }, reducedMotion: 'no-preference' });

  test('horizontal swipe on the bottom bar moves edge-to-edge between works, commits past a third or on quick throw, and matches tab history', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // Hold halfway dragging left on the bar from Aujourd'hui towards Exporter les factures.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -160, steps: 6, stepMs: 20, release: false });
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

    // Release past a third -> switches to Exporter les factures.
    await releaseTouch(page, 'nav[data-part=thumb]', -160);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Exporter les factures');
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);

    // Quick throw left (< 1/3 width, high speed) -> switches to Thème sombre.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -95, steps: 3, stepMs: 12 });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');

    // Back button after bar swipe behaves identically to pressing the tab (goes back to Aujourd'hui).
    await goBack(page);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Swipe left back to Exporter les factures, then swipe right with warm Today visible behind edge-to-edge.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -170, steps: 5, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();

    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 180, steps: 6, stepMs: 16, release: false });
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

    await releaseTouch(page, 'nav[data-part=thumb]', 180);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await expect(page.locator('[data-layer]')).toHaveCount(0);
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });

  test('cancelled swipe and boundary resistance keep drafts, caret, scroll, focus, and lamps untouched', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    // First work (Aujourd'hui): swiping right resists and returns.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 180, steps: 6, stepMs: 20, release: false });
    const resistFirst = await page.evaluate(() => Math.round(document.getElementById('day-pane')!.getBoundingClientRect().left));
    expect(resistFirst).toBeGreaterThan(0);
    expect(resistFirst).toBeLessThan(40);
    await releaseTouch(page, 'nav[data-part=thumb]', 180);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Go to last work (Thème sombre), write a draft in its composer, keep caret & focus.
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Thème sombre' }).getByRole('button').first().tap();
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await page.getByRole('button', { name: 'Échange', exact: true }).tap();
    const field = page.locator('#factory-pane textarea').first();
    await field.fill('Brouillon à garder intact');
    await field.evaluate((el: HTMLTextAreaElement) => {
      el.focus();
      el.setSelectionRange(9, 9);
    });

    // Swipe left past the last work: resists and returns, keeping draft, caret, and focus.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -180, steps: 6, stepMs: 20, release: false });
    const resistLast = await page.evaluate(() => Math.round(document.getElementById('factory-pane')!.getBoundingClientRect().left));
    expect(resistLast).toBeLessThan(0);
    expect(resistLast).toBeGreaterThan(-40);
    await releaseTouch(page, 'nav[data-part=thumb]', -180);
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');
    await expect(field).toBeVisible();
    expect(await field.inputValue()).toBe('Brouillon à garder intact');
    expect(await field.evaluate((el: HTMLTextAreaElement) => ({ focused: document.activeElement === el, start: el.selectionStart }))).toEqual({ focused: true, start: 9 });

    // Short slow swipe right (< 1/3 width): springs back, stays on Thème sombre, draft & caret intact.
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 70, steps: 8, stepMs: 30 });
    await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText('Thème sombre');
    await expect(field).toBeVisible();
    expect(await field.inputValue()).toBe('Brouillon à garder intact');
    expect(await field.evaluate((el: HTMLTextAreaElement) => el.selectionStart)).toBe(9);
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
      await touchSwipe(page, 'nav[data-part=thumb]', { dx: -170, steps: 5, stepMs: 16 });
      await expect(page.getByRole('heading', { level: 1, name: expected })).toBeVisible();
      await expect(page.locator('nav[data-part=thumb] [data-lit]')).toContainText(expected);
    }
  });

  test('sideways phone (844x390) swipes between works on the bottom bar', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -320, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -320, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
    await touchSwipe(page, 'nav[data-part=thumb]', { dx: 320, steps: 6, stepMs: 16 });
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
  });
});

test.describe('bar swipe with reduced motion', () => {
  test.use({ ...small, viewport: { width: 390, height: 844 }, reducedMotion: 'reduce' });

  test('switches works at once without sliding layers or exit pictures', { tag: '@flow' }, async ({ page }) => {
    await setupPhone(page);
    await openWorksFromDay(page, ['Exporter les factures', 'Thème sombre']);

    await touchSwipe(page, 'nav[data-part=thumb]', { dx: -170, steps: 5, stepMs: 16, release: false });
    expect(await page.evaluate(() => getComputedStyle(document.getElementById('day-pane')!).transform)).toBe('none');
    await releaseTouch(page, 'nav[data-part=thumb]', -170);
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await expect(page.locator('[data-back-leave]')).toHaveCount(0);
  });
});

test.describe('bar swipe on a computer', () => {
  test.use({ viewport: { width: 1280, height: 800 }, isMobile: false, hasTouch: false, reducedMotion: 'no-preference' });

  test('has no effect on desktop', { tag: '@flow' }, async ({ page }) => {
    await open(page, undefined, true, true, {
      now,
      today: true,
      prepare(chat) {
        Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: seedOrders() });
      },
    });
    await page.locator('[data-part=day] [data-work]').filter({ hasText: 'Exporter les factures' }).getByRole('button').first().click();
    await expect(page.getByRole('heading', { level: 1, name: 'Exporter les factures' })).toBeVisible();
    await page.locator('nav[data-part=in-hand] [data-tab=day]').click();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);

    // Mouse drag across the desktop bar does not switch works.
    const box = await page.locator('nav[data-part=in-hand]').boundingBox();
    await page.mouse.move(box!.x + box!.width / 2, box!.y + box!.height / 2);
    await page.mouse.down();
    await page.mouse.move(box!.x + box!.width / 2 - 260, box!.y + box!.height / 2, { steps: 6 });
    await page.mouse.up();
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  });
});
