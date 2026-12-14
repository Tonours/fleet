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
  await page.locator('[data-target="member:Navigation"]').click();
  const detail = page.getByRole('region', { name: 'Détail de l’agent' });
  await expect(detail).toContainText('Attend Validation clavier · Confirmer les flèches');
  await expect(detail).toContainText('Tester les flèches');
  released = true;
  await rig.refresh();
  await expect(detail).not.toContainText('Confirmer les flèches');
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

test('An agent awaiting the owner prevents an all-clear', { tag: '@flow' }, async ({ page }) => {
  let escalated = false;
  const rig = await open(
    page,
    (b) => {
      activity(b, false);
      b.desktop.missions[1].members[0].work!.dependencies = [
        { kind: escalated ? 'owner' : 'internal', target: 'q0', reason: 'Valider la livraison', since: Date.parse(b.at) },
      ];
    },
    true,
  );
  await expect(page.getByRole('region', { name: 'Missions en cours' })).toContainText('Attend une décision interne');
  escalated = true;
  await rig.refresh();
  await expect(page.getByText('Aucune décision en attente', { exact: false })).toHaveCount(0);
  await page.getByText('1 point à vérifier dans Fleet').click();
  await expect(page.getByText('Tickets · Zendesk · Valider la livraison', { exact: true })).toBeVisible();
});

test(
  'After a partial reading the selected mission, collapsed list and scroll position return',
  { tag: '@flow' },
  async ({ page }) => {
    let partial = false;
    await page.setViewportSize({ width: 1280, height: 800 });
    const rig = await open(
      page,
      (b) => {
        activity(b, false);
        b.desktop.moreLive = partial ? 1 : 0;
        const base = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: 24 }, (_, i) => ({
          ...base,
          id: 'm' + i,
          name: 'Mission ' + i,
        }));
      },
      true,
    );
    const list = page.getByRole('region', { name: 'Missions en cours' });
    const last = list.getByRole('button').last();
    await last.click();
    const top = await list.evaluate((el) => el.scrollTop);
    await page.getByRole('button', { name: 'Masquer la liste' }).click();
    partial = true;
    await rig.refresh();
    await expect(page.getByText('Dernier état connu', { exact: true })).toBeVisible();
    partial = false;
    await rig.refresh();
    await page.getByRole('button', { name: 'Afficher la liste' }).click({ timeout: 2000 });
    await expect(last).toHaveAttribute('aria-current', 'true');
    expect(await list.evaluate((el) => el.scrollTop)).toBe(top);
  },
);

test('An observed CI success is qualified in both list and detail', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      activity(b, false);
      const members = b.desktop.missions[0].members;
      const check = members[1].success!;
      check.observed = check.completed!;
      check.completed = null;
    },
    true,
  );
  await expect(
    page.getByRole('region', { name: 'Missions en cours' }).getByRole('button').first(),
  ).toContainText('Observé');
  await expect(page.getByText(/Succès observé il y a 22 min/)).toBeVisible();
});

test('When a mission ends, its replacement stays selected on reorder', { tag: '@flow' }, async ({ page }) => {
  let stage = 0;
  const rig = await open(
    page,
    (b) => {
      activity(b, stage === 2);
      if (stage) b.desktop.missions = b.desktop.missions.filter((m) => m.id !== 'd');
    },
    true,
  );
  const list = page.getByRole('region', { name: 'Missions en cours' });
  await list.getByRole('button', { name: /Filtres/ }).click();
  stage = 1;
  await rig.refresh();
  const nav = list.getByRole('button', { name: /Simplifier les menus/ });
  await expect(nav).toHaveAttribute('aria-current', 'true');
  stage = 2;
  await rig.refresh();
  await expect(nav).toHaveAttribute('aria-current', 'true');
});

test('An indexed owner question is shown only once', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      const question = b.needsYou.questions.items[0];
      activity(b, false);
      b.needsYou.questions.items = [{ ...question, id: 'q0', text: 'Envoyer la version ?' }];
      b.desktop.missions[1].members[0].work!.dependencies = [
        { kind: 'owner', target: 'q0', reason: 'Version', since: Date.parse(b.at) },
      ];
    },
    true,
  );
  await expect(page.getByRole('heading', { name: 'Envoyer la version ?' })).toBeVisible();
  await expect(page.getByText('1 point à vérifier dans Fleet')).toHaveCount(0);
});
