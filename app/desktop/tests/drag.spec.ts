import { expect, test, type Locator, type Page } from '@playwright/test';
import { order } from './factory';
import { finger, goBack, pocket, small } from './phone';
import { here, open, scrolls, source, tool } from './rig';
import { syntheticProfileOption } from './scenario';
import { other } from './sheet';

const now = Date.parse('2026-12-15T10:00:00Z');
test.use({ timezoneId: 'Europe/Paris' });

const start = (page: Page) =>
  open(page, undefined, true, true, {
    now,
    today: true,
    prepare({ factory, state }) {
      Object.assign(factory, { enabled: true, acts: true, orders: [order('tva', 'building', now, { title: 'Arrondir la TVA' })] });
      for (const effort of ['low', 'high', 'xhigh']) state.profiles!.push(syntheticProfileOption({ id: `sol-${effort}`, provider: 'codex', model: 'gpt-6.2-sol', effort, available: true }));
    },
  });

const profiles = (page: Page) => page.getByRole('combobox', { name: 'Choisir le profil et le modèle' });
/** What can stand on the bottom edge, how each one opens, and what has the focus back. */
const kinds: Record<string, { opens: (page: Page) => Promise<unknown>; from: (page: Page) => Locator; box: (page: Page) => Locator }> = {
  'a dialog': { opens: (page) => source(page).press('?'), from: source, box: (page) => page.getByRole('dialog', { name: 'Raccourcis' }) },
  'a question': { opens: (page) => tool(page, 'Oublier cet ordinateur'), from: source, box: (page) => page.getByRole('alertdialog') },
  'a menu': { opens: (page) => source(page).click(), from: source, box: (page) => page.getByRole('menu') },
  'a choice': { opens: (page) => profiles(page).click(), from: profiles, box: (page) => page.getByRole('listbox', { name: 'Profils Fleet' }) },
};
const place = (box: Locator) => box.evaluate((el) => el.getBoundingClientRect().toJSON() as DOMRect);
/** How far under its place it stands, and how much of its veil is left. */
const low = (box: Locator) =>
  box.evaluate((el) => {
    const veil = el.closest('[data-base-ui-portal]')!.querySelector('.veil')!;
    return { low: Math.round(el.getBoundingClientRect().bottom - innerHeight), veil: Number(Number(getComputedStyle(veil).opacity).toFixed(2)) };
  });
const grip = (box: Locator) => box.locator('[data-part=grip]');
/** The middle of its head, where nothing scrolls. */
const head = async (box: Locator) => {
  const { left, top, width } = await place(box);
  return { x: left + width / 2, y: top + 20 };
};
/** The first move that the browser tells of is 15 px from where the finger came down: a sheet does not take those. */
const slop = 18;

/** From here on each move stands still at its start, so that it says itself. */
const freezes = (page: Page, on = true) =>
  page.evaluate((on) => {
    const { prototype } = Element;
    const real = (Reflect.get(prototype, 'real') as typeof prototype.animate | undefined) ?? prototype.animate;
    Reflect.set(prototype, 'real', real);
    prototype.animate = on
      ? function (this: Element, ...how) {
          const move = real.apply(this, how);
          move.pause();
          return move;
        }
      : real;
  }, on);
const moveOf = (el: Locator) =>
  el.evaluate((el) => {
    const [move] = el.getAnimations().filter((one) => !(one instanceof CSSAnimation));
    const effect = move.effect as KeyframeEffect;
    const { duration, easing } = effect.getTiming();
    // A place of 0 says nothing of its height.
    const places = effect.getKeyframes().map(({ translate }) => parseFloat(String(translate).split(' ')[1] ?? '0'));
    return { duration: Number(duration), easing, places };
  });
const left = (page: Page) => page.locator('[data-part=left]');
/** What is left of the veil of a sheet that leaves, at each place. */
const clears = (page: Page) =>
  left(page).locator('.veil').evaluate((el) => (el.getAnimations()[0].effect as KeyframeEffect).getKeyframes().map(({ opacity }) => Number(opacity)));
/** The mark of what goes on by itself has no end. */
const finish = (page: Page) =>
  page.evaluate(() => {
    for (const move of document.getAnimations()) if (move.effect!.getComputedTiming().endTime !== Infinity) move.finish();
  });
/** It has come to its place by itself, and what stood there before has left: a quick machine is there before them. */
const rests = (box: Locator) =>
  expect
    .poll(async () => ({
      ...(await low(box)),
      moves: await box.evaluate((el) => [el, el.closest('[data-base-ui-portal]')!.querySelector('.veil')!].flatMap((one) => one.getAnimations()).length),
      left: await left(box.page()).count(),
    }))
    .toEqual({ low: 0, veil: 1, moves: 0, left: 0 });
/** It opens and rests. From then on each move stands still. */
async function comes(page: Page, { opens, box }: (typeof kinds)[string]) {
  await freezes(page, false);
  await opens(page);
  await rests(box(page));
  await freezes(page);
}

test.describe('a phone held upright', () => {
  test.use(small);
  test.beforeEach(async ({ page }) => {
    await pocket(page);
  });

  for (const [name, { opens, box }] of Object.entries(kinds))
    test(`${name} stands on the bottom edge, and follows the finger`, { tag: '@flow' }, async ({ page }) => {
      await start(page);
      await opens(page);
      const sheet = box(page);
      await rests(sheet);
      const { x, width, bottom, height } = await place(sheet);
      expect([x, width, bottom]).toEqual([0, 360, 780]);
      await expect(grip(sheet)).toBeVisible();
      /** Everything over it, and what each has in its own style. */
      const above = () =>
        sheet.evaluate((el) => {
          const all: string[] = [];
          for (let one = el.parentElement; one; one = one.parentElement) all.push(one.getAttribute('style') ?? '');
          return all;
        });
      const before = await above();
      const hand = await finger(page);
      await hand.down(await head(sheet));
      await hand.by(slop, 1);
      expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
      await hand.by(60, 4);
      expect(await low(sheet)).toEqual({ low: 60, veil: Number((1 - 60 / height).toFixed(2)) });
      await hand.by(40, 4);
      expect((await low(sheet)).low).toBe(100);
      expect(await above()).toEqual(before);
      // Upwards it resists.
      await hand.by(-200, 4);
      expect(await low(sheet)).toEqual({ low: -16, veil: 1 });
      await hand.by(-300, 4);
      expect((await low(sheet)).low).toBe(-32);
      await hand.up();
      await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
      await expect(sheet).toBeVisible();
    });

  for (const [name, one] of Object.entries(kinds))
    test(`${name} let go before a third comes back without a bounce, and leaves past it`, { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await start(page);
      const sheet = one.box(page);
      await comes(page, one);
      const { height } = await place(sheet);
      const third = Math.floor(height / 3);
      const hand = await finger(page);
      await hand.down(await head(sheet));
      await hand.by(slop, 1);
      await hand.by(third - 4, 4);
      // It has stopped there: nothing throws it.
      hand.rest(100);
      await hand.up();
      const back = await moveOf(sheet);
      expect([Math.round(back.places[0]), back.places.at(-1), back.easing]).toEqual([third - 4, 0, 'linear']);
      expect(back.places.every((place, i) => place >= 0 && (!i || place <= back.places[i - 1])), String(back.places)).toBe(true);
      expect(back.duration).toBeGreaterThanOrEqual(96);
      expect(back.duration).toBeLessThanOrEqual(480);
      await expect(sheet).toBeVisible();
      await finish(page);
      await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });

      await hand.down(await head(sheet));
      await hand.by(slop, 1);
      await hand.by(third + 4, 4);
      hand.rest(100);
      await hand.up();
      // It is gone at once: the page behind has the keyboard back, and what goes on is a picture.
      await expect(sheet).toHaveCount(0);
      await expect(one.from(page)).toBeFocused();
      const out = await moveOf(left(page).locator('.rises'));
      expect([Math.round(out.places[0]), Math.round(out.places.at(-1)!)]).toEqual([third + 4, Math.round(height) + 24]);
      expect(out.places.every((place, i) => !i || place >= out.places[i - 1]), String(out.places)).toBe(true);
      const veil = await clears(page);
      expect([veil[0], veil.at(-1)]).toEqual([expect.closeTo(1 - (third + 4) / height, 2), 0]);
      await finish(page);
      await expect(left(page)).toHaveCount(0);
    });

  test('a sheet thrown from near its place leaves at the speed of the finger, and a slow one stays', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page);
    const one = kinds['a dialog'];
    const sheet = one.box(page);
    const hand = await finger(page);
    const first: number[] = [];
    for (const [way, leaves] of [[6, false], [9, true], [24, true]] as const) {
      await comes(page, one);
      await hand.down(await head(sheet));
      await hand.by(slop, 1);
      await hand.by(way * 6, 6);
      await hand.up();
      if (!leaves) {
        const { places } = await moveOf(sheet);
        expect(places[1]).toBeGreaterThan(places[0]);
        await finish(page);
        await page.keyboard.press('Escape');
      } else {
        await expect(sheet).toHaveCount(0);
        const { places } = await moveOf(left(page).locator('.rises'));
        first.push(places[1] - places[0]);
      }
      await expect(sheet).toHaveCount(0);
      await finish(page);
      await expect(left(page)).toHaveCount(0);
    }
    expect(first[1]).toBeGreaterThan(first[0]);
    // A page that is late hears of few places: the throw is still one.
    await comes(page, one);
    await hand.down(await head(sheet));
    await hand.by(slop, 1);
    for (let place = 0; place < 2; place++) {
      hand.rest(94);
      await hand.by(60, 1);
    }
    await hand.up();
    await expect(sheet).toHaveCount(0);
    await finish(page);
    await expect(left(page)).toHaveCount(0);
    // Or of a single one.
    await comes(page, one);
    await hand.down(await head(sheet));
    hand.rest(16);
    await hand.by(60, 1);
    await hand.up();
    await expect(sheet).toHaveCount(0);
    await finish(page);
    await expect(left(page)).toHaveCount(0);
    // One that the finger was bringing back stays, even past a third.
    await comes(page, one);
    const { height } = await place(sheet);
    await hand.down(await head(sheet));
    await hand.by(slop, 1);
    await hand.by(Math.ceil(height / 3) + 60, 6);
    await hand.by(-24, 6);
    await hand.up();
    expect((await moveOf(sheet)).places[0]).toBeGreaterThan(height / 3);
    await finish(page);
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
  });

  test('a sheet stops under the finger that catches it, on its way up and on its way back', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page);
    const { opens, box } = kinds['a dialog'];
    const sheet = box(page);
    // It opens by half, and the finger is there.
    await page.addStyleTag({ content: '.rises, .veil { animation-play-state: paused !important; animation-delay: -60ms !important }' });
    await opens(page);
    await expect(sheet).toBeVisible();
    const up = await low(sheet);
    expect(up.low).toBeGreaterThan(20);
    const hand = await finger(page);
    await hand.down(await head(sheet));
    expect(await low(sheet)).toEqual(up);
    await hand.by(slop, 1);
    await hand.by(-10, 2);
    expect((await low(sheet)).low).toBe(up.low - 10);
    await freezes(page);
    await hand.up();
    // Caught again on its way back, at 50 ms of it.
    await page.evaluate(() => document.getAnimations().forEach((move) => { move.currentTime = 50; }));
    const back = await low(sheet);
    expect(back.low).toBeLessThan(up.low - 10);
    expect(back.low).toBeGreaterThan(0);
    await hand.down(await head(sheet));
    expect(await low(sheet)).toEqual(back);
    await hand.by(slop, 1);
    await hand.by(12, 2);
    expect((await low(sheet)).low).toBe(back.low + 12);
    await hand.lost();
    await finish(page);
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    // And on its way back from over its place, where it resists.
    await hand.down(await head(sheet));
    await hand.by(-slop, 1);
    await hand.by(-400, 4);
    await hand.lost();
    await page.evaluate(() => document.getAnimations().forEach((move) => { move.currentTime = 20; }));
    const over = await low(sheet);
    expect(over.low).toBeLessThan(-10);
    await hand.down(await head(sheet));
    expect(await low(sheet)).toEqual(over);
    await hand.by(-slop, 1);
    expect(await low(sheet)).toEqual(over);
    await hand.by(-100, 2);
    expect((await low(sheet)).low).toBeLessThan(over.low);
    await hand.lost();
    await finish(page);
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
  });

  test('a sheet that resisted comes straight back, however fast the finger went', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page);
    const sheet = kinds['a dialog'].box(page);
    await comes(page, kinds['a dialog']);
    const hand = await finger(page);
    for (const [way, words] of [[-400, ''], [400, 'Un brouillon']] as const) {
      await sheet.evaluate((el, words) => el.querySelector('[data-part=dialog-body]')!.insertAdjacentHTML('beforeend', `<input value="${words}">`), words);
      await hand.down(await head(sheet));
      await hand.by(Math.sign(way) * slop, 1);
      await hand.by(way, 4);
      await hand.up();
      const { places } = await moveOf(sheet);
      expect(Math.round(places[0])).toBe(Math.sign(way) * 32);
      expect(places.every((place, i) => !i || Math.abs(place) <= Math.abs(places[i - 1])), String(places)).toBe(true);
      await finish(page);
      await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    }
    // Pulled up, then down again: it is still over its place.
    await sheet.evaluate((el) => el.querySelectorAll('input').forEach((box) => box.remove()));
    await hand.down(await head(sheet));
    await hand.by(-slop, 1);
    await hand.by(-100, 4);
    hand.rest(100);
    await hand.by(40, 2);
    await hand.up();
    expect(Math.round((await moveOf(sheet)).places[0])).toBe(-12);
    await expect(sheet).toBeVisible();
  });

  for (const [name, one] of Object.entries(kinds))
    test(`${name} that closes on its way goes down from there, at once`, { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await start(page);
      const sheet = one.box(page);
      const hand = await finger(page);
      /** The last one that left comes first. */
      const leaves = async (from: number) => {
        await page.keyboard.press('Escape');
        await expect(sheet).toHaveCount(0);
        expect((await moveOf(left(page).first().locator('.rises'))).places[0]).toBeCloseTo(from, 0);
      };
      await comes(page, one);
      await hand.down(await head(sheet));
      await hand.by(slop, 1);
      await hand.by(60, 4);
      hand.rest(100);
      await hand.up();
      // It comes back, and stands still at its start.
      expect((await low(sheet)).low).toBe(60);
      const role = await sheet.getAttribute('role');
      await leaves(60);
      await finish(page);
      // It rises, and stands still there.
      await page.addStyleTag({ content: `.rises[role=${role}], [data-part=left] .rises { animation-play-state: paused !important; animation-delay: -60ms !important }` });
      await one.opens(page);
      await expect(sheet).toBeVisible();
      const up = await low(sheet);
      expect(up.low).toBeGreaterThan(20);
      /** How low each frame shows it until it has left. */
      await page.evaluate(() => {
        const seen: number[] = [];
        Object.assign(window, { seen });
        const look = () => {
          const box = document.querySelector('[data-base-ui-portal] .rises');
          // A list stays there once it has left, and shows nothing.
          if (box?.checkVisibility()) seen.push(Math.round(box.getBoundingClientRect().bottom - innerHeight));
          requestAnimationFrame(look);
        };
        look();
      });
      await leaves(up.low);
      expect(Math.min(...(await page.evaluate(() => (window as unknown as { seen: number[] }).seen)))).toBeGreaterThanOrEqual(up.low - 1);
    });

  test('a button that closes a sheet sends it down to its edge, from where it is', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page);
    for (const [name, one] of Object.entries(kinds)) {
      const sheet = one.box(page);
      await comes(page, one);
      const { height } = await place(sheet);
      await goBack(page);
      await expect(sheet).toHaveCount(0);
      const { duration, easing, places } = await moveOf(left(page).locator('.rises'));
      expect({ name, duration, easing, places: places.map(Math.round) }).toEqual({ name, duration: 120, easing: 'cubic-bezier(0.4, 0, 1, 1)', places: [0, Math.round(height)] });
      await finish(page);
      await expect(left(page)).toHaveCount(0);
    }
  });

  test('a choice has the room of its mark before it is made, then the list leaves as high as it stood', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    const list = kinds['a choice'].box(page);
    const made = list.getByRole('option', { selected: true });
    await profiles(page).tap();
    await expect(made).toHaveText(/Par défaut/);
    expect(new Set(await list.getByRole('option').evaluateAll((all) => all.map((el) => el.firstElementChild!.clientWidth))).size).toBe(1);
    await list.getByRole('option', { name: /sol-high/ }).tap();
    await expect(list).toHaveCount(0);
    await expect(profiles(page)).toBeFocused();
    await profiles(page).tap();
    await expect(made).toHaveText(/sol-high/);
  });

  test('what scrolls in a sheet keeps its scroll, and the sheet follows from its top', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    await page.keyboard.press('?');
    const sheet = page.getByRole('dialog', { name: 'Raccourcis' });
    const body = sheet.locator('[data-part=dialog-body]');
    await rests(sheet);
    const { left: x, top: y } = await place(body);
    const read = () => body.evaluate((el) => Math.round(el.scrollTop));
    const hand = await finger(page);
    // Upwards at the top, it is a scroll.
    await hand.down({ x: x + 60, y: y + 300 });
    await hand.by(-200, 8);
    hand.rest(200);
    await hand.up();
    await expect.poll(read).toBeGreaterThan(100);
    expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
    // Down from there too.
    await scrolls(body, 150);
    await hand.down({ x: x + 60, y: y + 60 });
    await hand.by(100, 8);
    hand.rest(200);
    await hand.up();
    await expect.poll(read).toBeLessThan(100);
    expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
    // At its top the sheet comes.
    await scrolls(body, 0);
    await hand.down({ x: x + 60, y: y + 60 });
    await hand.by(slop, 1);
    await hand.by(90, 4);
    expect((await low(sheet)).low).toBe(90);
    // From one side to the other it does not.
    await hand.lost();
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    await hand.down({ x: x + 60, y: y + 60 });
    await hand.by(40, 4, 160);
    expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
    await hand.up();
    await expect(sheet).toBeVisible();
  });

  test('a sheet never leaves the finger with words in its box', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    await page.locator('[data-part=day]').getByRole('button', { name: /Arrondir la TVA/ }).tap();
    await (await other(page, 'Abandonner…')).tap();
    const sheet = page.getByRole('alertdialog');
    const box = sheet.getByRole('textbox', { name: 'Pourquoi' });
    await box.fill('Le client a changé d’avis');
    await rests(sheet);
    const hand = await finger(page);
    await hand.down(await head(sheet));
    await hand.by(slop, 1);
    await hand.by(225, 3);
    expect((await low(sheet)).low).toBe(24);
    await hand.up();
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    await expect(box).toHaveValue('Le client a changé d’avis');
    // Its button closes it, and the words wait there.
    await sheet.getByRole('button', { name: 'Annuler' }).tap();
    await expect(sheet).toHaveCount(0);
    await (await other(page, 'Abandonner…')).tap();
    await rests(sheet);
    await expect(box).toHaveValue('Le client a changé d’avis');
    // A finger that starts in the box writes there.
    await box.fill('');
    const { x, y } = (await box.boundingBox())!;
    await hand.down({ x: x + 60, y: y + 20 });
    await hand.by(300, 6);
    expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
    await hand.up();
    // Words that come while the finger holds it are a draft too.
    await box.focus();
    await hand.down(await head(sheet));
    await hand.by(slop, 1);
    await hand.by(225, 3);
    await page.keyboard.type('Non');
    await hand.up();
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    await expect(box).toHaveValue('Non');
    await box.fill('');
    await hand.down(await head(sheet));
    await hand.by(slop, 1);
    await hand.by(225, 3);
    await hand.up();
    await expect(sheet).toHaveCount(0);
  });

  test('a finger that drags presses nothing, and a press on the veil only closes', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    await source(page).tap();
    const sheet = page.getByRole('menu');
    const row = sheet.getByRole('menuitem', { name: 'Oublier cet ordinateur' });
    await expect(row).toBeVisible();
    const { x, y } = (await row.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: x + 60, y: y + 24 });
    await expect(row).toHaveAttribute('data-press');
    // It is still over the row.
    await hand.by(slop, 1);
    await expect(row).not.toHaveAttribute('data-press');
    await hand.by(30, 2);
    await hand.lost();
    await expect.poll(() => low(sheet)).toEqual({ low: 0, veil: 1 });
    await expect(page.getByRole('alertdialog')).toHaveCount(0);
    // Under the veil stand the tools.
    const under = (await page.getByRole('button', { name: 'Chercher' }).boundingBox())!;
    await page.touchscreen.tap(under.x + 10, under.y + 10);
    await expect(sheet).toHaveCount(0);
    await expect(here(page)).toContainText('Aujourd’hui');
    await expect(source(page)).toBeFocused();
  });

  test('the search is no sheet: it keeps its place and its margins', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    await page.getByRole('button', { name: 'Chercher' }).tap();
    const box = page.getByRole('dialog', { name: 'Rechercher' });
    const field = await place(box.getByRole('searchbox'));
    const was = await place(box);
    expect(field.left - was.left).toBe(17);
    expect(was.bottom).toBeLessThan(small.viewport.height);
    const hand = await finger(page);
    await hand.down({ x: field.left + 20, y: field.top - 8 });
    await hand.by(300, 6);
    expect(await place(box)).toEqual(was);
    await hand.up();
    await expect(box).toBeVisible();
  });

  test('with less motion asked, a sheet follows the finger and jumps to its end', { tag: '@flow' }, async ({ page }) => {
    await start(page);
    for (const { opens, box } of Object.values(kinds)) {
      const sheet = box(page);
      await opens(page);
      await expect(sheet).toHaveCSS('animation-name', 'appear');
      await rests(sheet);
      const { height } = await place(sheet);
      const hand = await finger(page);
      for (const [way, stays] of [[height / 3 - 10, true], [height / 3 + 10, false]] as const) {
        await hand.down(await head(sheet));
        await hand.by(slop, 1);
        await hand.by(way, 4);
        expect((await low(sheet)).low).toBe(Math.round(way));
        hand.rest(100);
        await hand.up();
        if (stays) expect(await low(sheet)).toEqual({ low: 0, veil: 1 });
        await expect(sheet).toHaveCount(stays ? 1 : 0);
        await expect(left(page)).toHaveCount(0);
      }
    }
  });
});

for (const [form, use] of [
  ['a phone held sideways', { ...small, viewport: { width: 780, height: 360 } }],
  ['a window as narrow, under a mouse', { viewport: { width: 360, height: 780 } }],
  ['a wide window', { viewport: { width: 1440, height: 900 } }],
] as const)
  test.describe(form, () => {
    test.use(use);
    test('a dialog stands in the middle, a menu and a choice by their button, and none follows', { tag: '@flow' }, async ({ page }) => {
      if (form.startsWith('a phone')) await pocket(page);
      await start(page);
      const { width, height } = use.viewport;
      const sheet = kinds['a dialog'].box(page);
      await kinds['a dialog'].opens(page);
      const { x, y, width: wide, height: high, bottom } = await place(sheet);
      expect([Math.round(x + wide / 2), Math.round(y + high / 2)]).toEqual([width / 2, height / 2]);
      expect(bottom).toBeLessThan(height);
      await expect(sheet.locator('[data-part=grip]')).toBeHidden();
      if (form.startsWith('a phone')) {
        const hand = await finger(page);
        await hand.down(await head(sheet));
        await hand.by(200, 6);
        expect(await place(sheet)).toMatchObject({ y, bottom });
        await hand.up();
      }
      await page.keyboard.press('Escape');
      await expect(sheet).toHaveCount(0);
      await source(page).click();
      const menu = page.getByRole('menu');
      const button = await place(source(page));
      const { top, width: narrow } = await place(menu);
      expect(Math.abs(top - button.bottom - 4)).toBeLessThanOrEqual(1);
      expect(narrow).toBe(240);
      await expect(page.locator('.veil')).toBeHidden();
      await page.keyboard.press('Escape');
      await expect(menu).toHaveCount(0);
      await profiles(page).click();
      const list = kinds['a choice'].box(page);
      const above = await place(profiles(page));
      await expect.poll(async () => Math.round(above.top - (await place(list)).bottom)).toBe(8);
      expect((await place(list)).width).toBe(Math.min(368, width - 10));
      await expect(list.locator('[data-part=grip]')).toBeHidden();
      await expect(page.locator('.veil')).toBeHidden();
      // A line parts two groups, and stands over none.
      expect(await list.getByRole('group').evaluateAll((all) => all.map((el) => getComputedStyle(el).borderTopWidth))).toEqual(['0px', '1px']);
    });
  });
