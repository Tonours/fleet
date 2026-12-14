import { expect } from '@playwright/test';
import { join } from 'node:path';
import { personal } from '../personal.ts';
import { open, faint, filled } from '../rig.ts';

const views = { pr: 'Description', comments: 'Commentaires', ci: 'CI', files: 'Fichiers', demo: 'Démo' };

export async function personalScenes(page, dist, now, dir, prefix, settle, capture) {
  await page.clock.install({ time: now - 60_000 });
  await page.clock.pauseAt(now);
  let snapshots = 0;
  await open(
    page,
    (board) => {
      snapshots++;
      personal(board);
    },
    true,
    false,
    { dist, now },
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  const panel = page.getByRole('region', { name: 'Détail GitHub' });
  await expect(panel.getByText('Les droits suivent le rôle.')).toBeVisible();
  for (const [view, label] of Object.entries(views)) {
    await panel.getByRole('button', { name: label, exact: true }).click();
    if (view === 'files') {
      await panel.getByRole('button', { name: 'Lire les fichiers' }).click();
      await panel.getByText('icon.png · Modifié').click();
    }
    if (view === 'demo') {
      await panel.getByRole('button', { name: 'Chercher une démo' }).click();
      await expect(panel.getByText(/Aucune démo confirmée/)).toBeVisible();
    }
    await panel.evaluate((node) => node.scrollIntoView({ block: 'center' }));
    await page.mouse.move(0, 0);
    await settle(page);
    const key = prefix + '-personal-' + view;
    await page.screenshot({ path: join(dir, key + '.png'), animations: 'disabled', caret: 'hide' });
    capture(key);
    expect(await faint(page, 'texts')).toEqual([]);
    expect(await faint(page)).toEqual([]);
    expect((await filled(page)).length).toBeLessThanOrEqual(1);
    expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  }
  expect(snapshots).toBe(1);
  return page.getByRole('complementary', { name: 'Liste des PR' }).boundingBox();
}

export async function personalReference(page, html, dir, prefix) {
  await page.route('https://prototype.test/**', (route) =>
    route.fulfill({ contentType: 'text/html; charset=utf-8', body: html }),
  );
  await page.goto('https://prototype.test/?' + (prefix.endsWith('-dark') ? 'dark' : 'light') + '#pr');
  await page.evaluate(async () => {
    document.querySelector('footer').style.display = 'none';
    const box = document.querySelector('.box');
    box.style.height = innerHeight - box.getBoundingClientRect().top + 'px';
    await document.fonts.ready;
  });
  for (const view of Object.keys(views)) {
    const button = page.locator('[aria-pressed][data-mode-x="' + (view === 'pr' ? 'body' : view) + '"]');
    await button.click();
    await expect(button).toHaveAttribute('aria-pressed', 'true');
    await page.mouse.move(0, 0);
    await page.screenshot({
      path: join(dir, prefix + '-personal-' + view + '.png'),
      animations: 'disabled',
      caret: 'hide',
    });
  }
  return page.locator('#desk > :first-child').boundingBox();
}
