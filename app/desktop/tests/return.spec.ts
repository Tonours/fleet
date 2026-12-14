import { expect, test, type Page } from '@playwright/test';
import { open } from './rig';

const block = (page: Page) => page.locator('[data-part=return]');
const lu = (page: Page) => block(page).getByRole('button', { name: 'Lu', exact: true });
const read = (page: Page) => block(page).getByText('Marqué comme lu');

/** Positions that decide whether the page moved. */
const measure = (page: Page) =>
  page.evaluate(() => {
    const main = document.querySelector('main')!;
    const box = (el?: Element | null) => el?.getBoundingClientRect();
    return {
      top: main.scrollTop,
      anchor: box(main.querySelector('section:not([hidden]) > [data-anchor]'))!.top,
      block: box(main.querySelector('[data-part=return]')),
    };
  });

/** Open Fil with a long list, and hold each acknowledgement until `confirm`. */
async function start(page: Page) {
  const rig = await open(page, undefined, true);
  await expect(block(page)).toBeVisible();
  const marks: unknown[] = [];
  let confirm!: () => void;
  const gate = new Promise<void>((done) => (confirm = done));
  const original = rig.chat.handle;
  rig.chat.handle = ((q: Parameters<typeof original>[0]) => {
    if (!q.read?.mark) return original(q);
    marks.push(q.read);
    return gate.then(() => (rig.options.failPage ? 'timeout' : original(q)));
  }) as unknown as typeof original;
  const { anchor, block: box } = await measure(page);
  return { ...rig, marks, confirm, height: anchor - box!.top };
}

const scroll = (page: Page, top: number) =>
  page.evaluate((y) => document.querySelector('main')!.scrollTo(0, y), top);

const places = [
  ['the top', () => 0],
  ['part of the block', (h: number) => Math.min(10, h - 1)],
  ['the whole block', (h: number) => Math.ceil(h)],
  ['past the block', (h: number) => Math.ceil(h) + 20],
] as const;

for (const [where, at] of places) {
  for (const by of ['J', 'wheel'])
    test(
      `T14 · ${by} acknowledges without moving the page, from ${where}`,
      { tag: '@flow' },
      async ({ page }) => {
        const { marks, confirm, height, chat } = await start(page);
        // Start from a row in view, so that moving on needs no scrolling of its own.
        await page.locator('[data-seq] summary').first().focus();
        await scroll(page, at(height));
        if (by === 'J') await page.keyboard.press('j');
        else {
          await page.mouse.move(450, 500);
          await page.mouse.wheel(0, 1);
          await page.waitForTimeout(200);
        }
        await expect.poll(() => marks.length).toBe(1);
        const before = await measure(page);
        confirm();
        await expect(read(page)).toHaveCSS('visibility', 'visible');
        const after = await measure(page);
        expect(Math.abs(after.anchor - before.anchor)).toBeLessThanOrEqual(1);
        expect(after.top).toBe(before.top);
        expect(after.block!.height).toBe(before.block!.height);
        await expect(lu(page)).toHaveCount(0);
        expect(chat.reads.get('feed')).toBe(1200);
        await page.keyboard.press('k');
        expect(marks).toHaveLength(1);
      },
    );

  // A click may leave the focus where it was, as WebKit does: only the keyboard starts from `Lu`.
  for (const by of ['click', 'Enter', 'Space', 'click during a pending mark'])
    test(`T14 · Lu by ${by} gives its height back, from ${where}`, { tag: '@flow' }, async ({ page }) => {
      const { marks, confirm, height } = await start(page);
      await scroll(page, at(height));
      if (by.endsWith('mark')) {
        await page.locator('[data-seq] summary').first().focus();
        await page.keyboard.press('j');
        await expect.poll(() => marks.length).toBe(1);
      }
      if (by.startsWith('click')) await expect(lu(page)).not.toBeFocused();
      else await lu(page).evaluate((el) => el.focus({ preventScroll: true }));
      const before = await measure(page);
      if (by.startsWith('click')) await lu(page).evaluate((el: HTMLElement) => el.click());
      else await page.keyboard.press(by);
      await expect.poll(() => marks.length).toBe(1);
      confirm();
      await expect(block(page)).toHaveCount(0);
      await expect(page.getByRole('main')).toBeFocused();
      const after = await measure(page);
      const s = before.top;
      expect(Math.abs(after.top - Math.max(0, s - height))).toBeLessThanOrEqual(1);
      const rise = s >= height ? 0 : height - s;
      expect(Math.abs(before.anchor - after.anchor - rise)).toBeLessThanOrEqual(1);
      expect(marks).toHaveLength(1);
    });
}

for (const [name, act, focused] of [
  ['a dialog opened', (page) => page.keyboard.press('?'), '[role=dialog] button'],
  ['another row reached', (page) => page.locator('[data-seq] summary').nth(1).focus(), 'summary'],
  ['another space opened', (page) => page.keyboard.press('3'), undefined],
] as [string, (page: Page) => Promise<void>, string | undefined][])
  test(`T14 · Lu leaves the focus to ${name} since`, { tag: '@flow' }, async ({ page }) => {
    const { marks, confirm, chat } = await start(page);
    await lu(page).evaluate((el: HTMLElement) => el.click());
    await expect.poll(() => marks.length).toBe(1);
    await act(page);
    // Base UI moves focus on the next frame. Hold the acknowledgement until it has landed.
    if (focused) await expect(page.locator(focused + ':focus')).toHaveCount(1);
    const held = () => page.evaluateHandle(() => document.activeElement!);
    const before = await held();
    if (focused) expect(await before.evaluate((el, css) => el.matches(css), focused)).toBe(true);
    confirm();
    await expect(block(page)).toHaveCount(0);
    expect(chat.reads.get('feed')).toBe(1200);
    expect(await before.evaluate((el) => el === document.activeElement)).toBe(true);
  });

test(
  'T14 · a read block leaves with the space and a failure never marks it',
  { tag: '@flow' },
  async ({ page }) => {
    const { marks, confirm, chat, options } = await start(page);
    options.failPage = true;
    confirm();
    await page.keyboard.press('j');
    const error = page.locator('[data-part=return-error]');
    await expect(error).toContainText('Reprise à vérifier');
    await expect(error).toContainText('47 nouvelles');
    await expect(page.getByRole('button', { name: 'Lu', exact: true })).toHaveCount(0);
    await expect(page.getByText('Marqué comme lu')).toHaveCount(0);
    expect(chat.reads.get('feed')).toBe(1153);

    options.failPage = false;
    await error.getByRole('button', { name: 'Recharger' }).click();
    await expect(lu(page)).toBeVisible();
    await page.keyboard.press('j');
    await expect(read(page)).toHaveCSS('visibility', 'visible');
    expect(marks).toHaveLength(2);
    // Coming back to the window finds nothing new: the page still does not move.
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
    await page.waitForTimeout(300);
    await expect(read(page)).toHaveCSS('visibility', 'visible');
    await page.keyboard.press('3');
    await page.keyboard.press('1');
    await expect(block(page)).toHaveCount(0);
  },
);

test(
  'T14 · a late refusal removes the summary and acknowledges nothing',
  { tag: '@flow' },
  async ({ page }) => {
    const { confirm, chat, marks } = await start(page);
    await page.keyboard.press('j');
    await expect.poll(() => marks.length).toBe(1);
    chat.state.refuse = true;
    confirm();
    await expect(page.locator('[data-part=return], [data-part=return-error]')).toHaveCount(0);
    expect(chat.reads.get('feed')).toBe(1153);
  },
);

test('T15 · days stand between rows that stay anchors of the space', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    const day = (n: number) => new Date(Date.parse(board.at) - n * 86400000).toISOString();
    for (const e of board.desktop.feed.events) {
      const age = board.desktop.feed.cursor.seq - e.seq;
      e.at = day(age < 10 ? 0 : age < 20 ? 1 : age < 30 ? 2 : 9);
    }
  });
  const days = page.locator('[data-part=day]');
  await expect(days).toHaveText(['Hier', /^\p{L}+ \d{2}\/\d{2}\/\d{4}$/u, /^\p{L}+ \d{2}\/\d{2}\/\d{4}$/u]);
  const { stray, anchored } = await page.evaluate(() => ({
    stray: [...document.querySelectorAll('[data-seq]')].filter(
      (el) => el.parentElement!.getAttribute('aria-label') !== 'Fil' || !el.matches('[data-anchor]'),
    ).length,
    anchored: document.querySelectorAll('[data-part=day][data-anchor]').length,
  }));
  expect([stray, anchored]).toEqual([0, 0]);
});

for (const width of [360, 900])
  test(`newer events wait in a band that hides no text, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    const { state, refresh } = await open(page);
    await scroll(page, 300);
    state.latest += 47;
    await refresh();
    const band = page.locator('[data-part=newer]');
    await expect(band.getByRole('button', { name: '47 événements plus récents' })).toBeVisible();
    const start = await band.evaluate(el => el.getBoundingClientRect().top -
      document.querySelector('main')!.getBoundingClientRect().top + document.querySelector('main')!.scrollTop);
    for (const delta of [20, 33, 47, 61]) {
      await scroll(page, start + delta);
      const leaks = await band.evaluate((el) => {
        const { top, bottom } = el.getBoundingClientRect();
        const column = document.querySelector('[data-seq] summary')!.getBoundingClientRect();
        const found: string[] = [];
        for (let x = column.left; x < column.right; x += 12)
          for (let y = top + 1; y < bottom; y += 6) {
            const hit = document.elementFromPoint(x, y)!;
            if (!el.contains(hit)) found.push(hit.tagName + ' ' + hit.textContent!.slice(0, 20));
          }
        return found.concat(
          getComputedStyle(el).backgroundColor === getComputedStyle(document.body).backgroundColor
            ? []
            : ['transparent'],
        );
      });
      expect(leaks).toEqual([]);
    }
    // A row reached from the keyboard is not hidden behind the band.
    await page.locator('[data-seq] summary').nth(8).focus();
    for (let i = 0; i < 7; i++) await page.keyboard.press('k');
    const [focused, edge] = await page.evaluate(() => [
      document.activeElement!.getBoundingClientRect().top,
      document.querySelector('[data-part=newer]')!.getBoundingClientRect().bottom,
    ]);
    expect(focused).toBeGreaterThanOrEqual(edge - 1);
  });

test('G6 · the block keeps its size once read, with large text', { tag: '@flow' }, async ({ page }) => {
  const { confirm } = await start(page);
  const look = () =>
    block(page).evaluate((el) => {
      const probe = el.appendChild(document.createElement('i'));
      probe.style.backgroundColor = 'var(--surface-subtle)';
      const quiet = getComputedStyle(probe).backgroundColor;
      probe.remove();
      const title = document.querySelector('main h1')!.getBoundingClientRect();
      const [before, after] = [...el.querySelector('[data-action=read]')!.parentElement!.children].map((x) =>
        x.getBoundingClientRect(),
      );
      return {
        // `Lu` and what replaces it hold one cell, or each would take its own line.
        shared:
          Math.abs(before.right - after.right) <= 1 &&
          Math.abs(before.top + before.bottom - after.top - after.bottom) <= 2,
        height: el.getBoundingClientRect().height,
        quiet: getComputedStyle(el).backgroundColor === quiet,
        // The surface reaches out of the column, its text stays on the edge of the titles.
        edge: el.querySelector('p')!.getBoundingClientRect().left - title.left,
        out:
          (title.left - el.getBoundingClientRect().left) /
          parseFloat(getComputedStyle(document.documentElement).fontSize),
      };
    });
  const sizes = [
    [900, 16],
    [420, 24],
    [420, 32],
  ];
  const heights = async () => {
    const found: number[] = [];
    for (const [width, root] of sizes) {
      await page.setViewportSize({ width, height: 720 });
      await page.evaluate((px) => (document.documentElement.style.fontSize = px + 'px'), root);
      const at = await look();
      expect.soft(at.shared, width + ' px').toBe(true);
      expect.soft(at.quiet, width + ' px').toBe(true);
      expect.soft(Math.abs(at.edge), width + ' px').toBeLessThanOrEqual(1);
      expect.soft(Math.abs(at.out - 0.75), width + ' px').toBeLessThanOrEqual(0.05);
      found.push(at.height);
    }
    return found;
  };
  const before = await heights();
  await page.locator('[data-seq] summary').first().focus();
  await page.keyboard.press('j');
  confirm();
  await expect(read(page)).toHaveCSS('visibility', 'visible');
  expect(await heights()).toEqual(before);
});
