import { expect, test, type Page } from '@playwright/test';
import type { Member, Reading } from '../src/desktop';
import type { FullOrder, Improvement } from '../src/factory';
import { halts, order, plain } from './factory';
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
  await expect(projectPage(page).getByRole('button', { name: 'Aujourd’hui' }), 'its place along the top leads there').toHaveCount(0);
  await expect(projectPage(page).getByRole('button', { name: 'Usine' })).toHaveCount(0);

  // Opening an order from the project shows the project name in the back button, never Usine.
  await lineOf(page, 'clavier').click();
  await expect(title(page)).toHaveText('Navigation au clavier');
  await expect(sheet(page).locator('[data-part=up]')).toHaveText('web');
  await expect(sheet(page).getByRole('button', { name: 'Usine' })).toHaveCount(0);
  await expect(sheet(page).locator('[data-part=meta]').getByText('web', { exact: true }), 'its project is named once').toHaveCount(1);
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

const gone = halts('/opt/fleet/bin/fleet is gone');
const putAside: Partial<FullOrder> = { who: 'nobody', hold: null, held: undefined, suspended: 'Plus tard.', acts: ['resume'] };
/** The page of an outage that holds two works. */
async function outageOfTwo(page: Page) {
  const [csv, json] = [{ title: 'Exporter en CSV' }, { title: 'Importer du JSON' }];
  const { chat, refresh } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true, acts: true, follows: true, projects: ['web'],
        orders: [order('csv', 'building', now, { ...csv, ...gone }), order('json', 'building', now, { ...json, ...gone })],
      });
    },
  });
  await page.locator('[data-part=lead]').getByRole('button', { name: 'Voir ce qui bloque' }).click();
  const outage = page.locator('[data-part=outage]');
  const heading = outage.getByRole('heading', { level: 1 });
  await expect(heading).toHaveText('La commande de Fleet ne se lance plus');
  return {
    outage,
    heading,
    async become(first: Partial<FullOrder>, second: Partial<FullOrder>) {
      chat.factory.orders = [order('csv', 'building', now, { ...csv, ...first }), order('json', 'building', now, { ...json, ...second })];
      await refresh();
    },
  };
}

test('The page of an outage never says that the command is back when nothing that it held goes on', { tag: '@flow' }, async ({ page }) => {
  const { outage, heading, become } = await outageOfTwo(page);
  await become(putAside, { who: 'owner', hold: 'PR fermée', held: { kind: 'closed' } });
  await expect(heading).toHaveText('La commande de Fleet');
  await expect(outage).toContainText('Plus aucun travail ne l’attend.');
  await expect(here(page)).not.toContainText('Revenue');
});

test('The page of an outage says that the command is back once a first work goes on, even if the last was put aside', { tag: '@flow' }, async ({ page }) => {
  const { heading, become } = await outageOfTwo(page);
  await become({}, gone);
  await expect(heading).toHaveText('La commande de Fleet ne se lance plus');
  await become({}, putAside);
  await expect(heading).toHaveText('La commande de Fleet répond de nouveau');
});

test('Escape leads back to the project from its finished works and from Nouveau travail', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [order('menu', 'delivered', now, { title: 'Garder le menu ouvert' })] });
    },
  });
  await toProject(page, 'web');
  await projectPage(page).getByRole('button', { name: 'Tous les travaux finis' }).click();
  await expect(page.locator('[data-part=finished]')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(projectPage(page)).toBeVisible();

  await page.keyboard.press('n');
  const create = page.locator('[data-part=new-work-page]');
  await expect(create).toBeVisible();
  await create.getByRole('heading', { level: 1 }).press('Escape');
  await expect(projectPage(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=day]')).toBeVisible();
});

test('A launched order that is still read keeps the Chief beside it after a look at a project', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [] });
    },
  });
  await page.keyboard.press('n');
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  await form.getByRole('textbox', { name: 'Demande' }).fill('Corriger le filtre, sur web');
  const held = holdRequest('orders');
  await form.locator('[type=submit]').click();
  const starting = page.locator('[data-part=starting-order]');
  await expect(starting).toBeVisible();
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('web');
  await search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /web/ }).click();
  await expect(projectPage(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(starting).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toBeVisible();
  held.pass();
  await expect(title(page)).toHaveText('Corriger le filtre, sur web');
});

test('The sheet of an order says that Fleet is paused', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.paused = true;
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [order('csv', 'building', now, { title: 'Exporter en CSV' })] });
    },
  });
  await toProject(page, 'web');
  await lineOf(page, 'csv').click();
  await expect(title(page)).toHaveText('Exporter en CSV');
  await expect(page.locator('[data-part=stopped]:visible')).toHaveText('Fleet est en pause, rien ne part.');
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

  const openNewWorkOnPhone = async (page: Page) => {
    await pocket(page, { phone_sign: () => null } as never);
    const rig = await open(page, (b) => {
      b.needsYou.questions = { items: [], more: 0 };
    }, true, true, {
      now,
      prepare: ({ factory }) => {
        Object.assign(factory, {
          enabled: true,
          acts: true,
          expects: true,
          follows: true,
          projects: ['web', 'api'],
          orders: [order('csv', 'building', now, { title: 'Exporter les factures en CSV', project: 'api' })],
        });
      },
    });
    await page.getByRole('button', { name: 'Nouveau travail' }).tap();
    const form = page.getByRole('form', { name: 'Nouveau travail' });
    await form.getByRole('textbox', { name: 'Demande' }).fill('Ajouter une page de contact, sur web');
    return { rig, form };
  };

  test('A launch RPC ending while writing in Échange keeps Échange open', { tag: '@flow' }, async ({ page }) => {
    const { rig, form } = await openNewWorkOnPhone(page);
    const heldOrder = rig.holdRequest('order');
    await form.locator('[type=submit]').tap();
    await expect.poll(heldOrder.waiting).toBe(true);
    await page.locator('[data-part=open-exchange]').tap();
    const box = page.getByRole('textbox', { name: /Message/ });
    await box.fill('Je t’écris pendant le lancement');
    await box.focus();
    heldOrder.pass();
    await expect(page.locator('[data-tab="order:ajouter-une-page-de-contact"]')).toBeVisible();
    await expect(page.locator('[data-part=close-exchange]')).toBeVisible();
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('Je t’écris pendant le lancement');
  });

  test('A launched order reading while writing in Échange keeps Échange open', { tag: '@flow' }, async ({ page }) => {
    const { rig, form } = await openNewWorkOnPhone(page);
    const heldList = rig.holdRequest('orders');
    await form.locator('[type=submit]').tap();
    await expect(page.locator('[data-part=starting-order]')).toBeVisible();
    await page.locator('[data-part=open-exchange]').tap();
    const box = page.getByRole('textbox', { name: /Message/ });
    await box.fill('Je t’écris pendant la lecture');
    await box.focus();
    heldList.pass();
    await expect(page.locator('[data-part=starting-order]')).toHaveCount(0);
    await expect(page.locator('[data-part=close-exchange]')).toBeVisible();
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('Je t’écris pendant la lecture');
  });

  test('Android Back from a close order opened from Nouveau travail returns to the request', { tag: '@flow' }, async ({ page }) => {
    await pocket(page, { phone_sign: () => null } as never);
    await open(page, (b) => {
      b.needsYou.questions = { items: [], more: 0 };
    }, true, true, {
      now,
      prepare: ({ factory }) => {
        Object.assign(factory, {
          enabled: true,
          acts: true,
          expects: true,
          projects: ['web', 'api'],
          orders: [order('csv', 'building', now, { title: 'Exporter les factures en CSV', project: 'api' })],
        });
      },
    });
    await page.getByRole('button', { name: 'Nouveau travail' }).tap();
    const form = page.getByRole('form', { name: 'Nouveau travail' });
    const ask = form.getByRole('textbox', { name: 'Demande' });
    await ask.fill('Exporter les factures en CSV avec les totaux, sur api');
    await form.locator('[data-part=sends]').getByRole('button', { name: /Exporter les factures/ }).tap();
    await expect(title(page)).toHaveText('Exporter les factures en CSV');
    await goBack(page);
    await expect(ask).toBeVisible();
    await expect(ask).toHaveValue('Exporter les factures en CSV avec les totaux, sur api');
  });
});

test('A visited project keeps edited brief, follow-up finding, in-flight launch, and open folds across navigation', { tag: '@flow' }, async ({ page }) => {
  const study = learningStudy(now);
  study.improvements[3] = {
    ...study.improvements[3],
    learning: { ...study.improvements[3].learning!, stage: 'observing', activatedAt: now - 86_400_000 },
  };
  const { holdRequest } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        follows: true,
        learning: true,
        projects: ['web', 'api'],
        study,
        orders: [order('menu', 'delivered', now, { title: 'Garder le menu ouvert' })],
      });
    },
  });

  await toProject(page, 'web');
  const propsRegion = projectPage(page).getByRole('region', { name: 'Propositions' });
  await propsRegion.getByRole('button', { name: 'Modifier la demande' }).first().click();
  const briefBox = propsRegion.getByRole('textbox').first();
  await briefBox.fill('Ma longue demande réécrite');

  // Open a fold and write a follow-up finding under Déjà décidées.
  const decided = projectPage(page).getByRole('region', { name: 'Déjà décidées' }).locator('details').first();
  await decided.locator('summary').first().click();
  await expect(decided).toHaveAttribute('open', '');
  await decided.getByRole('button', { name: 'Dresser le bilan' }).click();
  const findingBox = decided.getByLabel('Ton constat');
  await findingBox.fill('Les tests tiennent sur les trois derniers ordres');

  // Visit Aujourd’hui and return to web: edited brief, follow-up finding, and open fold stay intact.
  await visit(page, 'Aujourd’hui');
  await toProject(page, 'web');
  await expect(briefBox).toHaveValue('Ma longue demande réécrite');
  await expect(decided).toHaveAttribute('open', '');
  await expect(findingBox).toHaveValue('Les tests tiennent sur les trois derniers ordres');

  // Visit an order sheet and return with ‹ web: edited brief, follow-up finding, and open fold stay intact.
  await lineOf(page, 'menu').click();
  await expect(title(page)).toHaveText('Garder le menu ouvert');
  await sheet(page).locator('[data-part=up]').click();
  await expect(briefBox).toHaveValue('Ma longue demande réécrite');
  await expect(decided).toHaveAttribute('open', '');
  await expect(findingBox).toHaveValue('Les tests tiennent sur les trois derniers ordres');

  // An in-flight improvement launch stays pending across navigation and never sends a second order call.
  const held = holdRequest('order');
  const launch = propsRegion.getByRole('button', { name: /Lancer sur web|Lancement/ }).first();
  await launch.click();
  await expect.poll(held.waiting).toBe(true);
  await visit(page, 'Aujourd’hui');
  await toProject(page, 'web');
  await expect(launch).toBeDisabled();
  await launch.click({ force: true });
  expect(held.calls()).toBe(1);
});

test('What is written on a project stays while the daemon restarts and after every project was read', { tag: '@flow' }, async ({ page }) => {
  const names = ['web', 'api', 'docs', 'mobile', 'infra', 'site', 'outils', 'data'];
  const { chat, refresh } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, learning: true, projects: names, study: learningStudy(now), orders: [] });
    },
  });
  await toProject(page, 'web');
  const proposals = projectPage(page).getByRole('region', { name: 'Propositions' });
  await proposals.getByRole('button', { name: 'Modifier la demande' }).first().click();
  const brief = proposals.getByRole('textbox').first();
  await brief.fill('Ma longue demande réécrite');

  chat.queue.daemon = { pid: 5151, startedAt: '2026-12-15T09:59:00.000Z' };
  await refresh();
  await expect(brief).toHaveValue('Ma longue demande réécrite');

  for (const name of names.slice(1)) await toProject(page, name);
  await toProject(page, 'web');
  await expect(brief).toHaveValue('Ma longue demande réécrite');
});

for (const saved of [true, false])
  test(`Steps saved while their owner reads something else say what became of them (saved=${saved})`, { tag: '@flow' }, async ({ page }) => {
    const { holdRequest } = await open(page, (b) => {
      b.needsYou.questions = { items: [], more: 0 };
    }, true, true, {
      now,
      prepare: ({ factory }) => {
        Object.assign(factory, { enabled: true, acts: true, projects: ['web', 'api'], orders: [] });
      },
    });
    await toProject(page, 'web');
    const project = projectPage(page);
    await project.getByLabel('Changer · Arrêt').click();
    await page.getByRole('menuitemradio').first().click();
    await project.getByRole('button', { name: 'Revoir le changement' }).click();
    const held = holdRequest('line', true);
    await project.getByRole('button', { name: 'Enregistrer 1 changement' }).click();
    await expect.poll(held.waiting).toBe(true);

    await visit(page, 'Aujourd’hui');
    await toProject(page, 'web');
    await expect(project.locator('[data-part=sends]').getByRole('button').first()).toBeDisabled();
    await expect(project.getByRole('form', { name: 'Changements' })).toBeVisible();
    await expect(project.getByLabel('Changer · Arrêt')).toHaveCount(0);

    await visit(page, 'Aujourd’hui');
    if (saved) held.pass();
    else held.release('timeout');
    await toProject(page, 'web');
    await expect(project.getByText(saved ? /^Enregistré\./ : /^Pas enregistré/)).toBeVisible();
    await expect(project.getByText(/^T’appelle après un essai/)).toBeVisible();
  });

/** The page of a project, whose stop rule was changed and is compared. */
async function changedSteps(page: Page) {
  const rig = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [] });
    },
  });
  const project = await toProject(page, 'web');
  await project.getByLabel('Changer · Arrêt').click();
  await page.getByRole('menuitemradio').first().click();
  await project.getByRole('button', { name: 'Revoir le changement' }).click();
  return { ...rig, project, save: project.getByRole('button', { name: 'Enregistrer 1 changement' }) };
}

test('Steps read before a save and told after it never take its place', { tag: '@flow' }, async ({ page }) => {
  const { chat, project, save } = await changedSteps(page);
  const old = chat.factory.line({ project: 'web' });
  const { handle } = chat;
  const waits: ((reply: unknown) => void)[] = [];
  const asked: Parameters<typeof handle>[0][] = [];
  chat.handle = (q) => (q.line ? (new Promise((done) => (asked.push(q), waits.push(done))) as never) : handle(q));
  await save.click();
  await expect.poll(() => waits.length).toBe(1);
  await visit(page, 'Aujourd’hui');
  await toProject(page, 'web');
  await expect.poll(() => waits.length).toBe(2);
  waits[0](handle(asked[0]));
  await expect(project.getByText(/^Enregistré\./)).toBeVisible();
  const told = page.evaluate(() => new Promise<void>((done) => setTimeout(done, 300)));
  waits[1](old);
  await told;
  await expect(project.getByText(/^T’appelle après un essai/)).toBeVisible();
});

test('A save that failed says so no more once its steps are there', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest, project, save } = await changedSteps(page);
  const held = holdRequest('line', true);
  await save.click();
  await expect.poll(held.waiting).toBe(true);
  held.release('timeout');
  await expect(project.getByText(/^Pas enregistré/)).toBeVisible();
  chat.factory.lines.web = { revision: 'r2', workflow: { ...plain, wakes: 1 } };
  await visit(page, 'Aujourd’hui');
  await toProject(page, 'web');
  await expect(project.getByText(/^T’appelle après un essai/)).toBeVisible();
  await expect(project.locator('[data-part=sends] button')).toHaveCount(0);
  await expect(project.getByText(/^Pas enregistré/)).toHaveCount(0);
});

test('Steps that changed with a daemon that starts again are read, and no longer said to be saved', { tag: '@flow' }, async ({ page }) => {
  const { chat, refresh, project, save } = await changedSteps(page);
  await save.click();
  await expect(project.getByText(/^Enregistré\./)).toBeVisible();
  chat.queue.daemon = { pid: chat.queue.daemon!.pid, startedAt: '2026-12-15T09:59:00.000Z' };
  chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, keep: ['secrets'] } };
  await refresh();
  await expect(project.getByText('secrets')).toBeVisible();
  await expect(project.getByText(/^Enregistré\./)).toHaveCount(0);
});

test('A close order opened from Nouveau travail leads back to the request via button and Escape', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        expects: true,
        projects: ['web', 'api'],
        orders: [order('csv', 'building', now, { title: 'Exporter les factures en CSV', project: 'api' })],
      });
    },
  });

  await page.keyboard.press('n');
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  const ask = form.getByRole('textbox', { name: 'Demande' });
  await ask.fill('Exporter les factures en CSV avec les totaux, sur api');
  await form.locator('[data-part=sends]').getByRole('button', { name: /Exporter les factures/ }).click();
  await expect(title(page)).toHaveText('Exporter les factures en CSV');
  await expect(sheet(page).locator('[data-part=up]')).toHaveText('Nouveau travail');

  await page.keyboard.press('Escape');
  await expect(ask).toBeVisible();
  await expect(ask).toHaveValue('Exporter les factures en CSV avec les totaux, sur api');

  // Re-open the close order and return via the ‹ Nouveau travail button too.
  await form.locator('[data-part=sends]').getByRole('button', { name: /Exporter les factures/ }).click();
  await expect(title(page)).toHaveText('Exporter les factures en CSV');
  await sheet(page).locator('[data-part=up]').click();
  await expect(ask).toBeVisible();
});

for (const acts of [true, false])
  test(`With no project at all (acts=${acts}), Aujourd’hui quietly explains how to enable orders`, { tag: '@flow' }, async ({ page }) => {
    await open(page, (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs = { total: 0, read: 0, readAt: new Date(now).toISOString(), groups: [], requests: [] };
    }, true, true, {
      now,
      prepare: ({ factory }) => {
        Object.assign(factory, { enabled: true, acts, projects: [], orders: [] });
      },
    });
    const day = page.locator('[data-part=day]');
    await expect(day).toContainText('orders: true');
    await expect(day).toContainText('fleet order start');
  });

test('With no project at all and a waiting work, Aujourd’hui still quietly shows how to enable orders', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: [], orders: [] });
    },
  });
  const day = page.locator('[data-part=day]');
  await expect(day).toContainText('orders: true');
  await expect(day).toContainText('fleet order start');
});

test('Travaux finis resets its project filter from Aujourd’hui and keeps it when returning with Back', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        orders: [
          order('menu', 'delivered', now, { title: 'Garder le menu ouvert', project: 'web' }),
          order('pdf', 'delivered', now - 60_000, { title: 'Exporter en PDF', project: 'api' }),
        ],
      });
    },
  });

  // Open Travaux finis from web -> pre-filtered to web.
  await toProject(page, 'web');
  await projectPage(page).getByRole('button', { name: 'Tous les travaux finis' }).click();
  const finished = page.locator('[data-part=finished]');
  await expect(finished).toContainText('Garder le menu ouvert');
  await expect(finished).not.toContainText('Exporter en PDF');

  // Open an order from filtered Travaux finis and come back with Back -> keeps web filter.
  await finished.getByRole('button', { name: /Garder le menu ouvert/ }).click();
  await expect(title(page)).toHaveText('Garder le menu ouvert');
  await page.keyboard.press('Escape');
  await expect(finished).toBeVisible();
  await expect(finished.locator('[data-part=project-filter]').getByRole('button', { name: 'web' })).toHaveAttribute('aria-pressed', 'true');
  await expect(finished).not.toContainText('Exporter en PDF');

  // Now open Travaux finis from Aujourd’hui -> resets filter and shows all projects.
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day-links]').getByRole('button', { name: 'Travaux finis' }).click();
  await expect(finished).toContainText('Garder le menu ouvert');
  await expect(finished).toContainText('Exporter en PDF');
});

test('Project focus lands on title on fresh open and restores cleanly on project-to-project Back', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        orders: [order('menu', 'delivered', now, { title: 'Garder le menu ouvert', project: 'web' })],
      });
    },
  });

  // Finding 6: web -> search -> api -> Escape keeps focus inside web (not BODY).
  await toProject(page, 'web');
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('api');
  await search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /api/ }).click();
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('api');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('web');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toBeFocused();

  // Finding 7: visiting an order, going to Aujourd’hui, then reopening web focuses web's title (not old row).
  await lineOf(page, 'menu').click();
  await expect(title(page)).toHaveText('Garder le menu ouvert');
  await visit(page, 'Aujourd’hui');
  await toProject(page, 'web');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toBeFocused();
});

test('Escape pressed as a project has just opened gives the focus to the title of the one before', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, projects: ['web', 'api'], orders: [] }),
  });
  await toProject(page, 'web');
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('api');
  /** In the task where its title takes the focus: a key sent from here would come once the page is drawn whole. */
  await page.evaluate(() =>
    addEventListener('focusin', function early({ target }) {
      if (!(target instanceof HTMLElement && target.matches('[data-part=project] h1'))) return;
      removeEventListener('focusin', early);
      queueMicrotask(() => target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })));
    }),
  );
  await search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /api/ }).click();
  const title = projectPage(page).getByRole('heading', { level: 1 });
  await expect(title).toHaveText('web');
  await expect(title).toBeFocused();
});

test('Trail keeps the project name across agent pages and search hops', { tag: '@flow' }, async ({ page }) => {
  const member: Member = {
    id: 'timp',
    slug: 'improve-web',
    generation: 'gen-1',
    project: 'web',
    state: 'working',
    stage: 'code',
    fact: 'Working',
    base: 'Working',
    note: null,
    session: 'session-1',
    wake: null,
    pane: { agent: 'improve-web', harness: 'claude', state: 'working' },
    activity: { tool: 'Bash', at: new Date(now - 10_000).toISOString(), stalled: false },
    pr: null,
  };
  const study = learningStudy(now);
  study.improvements[0] = { ...study.improvements[0], state: 'started', work: 'timp', learning: { ...study.improvements[0].learning!, workKind: 'thread', stage: 'working' } };
  await open(page, (b: Reading) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.desktop.missions = [{ ...b.desktop.missions[0], ticket: null, members: [member], decisions: [] }];
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        learning: true,
        projects: ['web', 'api'],
        study,
        orders: [order('csv', 'building', now, { title: 'Exporter en CSV', project: 'api' })],
      });
    },
  });

  await toProject(page, 'web');
  const decided = projectPage(page).getByRole('region', { name: 'Déjà décidées' }).locator('details', { hasText: 'Signaler la suppression d’un test' });
  await decided.locator('summary').first().click();
  await decided.getByRole('button', { name: /Voir son agent/ }).click();
  await expect(page.locator('#side-pane')).toBeVisible();

  // From the agent page, jump via search to api, then step back: must return to web, not api.
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('api');
  await search.getByRole('group', { name: 'Projets' }).getByRole('option', { name: /api/ }).click();
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('api');
  await page.keyboard.press('Escape');
  await expect(page.locator('#side-pane')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('web');
});

/** An improvement whose agent is over, its pull request in this group of the overview, or in no reading of it. */
async function improved(page: Page, group?: string) {
  const member: Member = {
    id: 'tarchive',
    slug: 'archive-metadata',
    generation: 'gen-1',
    project: 'etabli',
    state: 'resolved',
    stage: 'code',
    fact: '#31 · Ready to merge',
    base: '#31 · Ready to merge',
    note: null,
    session: 'session-1',
    wake: null,
    pane: { agent: 'archive', harness: 'claude', state: 'idle' },
    activity: null,
    pr: { number: 31, state: 'OPEN', url: 'https://github.com/acme/etabli/pull/31' },
  };
  const improvement: Improvement = {
    id: 'i1-2',
    target: 'etabli',
    title: 'Utiliser le commit seul',
    cause: 'Une cause.',
    request: 'Une demande.',
    proof: 'Une preuve.',
    evidence: [],
    state: 'started',
    work: 'tarchive',
    learning: { ...learningStudy(now).improvements[0].learning!, workKind: 'thread', stage: 'unknown', pr: 31, canVerify: false },
  };
  await open(page, (b: Reading) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.desktop.missions = [{ ...b.desktop.missions[0], ticket: null, members: [member], decisions: [] }];
    b.desktop.agents = [];
    b.prs = group
      ? {
          total: 1,
          read: 1,
          readAt: new Date(now).toISOString(),
          groups: [{ key: group, items: [{ repo: 'acme/etabli', number: 31, title: 'Archive', fact: 'Ready to merge', head: null, updatedAt: null, forYou: false }] }],
          requests: [],
        }
      : null;
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['etabli'],
        orders: [],
        study: {
          every: 10,
          unread: 0,
          last: { status: 'complete', orders: 3, startedAt: now, endedAt: now, reason: null, model: 'gpt-x', partial: null },
          improvements: [improvement],
        },
      });
    },
  });
}

for (const group of ['merge', 'feedback', 'announce', 'blocked', undefined])
  test(`Ended improvement agent with open PR waits for the owner once (group=${group})`, { tag: '@flow' }, async ({ page }) => {
    await improved(page, group);
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 1 pour toi');
    await expect(page.locator('[data-part=lead]')).toContainText('Utiliser le commit seul');
    await page.locator('[data-part=lead] button').first().click();
    const shown = page.locator('[data-part=sheet]');
    await expect(shown).toBeVisible();
    if (!group) await expect(shown.getByRole('link', { name: '#31' })).toBeVisible();
  });

for (const group of ['waiting', 'progress'])
  test(`Ended improvement agent whose PR waits for others goes on without its owner (group=${group})`, { tag: '@flow' }, async ({ page }) => {
    await improved(page, group);
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui rien pour toi');
    await expect(page.locator('[data-part=works]').getByText('Utiliser le commit seul')).toHaveCount(1);
  });

test('The outage page shows how old its reading is when Fleet fails or offline', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const stopped = order('csv', 'building', now, { title: 'Exporter en CSV', ...halts('/opt/fleet/bin/fleet is gone') });
  const { chat, state } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [stopped] });
    },
  });
  await page.locator('[data-part=lead]').getByRole('button', { name: 'Voir ce qui bloque' }).click();
  const outage = page.locator('[data-part=outage]');
  await expect(outage).toBeVisible();

  chat.factory.failure = 'timeout';
  await page.clock.runFor(21_000);
  await expect(outage).toContainText('Les ordres de cette page datent');

  chat.factory.failure = undefined;
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(outage).toContainText('Hors connexion. Les ordres de cette page datent');
});

test('A newly started order offline says it will be read on the next poll', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { state, holdRequest } = await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders: [] });
    },
  });
  await page.keyboard.press('n');
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  await form.getByRole('textbox', { name: 'Demande' }).fill('Corriger le filtre, sur web');
  const held = holdRequest('orders');
  await form.locator('[type=submit]').click();
  await expect(page.locator('[data-part=starting-order]')).toBeVisible();
  state.offline = true;
  await page.clock.runFor(16_000);
  await expect(page.locator('[data-part=starting-order]')).toContainText('sera lu au prochain relevé');
  held.pass();
});

test('Search keeps a suspended order with unsent corrections under Suspendus', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'fleet:dialogue:local:e1:corrections:acme/web#7:draft',
      JSON.stringify({
        items: [{ id: 'c1', n: 1, file: 'src/a.ts', line: { side: 'add', old: null, new: 1, text: '+x' }, near: [], head: 'abc1234' }],
        words: { c1: 'Corriger ceci' },
      }),
    );
  });
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.desktop.feed.cursor.epoch = 'e1';
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web'],
        orders: [
          order('csv', 'building', now, {
            title: 'Exporter en CSV',
            suspended: 'Plus tard',
            pr: { number: 7, url: 'https://github.com/acme/web/pull/7', weakened: [] },
          }),
        ],
      });
    },
  });

  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Exporter');
  await expect(search.getByRole('group', { name: 'Suspendus' }).getByRole('option', { name: /Exporter en CSV/ })).toBeVisible();
  await expect(search.getByRole('group', { name: 'Finis' })).toHaveCount(0);
});

test('Opening an order from search while on a project returns to that project', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    now,
    prepare: ({ factory }) => {
      Object.assign(factory, {
        enabled: true,
        acts: true,
        projects: ['web', 'api'],
        orders: [order('csv', 'building', now, { title: 'Exporter en CSV', project: 'api' })],
      });
    },
  });
  await toProject(page, 'web');
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Exporter');
  await search.getByRole('option', { name: /Exporter en CSV/ }).click();
  await expect(title(page)).toHaveText('Exporter en CSV');
  await expect(sheet(page).locator('[data-part=up]')).toHaveText('web');
  await page.keyboard.press('Escape');
  await expect(projectPage(page).getByRole('heading', { level: 1 })).toHaveText('web');
});
