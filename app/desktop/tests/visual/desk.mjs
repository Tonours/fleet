import { expect } from '@playwright/test';
import { join } from 'node:path';
import { open, faint, filled } from '../rig.ts';

/** The reading is over. The window before the menu of the bar said it on its « Actualiser » button. */
export async function read(page) {
  const button = page.getByRole('button', { name: 'Actualiser', exact: true, disabled: false });
  await expect(page.locator('main[aria-busy=false]').or(button)).toBeVisible();
}

export async function dialogues(page, save, settle) {
  for (const [key, name] of [
    ['?', 'help'],
    ['Control+k', 'search'],
  ]) {
    await page.keyboard.press(key);
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await page.clock.runFor(64);
    await page.mouse.move(0, 0);
    if (settle) await settle(page);
    await save(name, await dialog.boundingBox());
    await page.keyboard.press('Escape');
    await page.clock.runFor(64);
    await expect(dialog).toHaveCount(0);
  }
}

// Measure the owner's reference in the same browser as the candidate.
export async function referenceDesk(page, html, dir, prefix) {
  page.setDefaultTimeout(5000);
  await page.route('https://prototype.test/**', (route) =>
    route.fulfill({ contentType: 'text/html; charset=utf-8', body: html }),
  );
  await page.goto('https://prototype.test/?' + (prefix.endsWith('-dark') ? 'dark' : 'light') + '#mission');
  await page.locator('.tabs button').first().click();
  await page.evaluate(() => {
    document.querySelector('footer').style.display = 'none';
    const box = document.querySelector('.box');
    box.style.height = innerHeight - box.getBoundingClientRect().top + 'px';
  });
  await page.locator('.item[data-id="0"]').click();
  const shot = async (name) => {
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.fonts.ready.then(() => {}));
    await page.screenshot({
      path: join(dir, prefix + '-' + name + '.png'),
      animations: 'disabled',
      caret: 'hide',
    });
  };
  await shot('compare');
  const metrics = await measureDesk(page, true);
  await page.locator('.compare .preview').first().click();
  await shot('zoom');
  await page.keyboard.press('Escape');
  await page.locator('#hide').click();
  await shot('focus');
  return metrics;
}

export async function measureDesk(page, prototype) {
  return page.evaluate((prototype) => {
    const rect = (selector) =>
      [...document.querySelectorAll(selector)]
        .find((el) => el.clientHeight)
        .getBoundingClientRect()
        .toJSON();
    const heading = prototype ? '.main .content h1' : '[data-part=inline-decision] h1';
    return {
      header: rect('header'),
      projects: rect(prototype ? '.inbox' : '[data-part=projects]'),
      detail: rect(prototype ? '.main' : '[data-part=decision-detail]'),
      inspector: rect(prototype ? '#inspector' : 'aside[aria-label=Mission]'),
      title: rect(heading),
      font: getComputedStyle(document.querySelector(heading)).fontSize,
      previews: [
        ...document.querySelectorAll(prototype ? '.compare .preview' : '[data-part=inline-decision] img'),
      ].map((el) => (prototype ? el : el.closest('button')).getBoundingClientRect().toJSON()),
      gutter: prototype ? 0 : innerWidth - document.querySelector('main').clientWidth,
    };
  }, prototype);
}

export async function compareDesk(page, expected, save, record) {
  const button = page.getByRole('button', { name: /Agrandir.*Griser/ });
  await expect(button).toBeVisible();
  await page
    .locator('[data-part=inline-decision] img')
    .evaluateAll((imgs) => Promise.all(imgs.map((img) => img.decode())));
  const actual = await measureDesk(page, false);
  record(actual);
  await save('compare');
  await button.click();
  await page.clock.runFor(64);
  await expect(page.getByRole('dialog').getByRole('img')).toBeVisible();
  await expect(page.getByRole('dialog').getByRole('img')).toBeInViewport({ ratio: 1 });
  await save('zoom');
  await page.keyboard.press('Escape');
  await page.clock.runFor(64);
  await page.getByRole('button', { name: 'Masquer la liste' }).click();
  const restore = page.getByRole('button', { name: 'Afficher la liste' });
  await expect(restore).toBeFocused();
  await save('focus');
  await restore.click();
  await expect(page.getByRole('button', { name: 'Masquer la liste' })).toBeFocused();

  for (const panel of ['header', 'projects', 'detail', 'inspector']) {
    expect(actual[panel].y, panel).toBe(expected[panel].y);
    expect(actual[panel].x + (panel === 'inspector' ? actual.gutter : 0), panel).toBe(expected[panel].x);
    expect(actual[panel].width + (panel === 'detail' ? actual.gutter : 0), panel).toBe(expected[panel].width);
  }
  expect(actual.header.height).toBe(expected.header.height);
  expect(actual.font).toBe(expected.font);
  expect(actual.previews).toHaveLength(2);
  const [a, b] = actual.previews;
  expect(a.y).toBe(b.y);
  expect(a.x).toBe(actual.title.x);
  expect(b.right).toBe(actual.title.right);
  expect(b.x - a.right).toBe(expected.previews[1].x - expected.previews[0].right);
  expect(a.height).toBe(expected.previews[0].height);
  expect(b.height).toBe(a.height);
}

/** The two images of the question, where the build draws them: over its answers, or on the page beside them. */
const pictures = ':is([data-part=ask-decision], [data-part=subject]) button[aria-label^="Agrandir"]';

export async function measureChiefDecision(page) {
  return page.evaluate((pictures) => {
    const rect = (selector) => document.querySelector(selector).getBoundingClientRect().toJSON();
    const heading = '[data-part=priority] h2, [data-part=lead] h2';
    return {
      header: rect('header'),
      card: rect('[data-part=ask-decision]'),
      title: rect(heading),
      font: getComputedStyle(document.querySelector(heading)).fontSize,
      previews: [...document.querySelectorAll(pictures)].map((el) => el.getBoundingClientRect().toJSON()),
      scales: [...document.querySelectorAll(pictures + ' img')].map((img) => {
        const { width, height } = img.getBoundingClientRect();
        return Math.min(width / img.naturalWidth, height / img.naturalHeight);
      }),
      gutter: innerWidth - document.querySelector('main').clientWidth,
    };
  }, pictures);
}

export async function compareChiefDecision(page, save, record, settle) {
  const button = page.getByRole('button', { name: /Agrandir.*Griser/ });
  await expect(button).toBeVisible();
  await page
    .locator(pictures + ' img')
    .evaluateAll((imgs) => Promise.all(imgs.map((img) => img.decode())));
  const actual = await measureChiefDecision(page);
  record('compare', actual);
  expect(actual.previews).toHaveLength(2);
  for (const image of await page.locator(pictures).all()) await expect(image).toBeInViewport({ ratio: 1 });
  expect(actual.scales[0]).toBeCloseTo(actual.scales[1], 3);
  const [a, b] = actual.previews;
  if (a.y === b.y) {
    expect(a.height).toBe(b.height);
    expect(b.x).toBeGreaterThan(a.right);
  } else {
    expect(a.width).toBe(b.width);
    expect(b.x).toBe(a.x);
    expect(b.y).toBeGreaterThan(a.bottom);
  }
  if (settle) await settle(page);
  await save('compare');

  await button.click();
  await page.clock.runFor(64);
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('img')).toBeVisible();
  await expect(dialog.getByRole('img')).toBeInViewport({ ratio: 1 });
  record('zoom', await dialog.boundingBox());
  if (settle) await settle(page);
  await save('zoom');
  await page.keyboard.press('Escape');
  await page.clock.runFor(64);
  await expect(dialog).toHaveCount(0);
}

/** Two PRs to read, opened from the day. Each has its place along the top, and the first one shows. */
export async function worksScene(page, file, settle) {
  const places = page.getByRole('navigation', { name: 'Travaux ouverts' }).locator('[data-tab]');
  for (const at of [0, 1]) {
    await page.keyboard.press('0');
    await page.locator('[data-group=read] [data-item]').nth(at).click();
    await expect(places).toHaveCount(at + 2);
  }
  await places.nth(1).click();
  await expect(places.nth(1)).toHaveAttribute('aria-current', 'page');
  await settle(page);
  await page.screenshot({ path: file, animations: 'disabled', caret: 'hide' });
}

export async function conversationScene(page, dist, now, file, settle, isDark) {
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  let snapshots = 0;
  await open(
    page,
    (board) => {
      snapshots++;
      board.needsYou.questions = { items: [], more: 0 };
    },
    true,
    true,
    { dist, now },
  );
  await read(page);
  await expect(page.locator('[data-part=return]')).toBeVisible();
  await expect(page.locator('[data-part=priority]')).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: /^Message (à Fleet|au Chief)$/ })).toBeEditable();
  await settle(page);
  const geometry = await page.evaluate(() => {
    const rect = (selector) => document.querySelector(selector).getBoundingClientRect().toJSON();
    return {
      header: rect('header'),
      main: rect('main'),
      composer: rect('[data-part=composer]'),
      font: getComputedStyle(document.body).font,
      dark: matchMedia('(prefers-color-scheme: dark)').matches,
      overflow: document.documentElement.scrollWidth - innerWidth,
      height: document.querySelector('main').scrollHeight,
      viewport: document.querySelector('main').clientHeight,
    };
  });
  const notes = [];
  const actions = await filled(page);
  if (actions.length > 1) notes.push('filled actions: ' + actions.join(', '));
  const contrast = [...(await faint(page, 'texts')), ...(await faint(page))];
  if (contrast.length) notes.push('contrast: ' + contrast.join(', '));
  if (geometry.overflow) notes.push('horizontal overflow: ' + geometry.overflow);
  if (geometry.dark !== isDark) notes.push('wrong theme');
  await page.screenshot({ path: file, animations: 'disabled', caret: 'hide' });
  expect(snapshots).toBe(1);
  return { geometry, notes };
}
