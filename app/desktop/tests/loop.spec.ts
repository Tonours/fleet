import { expect, test, type Locator, type Page } from '@playwright/test';
import { order } from './factory';
import { hide, open, visit } from './rig';
import { act, look, other, sheet } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
const view = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });
/** The marks of what goes on, not the ones of a press. */
const marks = (page: Page) => view(page).locator('[data-part=turning]');
const line = (page: Page, id: string) => view(page).locator(`[data-order=${id}] [data-part=turning]`);
/** On a sheet, what its agent does. */
const does = (page: Page) => sheet(page).getByRole('complementary').locator('header [data-part=turning]');

/** How a mark turns now: what moves it, in how many steps, how long a turn takes, and whether it goes on. */
const turn = (mark: Locator) =>
  mark.evaluate((el) =>
    el.getAnimations().map((one) => {
      const { duration, iterations } = one.effect!.getComputedTiming();
      const [{ easing }] = (one.effect as KeyframeEffect).getKeyframes();
      return { name: (one as CSSAnimation).animationName, duration, easing, endless: iterations === Infinity, state: one.playState, start: one.startTime };
    }),
  );
const slow = { name: 'turn', duration: 3000, easing: 'steps(12)', endless: true };
const quick = { ...slow, duration: 1000 };
/** In step with the others, wherever it was when it started. */
const runs = { state: 'running', start: 0 };

/** Orders whose agents work, and one that waits for the owner. */
const factory = async (page: Page, ids = ['one', 'two', 'three']) => {
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: (chat) =>
      void Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        orders: [
          order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why }),
          ...ids.map((id) => (id === 'code' ? order(id, 'building', now) : order(id, 'admitted', now, { who: 'fleet', action: 'starts its agent' }))),
        ],
      }),
  });
  await visit(page, 'Usine');
  return rig;
};

test('One mark turns on a page, in twelve steps, beside what matters most', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await factory(page, ['one', 'two', 'code']);
  await expect(marks(page)).toHaveCount(3);
  const states = async (all: Locator) => (await Promise.all((await all.all()).map(turn))).map(([one]) => one.state);
  const turning = () => states(marks(page));
  await expect.poll(turning).toEqual(['paused', 'paused', 'running']);
  const last = marks(page).last();
  expect(await turn(last)).toEqual([expect.objectContaining({ ...slow, ...runs })]);

  // Out of sight it rests, and the next one in sight takes its place.
  await page.setViewportSize({ width: 1280, height: 260 });
  await last.evaluate((el) => {
    const box = el.closest('section')!;
    box.scrollTop = 0;
  });
  await expect(last).not.toBeInViewport();
  await expect.poll(async () => (await turning()).at(-1)).toBe('paused');
  await expect.poll(async () => (await turning()).filter((state) => state === 'running')).toEqual(['running']);
  // An edge of it is not enough. Its box grows and shrinks as it turns, its centre stays.
  const show = (height: number) =>
    last.evaluate((el, height) => {
      const box = el.closest('section')!;
      const seen = () => {
        const mark = el.getBoundingClientRect();
        return box.getBoundingClientRect().bottom - (mark.top + mark.bottom - parseFloat(getComputedStyle(el).height)) / 2;
      };
      box.scrollTop += height - seen();
      return new Promise<number>((drawn) => requestAnimationFrame(() => requestAnimationFrame(() => drawn(seen()))));
    }, height);
  expect(await show(2)).toBeLessThan(4);
  expect((await turning()).at(-1)).toBe('paused');
  expect((await turning()).filter((state) => state === 'running')).toEqual(['running']);
  expect(await show(40)).toBeGreaterThan(30);
  await expect.poll(turning).toEqual(['paused', 'paused', 'running']);

  // On the sheet of an order, what its agent does says it better than its step.
  await page.setViewportSize({ width: 1280, height: 720 });
  await look(page, 'Ordre code');
  await expect.poll(() => states(sheet(page).locator('[data-part=turning]'))).toEqual(['paused', 'running']);
  expect(await turn(does(page))).toEqual([expect.objectContaining({ ...slow, ...runs })]);
});

test('A mark rests when nobody looks, and news that draw it again wake nothing', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const { chat } = await factory(page, ['one']);
  const state = async (id = 'one') => (await turn(line(page, id))).map((one) => one.state);
  await expect.poll(state).toEqual(['running']);
  await hide(page, true);
  expect(await state()).toEqual(['paused']);
  await hide(page, false);
  expect(await turn(line(page, 'one'))).toEqual([expect.objectContaining(runs)]);

  const point = (x: number) =>
    page.evaluate((x) => void document.body.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: 9, pointerType: 'mouse', bubbles: true })), x);
  await point(9);
  await page.clock.runFor(59_000);
  expect(await state()).toEqual(['running']);
  await page.clock.runFor(2_000);
  expect(await state()).toEqual(['paused']);
  chat.factory.orders.push(order('two', 'admitted', now, { who: 'fleet', action: 'starts its agent' }));
  await page.clock.runFor(21_000);
  await expect(line(page, 'two')).toBeInViewport();
  // A browser tells of a move at the same place when the page changes under the pointer: it is not a hand.
  await point(9);
  await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
  expect([await state('one'), await state('two')]).toEqual([['paused'], ['paused']]);
  await point(10);
  expect([await state('one'), await state('two')]).toEqual([['paused'], ['running']]);
  expect(await turn(line(page, 'two'))).toEqual([expect.objectContaining(runs)]);
});

test('The mark of a press turns three times as fast, and goes on when its owner has left', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const { holdRequest } = await factory(page, ['one']);
  await look(page, 'Ordre one');
  const asked = act(page).locator('button [data-part=turning]');
  const held = holdRequest('order');
  await (await other(page, 'Abandonner…')).click();
  await page.getByRole('alertdialog').getByLabel('Pourquoi').fill('Plus utile');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Abandonner' }).click();
  await page.clock.runFor(300);
  await page.getByRole('alertdialog').getByRole('button', { name: 'Fermer' }).click();
  await expect.poll(() => turn(asked)).toEqual([expect.objectContaining({ ...quick, ...runs })]);
  await page.clock.runFor(15_300);
  await expect(asked).toHaveCount(0);
  holdRequest('orders');
  await act(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await page.clock.runFor(300);
  await expect.poll(() => turn(asked)).toEqual([expect.objectContaining({ ...quick, ...runs })]);
  await page.clock.runFor(61_000);
  expect(await turn(asked)).toEqual([expect.objectContaining({ ...quick, ...runs })]);
  expect(await turn(does(page))).toEqual([expect.objectContaining({ ...slow, state: 'paused' })]);
  await hide(page, true);
  expect(await turn(asked)).toEqual([expect.objectContaining({ state: 'paused' })]);
  await hide(page, false);

  // With less motion nothing turns: the words say what goes on, and the mark of a press goes from full to half.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  expect(await turn(does(page))).toEqual([]);
  expect(await turn(asked)).toEqual([expect.objectContaining({ name: 'half', duration: 2000, easing: 'steps(1)', endless: true, state: 'running' })]);
  held.release('refused');
  await expect(asked).toHaveCount(0);
});
