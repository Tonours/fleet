import { expect, test, type Locator, type Page } from '@playwright/test';
import { pocket, small } from './phone';
import { afterWorkspaceResize, open, scrolls, seedMessages, settled, visit } from './rig';

test.use(small);

const upright = { width: 360, full: 780, left: 456 };
const sideways = { width: 780, full: 360, left: 160 };
const box = (page: Page) => page.locator('[data-part=composer]');
const field = (page: Page) => box(page).getByRole('textbox');
const send = (page: Page) => box(page).locator('[type=submit]');
const last = (page: Page) => page.locator('[data-part=message]').last();

/** Give the system a long trip and drive its animations by hand. */
const time = 60000;
const tell = (page: Page, from: number, to: number, duration = time, done = 0) =>
  page.evaluate(([from, to, time, done]) => {
    const detail = { from, to, time, since: Date.now() - done * time, curve: [0, 0.6, 1] };
    dispatchEvent(new CustomEvent('fleet:keyboard', { detail }));
  }, [from, to, duration, done]);

const draw = (page: Page, fraction: number) =>
  page.evaluate(async ([time, fraction]) => {
    const moves = document.getAnimations().filter((move) => move.effect?.getTiming().duration === time);
    for (const move of moves) move.pause();
    await Promise.all(moves.map((move) => move.ready));
    for (const move of moves) move.currentTime = fraction * time;
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  }, [time, fraction]);

const top = (el: Locator) => el.evaluate((el) => Math.round(el.getBoundingClientRect().top));
const bottom = (el: Locator) => el.evaluate((el) => Math.round(el.getBoundingClientRect().bottom));
const whole = (el: Locator) =>
  expect.poll(() => el.evaluate((el) => {
    const { left, width, top, bottom } = el.getBoundingClientRect();
    return [top + 1, bottom - 1].every((y) => el.contains(document.elementFromPoint(left + width / 2, y)));
  })).toBe(true);

async function talk(page: Page, phone = upright, moves = true) {
  await page.setViewportSize({ width: phone.width, height: phone.full });
  await pocket(page);
  await open(page, undefined, true, false, { prepare: (chat) => seedMessages(chat, 10) });
  const exchange = page.locator('[data-part=open-exchange]');
  if (await exchange.isVisible()) await exchange.tap();
  await expect(last(page)).toBeVisible();
  await field(page).tap();
  await expect(field(page)).toBeFocused();
  if (moves) await page.emulateMedia({ reducedMotion: 'no-preference' });
  await draw(page, 0);
}

for (const phone of [upright, sideways]) {
  const { width, full, left } = phone;
  test(`the message follows the keyboard both ways at ${width}px`, { tag: '@flow' }, async ({ page }) => {
    await talk(page, phone);
    const before = await top(field(page));
    const read = await top(last(page));
    await tell(page, full, left);
    await draw(page, 0.5);
    await expect.poll(() => top(field(page))).toBeLessThan(before);
    await expect.poll(() => bottom(box(page).locator('.composer-box'))).toBeLessThanOrEqual(Math.ceil(full - (full - left) * 0.6));
    await expect.poll(() => page.evaluate(() => innerHeight)).toBe(full);
    await draw(page, 1);
    await expect.poll(() => bottom(send(page))).toBeLessThanOrEqual(left);
    const drawn = await top(field(page));
    await page.setViewportSize({ width, height: left });
    await expect(page.locator('[data-clips]')).toHaveCount(0);
    await whole(field(page));
    await whole(send(page));
    await expect.poll(() => top(field(page))).toBe(drawn);
    await expect.poll(() => top(last(page))).toBeLessThanOrEqual(read);
    const up = await top(field(page));
    await field(page).blur();
    await draw(page, 1);
    await expect.poll(() => top(field(page))).toBe(up);
    await expect(page.locator('[data-typing]')).toHaveCount(1);
    await tell(page, left, full);
    await page.setViewportSize({ width, height: full });
    await afterWorkspaceResize(page);
    await draw(page, 0);
    await expect.poll(() => top(field(page))).toBe(up);
    await draw(page, 1);
    await expect.poll(() => top(field(page))).toBe(before);
    await expect(page.locator('[data-typing]')).toHaveCount(0);
  });
}

test('a talk read to its end leaves nothing under its message as the keyboard of a phone held sideways goes', { tag: '@flow' }, async ({ page }) => {
  await talk(page, sideways);
  const { full, left, width } = sideways;
  const before = await top(field(page));
  await tell(page, full, left);
  await draw(page, 1);
  await page.setViewportSize({ width, height: left });
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  await whole(field(page));
  const column = page.locator('.scroller').filter({ has: box(page) });
  await scrolls(column, 0);
  await scrolls(column, 1e6);
  const up = await top(field(page));
  await tell(page, left, full);
  await page.setViewportSize({ width, height: full });
  await afterWorkspaceResize(page);
  await expect(page.locator('[data-compact]')).toHaveCount(1);
  await draw(page, 0);
  // The keyboard transform can round to a neighboring pixel at the resize boundary.
  await expect.poll(async () => Math.abs(await top(field(page)) - up)).toBeLessThanOrEqual(1);
  await draw(page, 1);
  await expect.poll(() => top(field(page))).toBe(before);
});

for (const phone of [upright, sideways]) {
  test(`back during the rise and a second tap during the fall continue from the part already travelled at ${phone.width}px`, { tag: '@flow' }, async ({ page }) => {
    await talk(page, phone);
    const { full, left, width } = phone;
    const before = await top(field(page));
    await tell(page, full, left, time, 0.5);
    await draw(page, 0.5);
    const half = await top(field(page));
    await tell(page, left, full);
    await draw(page, 0);
    await expect.poll(async () => Math.abs(await top(field(page)) - half)).toBeLessThan(3);
    await draw(page, 1);
    await expect.poll(() => top(field(page))).toBe(before);
    await tell(page, full, left);
    await draw(page, 1);
    await page.setViewportSize({ width, height: left });
    await expect(page.locator('[data-clips]')).toHaveCount(0);
    await whole(send(page));
    const up = await top(field(page));
    await tell(page, left, full, time, 0.5);
    await page.setViewportSize({ width, height: full });
    await afterWorkspaceResize(page);
    await draw(page, 0.5);
    const down = await top(field(page));
    await expect.poll(() => top(field(page))).toBeGreaterThan(up);
    await field(page).tap();
    await expect(field(page)).toBeFocused();
    await tell(page, full, left);
    await draw(page, 0);
    await expect.poll(async () => Math.abs(await top(field(page)) - down)).toBeLessThan(3);
    await draw(page, 1);
    await expect.poll(() => top(field(page))).toBe(up);
  });
}

test('a finger leads the field and the slash list, even over an earlier message', { tag: '@flow' }, async ({ page }) => {
  await talk(page);
  await field(page).fill('/');
  const list = page.getByRole('listbox', { name: 'Commandes et skills' });
  await expect(list).toBeVisible();
  await scrolls(page.getByRole('main'), 0);
  const read = await top(last(page));
  // The list slides into place as it opens.
  await settled(page);
  const input = await field(page).elementHandle();
  if (!input) throw new Error('The composer must exist to measure the gap');
  const readGap = () => list.evaluate((menu, input) =>
    input.getBoundingClientRect().top - menu.getBoundingClientRect().bottom, input);
  const gap = await readGap();
  const finger = (to: number) => page.evaluate((to) => {
    dispatchEvent(new CustomEvent('fleet:keyboard', { detail: { from: 780, to, held: 456, time: 0, since: Date.now(), curve: [0, 1] } }));
  }, to);
  await finger(780);
  await finger(600);
  await expect.poll(() => bottom(box(page))).toBe(600);
  // The keyboard and menu transforms can settle at fractional CSS pixels.
  await expect.poll(async () => Math.abs(await readGap() - gap)).toBeLessThanOrEqual(1);
  await finger(456);
  await expect.poll(async () => [await top(last(page)), await bottom(box(page))]).toEqual([read, 456]);
  await finger(680);
  await expect.poll(() => bottom(box(page))).toBe(680);
  await expect.poll(async () => [await top(last(page)), await bottom(box(page))]).toEqual([read, 680]);
  await tell(page, 680, 780, 0);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
});

test('a lost resize releases the page', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  await talk(page);
  const before = await top(field(page));
  await tell(page, 780, 456, 0);
  await expect.poll(() => bottom(box(page))).toBe(456);
  await page.clock.runFor(600);
  await expect.poll(() => top(field(page))).toBe(before);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
});

test('a late hide after release leaves the sideways composer at its resting place', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 866, height: 364 });
  await pocket(page);
  await open(page, undefined, true, false, { today: true });
  await field(page).tap();
  await expect(field(page)).toBeFocused();
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const before = await top(field(page));
  const beforeExtra = await page.locator('#main-pane main').evaluate((el) => el.scrollHeight - el.clientHeight);
  const full = 364 - 0.6;
  await tell(page, full, 126, time);
  await expect(page.locator('[data-clips]')).toHaveCount(2);
  // A slow frame lets the release timer fire before Android sends the cancelled hide.
  await page.clock.runFor(time + 600);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  await expect.poll(() => top(field(page))).toBe(before);
  // The late hide must neither yank the resting field up nor extend the scroller under the bar.
  await tell(page, 126, full, time);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  await expect.poll(() => top(field(page))).toBe(before);
  await expect.poll(() => page.locator('#main-pane main').evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(beforeExtra);
});

test('a keyboard height in the bottom bar never pushes the composer below its pane', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 866, height: 364 });
  await pocket(page);
  await open(page, undefined, true, false, { today: true });
  await field(page).tap();
  await expect(field(page)).toBeFocused();
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const before = await top(field(page));
  const { bottom: paneBottom, extra: beforeExtra } = await page.locator('#main-pane main').evaluate((el) => ({
    bottom: el.getBoundingClientRect().bottom,
    extra: el.scrollHeight - el.clientHeight,
  }));
  const inBar = paneBottom + 20;
  await page.evaluate(([from, to]) => {
    dispatchEvent(new CustomEvent('fleet:keyboard', { detail: { from, to, held: to, time: 0, since: Date.now(), curve: [0, 1] } }));
  }, [364, inBar]);
  await page.evaluate(([from, to, held]) => {
    dispatchEvent(new CustomEvent('fleet:keyboard', { detail: { from, to, held, time: 0, since: Date.now(), curve: [0, 1] } }));
  }, [364, 126, inBar]);
  await expect.poll(() => page.locator('#main-pane main').evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(beforeExtra);
  await tell(page, 126, 364, 0);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  await expect.poll(() => top(field(page))).toBe(before);
});

test('reduced motion and a resize without a callback need no animation', { tag: '@flow' }, async ({ page }) => {
  await talk(page, upright, false);
  await tell(page, 780, 456);
  await draw(page, 1);
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  await page.setViewportSize({ width: 360, height: 456 });
  await whole(send(page));
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.setViewportSize(small.viewport);
  await whole(field(page));
  await expect(page.locator('[data-clips]')).toHaveCount(0);
});

for (const kind of ['answer', 'work', 'dialog']) {
  test(`the field and act of a new ${kind} arrive over the keyboard`, { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(page, undefined, true, true, { prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, expects: true });
    } });
    let text: Locator;
    let act: Locator;
    if (kind === 'answer') {
      const card = page.locator('[data-part=ask-decision]');
      await card.locator('[data-option-other]').tap();
      text = card.getByRole('textbox');
      act = card.getByRole('button', { name: 'Continuer' });
    } else if (kind === 'work') {
      await visit(page, 'Usine');
      await page.getByRole('region', { name: 'Usine', exact: true }).getByRole('button', { name: 'Nouveau travail' }).tap();
      const form = page.getByRole('form', { name: 'Nouveau travail' });
      text = form.getByLabel('Demande');
      act = form.getByRole('button', { name: /^Lancer/ });
    } else {
      await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).tap();
      const entry = page.getByRole('button', { name: 'Voir le résultat' });
      const sheet = page.locator('[data-part=sheet]');
      await expect(sheet).toBeVisible();
      if (!(await entry.isVisible())) await sheet.locator('.order-foot button').first().tap();
      await entry.tap();
      const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
      await dialog.getByRole('button', { name: 'Ajouter une vérification' }).tap();
      text = dialog.getByLabel('Scénario');
      act = dialog.getByRole('button', { name: 'Enregistrer mon observation' });
    }
    await text.tap();
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await draw(page, 0);
    /** Asking for motion can start the entrance of a sheet that was already open. */
    await page.waitForFunction(() => document.getAnimations().every((move) =>
      move.playState !== 'running' || move.effect?.getComputedTiming().endTime === Infinity));
    const before = await top(act);
    await tell(page, 780, 456);
    await draw(page, 0.5);
    await expect.poll(() => bottom(act)).toBeLessThanOrEqual(586);
    await draw(page, 1);
    await expect.poll(() => top(act)).toBeLessThan(before);
    await expect.poll(() => bottom(act)).toBeLessThanOrEqual(456);
    await page.setViewportSize({ width: 360, height: 456 });
    await expect(page.locator('[data-clips]')).toHaveCount(0);
    await whole(text);
    await whole(act);
  });
}

test('the message stays over the day while the keyboard rises', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, false, { today: true });
  await field(page).tap();
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await tell(page, 780, 456);
  await draw(page, 1);
  await expect.poll(() => bottom(box(page))).toBeLessThanOrEqual(456);
  await whole(field(page));
  await whole(send(page));
});

test('a change of direction during resize keeps the position before the new layout', { tag: '@flow' }, async ({ page }) => {
  await talk(page);
  await tell(page, 780, 456);
  await draw(page, 1);
  await page.setViewportSize({ width: 360, height: 456 });
  await expect(page.locator('[data-clips]')).toHaveCount(0);
  const up = await top(field(page));
  await tell(page, 456, 780);
  await page.evaluate((time) => {
    addEventListener('resize', () => {
      const detail = { from: 780, to: 456, time, since: Date.now(), curve: [0, 0.6, 1] };
      dispatchEvent(new CustomEvent('fleet:keyboard', { detail }));
    }, { once: true });
  }, time);
  await page.setViewportSize(small.viewport);
  await afterWorkspaceResize(page);
  await draw(page, 1);
  await expect.poll(() => top(field(page))).toBe(up);
});
