import { expect } from '@playwright/test';
import { join } from 'node:path';
import { personal } from '../personal.ts';
import { open, faint, filled } from '../rig.ts';

const views = { pr: 'Description', comments: 'Commentaires', ci: 'CI', files: 'Fichiers', demo: 'Démo' };
/** The same facts on the sheet of a work: each one is a part of one page. */
const parts = { pr: 'description', comments: 'reviewing', ci: 'checking', files: 'building', demo: 'demo' };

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
  const dayRow = page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ });
  await dayRow.click();
  const panel = page.getByRole('region', { name: 'Détail GitHub' });
  await expect(panel.getByText('Les droits suivent le rôle.')).toBeVisible();
  const tabbed = (await panel.locator('[data-part=order-part]').count()) === 0;
  for (const [view, label] of Object.entries(views)) {
    const part = panel.locator('[data-part=order-part][data-step=' + parts[view] + ']');
    if (tabbed) await panel.getByRole('button', { name: label, exact: true }).click();
    if (view === 'files' && tabbed) {
      await panel.getByRole('button', { name: 'Lire les fichiers' }).click();
      await panel.getByText('icon.png · Modifié').click();
    }
    if (view === 'demo') {
      await panel.getByRole('button', { name: 'Chercher une démo' }).click();
      await expect(panel.getByText(/Aucune démo confirmée/)).toBeVisible();
    }
    await (tabbed ? panel : part).evaluate((node, block) => node.scrollIntoView({ block }), tabbed ? 'center' : 'start');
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
  return tabbed ? page.getByRole('complementary', { name: 'Liste des PR' }).boundingBox() : null;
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
