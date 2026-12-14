import { expect } from '@playwright/test';
import { join } from 'node:path';
import { activity } from '../activity.ts';
import { open, faint, filled } from '../rig.ts';

export async function missionScene(page, dist, now, file, settle, advice = false) {
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  let snapshots = 0;
  await open(
    page,
    (board) => {
      snapshots++;
      activity(board, false);
      if (advice) {
        board.desktop.advice = true;
        board.desktop.approveAdvice = true;
        board.desktop.missions[0].root = 'Navigation';
      }
    },
    true,
    false,
    { dist, now },
  );
  await expect(page.locator('[data-part=return]')).toBeVisible();
  const list = page.getByRole('region', { name: 'Missions en cours' });
  await expect(list.getByRole('button').first()).toContainText('22 min');
  if (advice) {
    await page.getByRole('button', { name: 'Demander conseil à Fleet' }).click();
    await expect(page.getByRole('button', { name: 'Approuver la recommandation' })).toBeVisible();
  }
  await settle(page);
  await page.screenshot({ path: file, animations: 'disabled', caret: 'hide' });
  expect(snapshots).toBe(1);
  expect(await filled(page)).toEqual([advice ? 'Approuver la recommandation' : 'En parler avec Fleet']);
  expect(await faint(page, 'texts')).toEqual([]);
  expect(await faint(page)).toEqual([]);
  expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  return list.boundingBox();
}

export async function missionReference(page, html, dir, prefix, name = 'work') {
  await page.route('https://prototype.test/**', (route) =>
    route.fulfill({ contentType: 'text/html; charset=utf-8', body: html }),
  );
  await page.goto('https://prototype.test/?' + (prefix.endsWith('-dark') ? 'dark' : 'light') + '#work');
  await page.locator('.tabs button').first().click();
  if (name === 'advice') await page.locator('#consult').click();
  const list = page.locator('#work .rail');
  await expect(list).toBeVisible();
  await page.evaluate(async () => {
    document.querySelector('footer').style.display = 'none';
    const box = document.querySelector('.box');
    box.style.height = innerHeight - box.getBoundingClientRect().top + 'px';
    await document.fonts.ready;
  });
  await page.mouse.move(0, 0);
  await page.screenshot({ path: join(dir, prefix + '-' + name + '.png'), animations: 'disabled', caret: 'hide' });
  return list.boundingBox();
}

export async function dependencyScene(page, dist, now, file, settle, upgraded) {
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  let snapshots = 0;
  await open(
    page,
    (board) => {
      snapshots++;
      activity(board, false);
    },
    true,
    false,
    { dist, now },
  );
  await expect(page.locator('[data-part=return]')).toBeVisible();
  await page.getByRole('button', { name: 'Flotte', exact: true }).click();
  const worker = page.locator('[data-target="member:Zendesk"]');
  await worker.locator('summary').click();
  if (upgraded) await expect(worker).toContainText('Attend Produit · Validation');
  await worker.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await page.mouse.move(0, 0);
  await settle(page);
  await page.screenshot({ path: file, animations: 'disabled', caret: 'hide' });
  expect(snapshots).toBe(1);
  expect(await faint(page, 'texts')).toEqual([]);
  expect(await faint(page)).toEqual([]);
  expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
}
