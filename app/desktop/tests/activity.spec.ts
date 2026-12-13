import { test, expect } from '@playwright/test';
import { open, faint, filled } from './rig';
import { activity } from './activity';

test('A success reorders missions without moving the open detail', { tag: '@flow' }, async ({ page }) => {
  let fixed = false;
  const rig = await open(page, (b) => activity(b, fixed), true);
  const list = page.getByRole('region', { name: 'Missions en cours' });
  const rows = list.getByRole('button');
  await expect(rows.first()).toContainText('menus');
  await expect(rows.first()).toContainText('22 min');
  await expect(rows.first()).toContainText(/Code.*Tests/);
  await expect(rows.first()).toContainText('Neuvième raccourci');
  await expect(rows.nth(2)).toContainText('Heure inconnue');
  await expect(rows.last()).toContainText('Produit');
  await expect(rows.last()).toContainText('47 min');
  fixed = true;
  await rig.refresh();
  await expect(rows.first()).toContainText('Session');
  await expect(rows.nth(1)).toHaveAttribute('aria-current', 'true');
  await expect(rows.nth(1)).toContainText('0 min');
  await expect(rows.nth(1)).not.toContainText('Neuvième');
  await expect(page.getByRole('heading', { name: '8 raccourcis sur 12 validés.' })).toBeVisible();
  await rows.last().click();
  await expect(page.getByText('Tester les flèches', { exact: true }).first()).toBeVisible();
});

test('A partial reading does not present an all-clear', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      b.needsYou.questions.more = 3;
    },
    true,
  );
  await expect(page.getByRole('heading', { name: 'Dernier état connu' })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Missions en cours' })).toHaveCount(0);
  await rig.refresh();
  await expect(page.getByText('Aucune décision en attente')).toHaveCount(0);
});

test(
  'The mission desk fits the desktop and keeps a single primary action',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, (b) => activity(b, false), true);
    const list = page.getByRole('region', { name: 'Missions en cours' });
    await expect(list).toBeVisible();
    for (const [width, height] of [
      [900, 720],
      [1280, 800],
      [1440, 900],
      [1920, 1080],
    ]) {
      await page.setViewportSize({ width, height });
      expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
      expect(await filled(page)).toEqual(['En parler avec Fleet']);
      expect(await faint(page, 'texts')).toEqual([]);
    }
    await page.getByRole('button', { name: 'Masquer la liste' }).click();
    await expect(list).toBeHidden();
    await page.getByRole('button', { name: 'Afficher la liste' }).click();
    await expect(list).toBeVisible();
  },
);

test('Flotte names a dependency only when the agent reports it', { tag: '@flow' }, async ({ page }) => {
  let released = false;
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      const [worker, tests] = b.desktop.missions[0].members;
      tests.slug = 'Validation clavier';
      if (!released)
        worker.work!.dependencies = [
          { kind: 'agent', target: tests.id, reason: 'Confirmer les flèches', since: Date.parse(b.at) },
        ];
    },
    true,
  );
  await page.getByRole('button', { name: 'Flotte', exact: true }).click();
  const agent = page.locator('[data-target="member:Navigation"]');
  await agent.locator('summary').click();
  await expect(agent).toContainText('Attend Validation clavier · Confirmer les flèches');
  await expect(agent).toContainText('Tester les flèches');
  released = true;
  await rig.refresh();
  await expect(agent).not.toContainText('Confirmer les flèches');
});

test(
  'A pending intervention stays above the journal when no question is listed',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (b) => {
        activity(b, false);
        b.needsYou.blocked = { items: [{ name: 'Traduction' }], more: 0 };
      },
      true,
    );
    await expect(page.getByRole('region', { name: 'Missions en cours' })).toHaveCount(0);
    await page.getByText('1 point à vérifier dans Fleet').click();
    await expect(page.getByText('Traduction attend ton aide')).toBeVisible();
    await expect(page.getByText('Aucune décision en attente')).not.toBeVisible();
  },
);

test(
  'A long mission list scrolls independently and remembers the reading position',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await open(
      page,
      (b) => {
        activity(b, false);
        const item = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: 24 }, (_, i) => ({
          ...item,
          id: 'm' + i,
          name: 'Mission ' + i,
        }));
      },
      true,
    );
    const list = page.getByRole('region', { name: 'Missions en cours' });
    const last = list.getByRole('button').last();
    await last.click();
    const top = () => list.evaluate((el) => el.scrollTop);
    const position = await top();
    expect(position).toBeGreaterThan(0);
    await expect(page.getByRole('button', { name: 'En parler avec Fleet' })).toBeInViewport();
    await page.getByRole('button', { name: 'Masquer la liste' }).click();
    await page.getByRole('button', { name: 'Afficher la liste' }).click();
    expect(await top()).toBe(position);
    await expect(last).toHaveAttribute('aria-current', 'true');
  },
);

test('An incomplete live roster does not advance to the mission desk', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      activity(b, false);
      b.desktop.moreLive = 1;
    },
    true,
  );
  await expect(page.getByRole('region', { name: 'Missions en cours' })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Dernier état connu' })).toBeVisible();
});
