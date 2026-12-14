import { expect } from '@playwright/test';
import { join } from 'node:path';

export async function dialogues(page, save) {
  for (const [key, name] of [
    ['?', 'help'],
    ['Control+k', 'search'],
  ]) {
    await page.keyboard.press(key);
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await page.clock.runFor(64);
    await page.mouse.move(0, 0);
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
