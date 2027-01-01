import { expect, test } from '@playwright/test';
import { halts, order } from './factory';
import { learningStudy } from './factory-learning';
import { goBack, pocket, small } from './phone';
import { here, open, otherViews, places, projectPage, today, toProject, visit } from './rig';
import { lineOf, other, sheet, title } from './sheet';

const now = Date.parse('2026-12-15T10:00:00Z');

test('Usine is retired from the bar, Autres vues, shortcuts, help, and search', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        orders: [order('csv', 'building', now, { title: 'Exporter en CSV' })],
      });
    },
  });

  await expect(otherViews(page)).toHaveCount(0);
  await expect(page.locator('#factory-pane')).toHaveCount(0);
  await expect(page.locator('[data-part=factory]')).toHaveCount(0);

  await page.locator('[data-part=day] h1').focus();
  for (const key of ['u', '1']) {
    await page.keyboard.press(key);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  }

  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help).toBeVisible();
  await expect(help.getByText('Usine')).toHaveCount(0);
  await expect(help.getByText('Autres vues')).toHaveCount(0);
  await expect(help.getByText('Ce qu’il fait pour toi')).toBeVisible();
  await expect(help.getByText('Tout l’échange avec son agent, ou le fermer')).toBeVisible();
  await page.keyboard.press('Escape');

  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(search.getByRole('group', { name: 'Vues' }).getByRole('option', { name: 'Usine' })).toHaveCount(0);
  await search.getByRole('searchbox').fill('web');
  await expect(search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /web/ })).toBeVisible();
});

test('A project opens from Aujourd’hui, search, and an order sheet, and returns without Usine', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        lessons: [{ id: 'check:lint', kind: 'check', value: 'lint', orders: ['menu'], of: 6, add: { guidance: 'Vérifie le style.', threatAlways: false, step: null, wakes: null } }],
        orders: [
          order('clavier', 'building', now, { title: 'Navigation au clavier' }),
          order('menu', 'delivered', now, { title: 'Garder le menu ouvert' }),
          order('export', 'delivered', now - 86_400_000, { title: 'Exporter les factures', project: 'api' }),
        ],
      });
    },
  });

  // Project link on Aujourd’hui shows proposal badge and opens the project page beside the Chief.
  const webLink = page.locator('[data-part=day-projects] [data-project-link=web]');
  await expect(webLink).toHaveAccessibleName('web 1 proposition');
  await webLink.click();
  await expect(projectPage(page)).toBeVisible();
  await expect(projectPage(page).getByRole('button', { name: 'Aujourd’hui' })).toBeVisible();
  await expect(projectPage(page).getByRole('button', { name: 'Usine' })).toHaveCount(0);

  // Opening an order from the project shows the project name in the back button, never Usine.
  await lineOf(page, 'clavier').click();
  await expect(title(page)).toHaveText('Navigation au clavier');
  await expect(sheet(page).locator('[data-part=up]')).toHaveText('web');
  await expect(sheet(page).getByRole('button', { name: 'Usine' })).toHaveCount(0);
  await sheet(page).locator('[data-part=up]').click();
  await expect(projectPage(page)).toBeVisible();

  // « Tous les travaux finis » opens Travaux finis pre-filtered to that project.
  await projectPage(page).getByRole('button', { name: 'Tous les travaux finis' }).click();
  const finished = page.locator('[data-part=finished]');
  await expect(finished).toBeVisible();
  await expect(finished.locator('[data-part=project-filter]').getByRole('button', { name: 'web' })).toHaveAttribute('aria-pressed', 'true');
  await expect(finished).toContainText('Garder le menu ouvert');
  await expect(finished).not.toContainText('Exporter les factures');

  // Opening a project from search works too.
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('api');
  await search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /api/ }).click();
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('api');

  // Escape from a project opened from Aujourd’hui restores focus to the project link.
  await visit(page, 'Aujourd’hui');
  await webLink.click();
  await expect(projectPage(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(webLink).toBeFocused();

  // Project name on an order sheet opens the project page and returns to that order sheet.
  await page.locator('[data-part=day] [data-item]').filter({ hasText: 'Navigation au clavier' }).click();
  await expect(title(page)).toHaveText('Navigation au clavier');
  await expect(sheet(page).locator('[data-part=up]')).toHaveCount(0);
  await sheet(page).locator('[data-part=meta]').getByRole('button', { name: 'web' }).click();
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('web');
  await expect(projectPage(page).getByRole('button', { name: 'Navigation au clavier' }).first()).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Navigation au clavier');
});

test('A Fleet command outage opens its own sheet beside the Chief and recovers cleanly', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const stopped = order('csv', 'building', now, {
    title: 'Exporter en CSV',
    ...halts('/opt/fleet/bin/fleet is gone'),
  });
  const { chat, refresh } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['web'], orders: [stopped] });
    },
  });

  await page.locator('[data-part=lead]').getByRole('button', { name: 'Voir ce qui bloque' }).click();
  const outage = page.locator('[data-part=outage]');
  await expect(outage).toBeVisible();
  await expect(outage.getByRole('heading', { level: 1 })).toHaveText('La commande de Fleet ne se lance plus');
  await expect(outage).toContainText('/opt/fleet/bin/fleet');
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toBeVisible();

  // Clicking a halted order opens its sheet and Escape returns to the outage page.
  await outage.getByRole('button', { name: /Exporter en CSV/ }).click();
  await expect(title(page)).toHaveText('Exporter en CSV');
  await expect(sheet(page).locator('[data-part=up]')).toHaveText('La commande de Fleet');
  await page.keyboard.press('Escape');
  await expect(outage).toBeVisible();

  // Clearing the outage while viewing it never leaves an empty window.
  chat.factory.orders = [order('csv', 'building', now, { title: 'Exporter en CSV' })];
  await refresh();
  await expect(outage.getByRole('heading', { level: 1 })).toHaveText('La commande de Fleet répond de nouveau');
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test('Suspended orders have no Usine copy and remain reachable via Project and search', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        follows: true,
        projects: ['web'],
        orders: [order('csv', 'building', now, { title: 'Exporter en CSV', acts: ['suspend', 'abandon'] })],
      });
    },
  });

  await page.locator('[data-part=day] [data-item]').filter({ hasText: 'Exporter en CSV' }).click();
  await (await other(page, 'Suspendre…')).click();
  const dialog = page.getByRole('alertdialog', { name: 'Suspendre ce travail ?' });
  await expect(dialog).toBeVisible();
  await expect(dialog).not.toContainText('Usine');
  await dialog.getByLabel('Pourquoi').fill('On attend la suite');
  await dialog.getByRole('button', { name: 'Suspendre' }).click();
  await expect(dialog).toHaveCount(0);

  // Close its tab and return to Aujourd’hui: the suspended order is no longer on the day,
  // but is reachable both from its Project page and from Ctrl+K search.
  await page.getByRole('button', { name: /^Fermer l’onglet Exporter en CSV/ }).click();
  await expect(page.locator('[data-part=day]')).not.toContainText('Exporter en CSV');

  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Exporter');
  await expect(search.getByRole('group', { name: 'Suspendus' }).getByRole('option', { name: /Exporter en CSV/ })).toBeVisible();
  await page.keyboard.press('Escape');

  await toProject(page, 'web');
  await expect(lineOf(page, 'csv')).toContainText('Suspendu');
  await lineOf(page, 'csv').click();
  await expect(title(page)).toHaveText('Exporter en CSV');
  await expect(sheet(page).getByRole('button', { name: 'Reprendre' })).toBeVisible();
});

test('Due reviews remain visible on Aujourd’hui in a read-only factory', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: false, projects: ['web'], orders: [], study: learningStudy(now) });
    },
  });

  const due = page.locator('[data-part=day]').getByRole('region', { name: 'Améliorations à suivre' });
  await expect(due).toBeVisible();
  await expect(due.getByRole('listitem')).toHaveText(['Préserver les cas limites (i0-1)']);
  await expect(due.locator('code')).toHaveText('fleet order study');
});

test('Legacy stored factory tabs migrate or drop cleanly on reload without an empty window', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([
        { id: 'order:csv', order: 'csv', name: 'Exporter en CSV', page: { to: 'factory' } },
        { id: 'factory', name: 'Usine', page: { to: 'factory' } },
        { id: 'order:gone', order: 'gone', name: 'Ordre disparu', page: { to: 'order' } },
      ]),
    );
  });

  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web'],
        orders: [order('csv', 'building', now, { title: 'Exporter en CSV' })],
      });
    },
  });

  // The broken factory-only tab was dropped; the legacy order tab migrated cleanly.
  const tabs = places(page).locator('[data-part=tab-name]');
  await expect(tabs).toHaveText(['Aujourd’hui', 'Exporter en CSV', 'Ordre disparu']);

  await places(page).locator('[data-tab="order:csv"]').click();
  await expect(title(page)).toHaveText('Exporter en CSV');

  // An order that cannot be read shows Ordre introuvable, never an empty window.
  await places(page).locator('[data-tab="order:gone"]').click();
  await expect(page.getByRole('article', { name: 'Ordre introuvable' })).toBeVisible();
  await expect(page.getByRole('heading', { level: 1, name: 'Ordre disparu' })).toBeVisible();
});

test.describe('Phone navigation without Usine', () => {
  test.use(small);

  test('Android Back returns through Order -> Project -> Aujourd’hui and hides Autres vues', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(page, (b) => {
      b.needsYou.questions = { items: [], more: 0 };
    }, true, true, {
      now,
      prepare: ({ factory }) => {
        Object.assign(factory, {
          enabled: true,
          acts: true,
          projects: ['web'],
          orders: [order('clavier', 'building', now, { title: 'Navigation au clavier' })],
        });
      },
    });

    await expect(otherViews(page)).toHaveCount(0);
    await page.locator('[data-part=day-projects] [data-project-link=web]').tap();
    await expect(projectPage(page)).toBeVisible();
    await lineOf(page, 'clavier').tap();
    await expect(title(page)).toHaveText('Navigation au clavier');

    await goBack(page);
    await expect(projectPage(page)).toBeVisible();
    await goBack(page);
    await expect(page.locator('[data-part=day]')).toBeVisible();
    await expect(today(page)).toHaveAttribute('aria-current', 'page');
  });
});
