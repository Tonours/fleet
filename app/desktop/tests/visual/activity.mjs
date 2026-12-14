import { expect } from '@playwright/test';
import { join } from 'node:path';
import { activity, contacts } from '../activity.ts';
import { open, faint, filled } from '../rig.ts';

export async function missionScene(page, dist, now, file, settle, name = 'work') {
  const advice = name === 'advice';
  const agent = name === 'agent';
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  let snapshots = 0;
  const rig = await open(
    page,
    (board) => {
      snapshots++;
      if (agent) contacts(board);
      else activity(board, false);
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
  if (agent) {
    rig.chat.activity.push({
      seq: 1, thread: 'Tests', kind: 'dependency', subject: 'Interface',
      at: new Date(now - 150000).toISOString(), text: 'Correctif de navigation au clavier',
    });
    rig.chat.direct.push({
      seq: 1, mission: 'Navigation', thread: 'Tests', generation: 'v1', operation: 'one',
      sent: now - 240000, received: now - 180000, answered: now - 120000,
      message: 'Que reste-t-il à vérifier ?', reply: 'Je relance le test de la flèche haut dès que le correctif est prêt.',
    });
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    await expect(page.getByText('Que reste-t-il à vérifier ?')).toBeVisible();
    await page.getByRole('textbox', { name: 'Message direct à Tests' }).fill('Vérifie aussi la flèche bas.');
  }
  await settle(page);
  await page.screenshot({ path: file, animations: 'disabled', caret: 'hide' });
  expect(snapshots).toBe(1);
  expect(await filled(page)).toEqual([agent ? 'Envoyer à Tests' : advice ? 'Approuver la recommandation' : 'En parler avec Fleet']);
  expect(await faint(page, 'texts')).toEqual([]);
  expect(await faint(page)).toEqual([]);
  expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  return agent ? page.locator('[data-part=agent-dialogue] > aside').first().boundingBox() : list.boundingBox();
}

export async function missionReference(page, html, dir, prefix, name = 'work') {
  await page.route('https://prototype.test/**', (route) =>
    route.fulfill({ contentType: 'text/html; charset=utf-8', body: html }),
  );
  await page.goto('https://prototype.test/?' + (prefix.endsWith('-dark') ? 'dark' : 'light') + '#work');
  await page.locator('.tabs button').first().click();
  if (name === 'advice') await page.locator('#consult').click();
  if (name === 'agent') await page.locator('[data-person]').nth(1).click();
  const list = page.locator(name === 'agent' ? '#desk .shelf' : '#work .rail');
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
