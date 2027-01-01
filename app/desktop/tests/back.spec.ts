import { expect, test, type Page } from '@playwright/test';
import { afternoon, day, every, name, portal, search, subjects } from './beside';
import { order } from './factory';
import { entries } from './queue';
import { confirm, find, here, invitation, menu, open, result, seedMessages, visit } from './rig';
import { goBack, pocket, small } from './phone';

test.use({ ...small, timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
/** Fleet goes back to the day, its home. Nothing of the app is left in the history there: the phone leaves it. */
async function leaves(page: Page, from: 'Fleet' | 'Aujourd’hui' = 'Fleet') {
  await expect(here(page)).toHaveText(new RegExp(`^${from}`));
  if (from === 'Fleet') await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await expect(async () => expect(await page.evaluate(() => history.state?.entries ?? 0)).toBe(0)).toPass();
  await page.goBack();
  expect(page.url()).toBe('about:blank');
}

test('the back button closes what is open, the last one first, then leaves the app', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 3, now, 'p');
      queue.proposals = {
        p0: {
          ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', args: { number: 42 }, summary: 'Répondre' },
          ...{ preconditions: [], status: 'pending', createdAt: new Date(now - 60_000).toISOString() },
          expiresAt: new Date(now + 3_600_000).toISOString(),
        },
      };
    },
  });
  await menu(page);
  await goBack(page);
  await expect(page.getByRole('menu')).toHaveCount(0);

  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await list.locator('[data-reference]').first().tap();
  await list.getByRole('radio', { name: /Refuser/ }).check();
  await list.getByRole('combobox', { name: 'Raison' }).selectOption('unneeded');
  await list.getByRole('button', { name: 'Refuser…' }).tap();
  const question = page.getByRole('alertdialog');
  await expect(question).toContainText('Inutile');
  await goBack(page);
  await expect(question).toHaveCount(0);
  await expect(list.getByRole('region', { name: 'Proposition' })).toBeVisible();
  await goBack(page);
  await expect(list.getByRole('region', { name: 'Proposition' })).toHaveCount(0);
  await expect(list.locator('[data-reference]')).toHaveCount(3);
  await goBack(page);
  await expect(list).toHaveCount(0);
  await leaves(page, 'Aujourd’hui');
});

test('the back button goes back from page to page, and leaves the app from its home', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await day(page, afternoon());
  await every(page);
  await subjects(page).getByRole('listitem').getByRole('button').first().tap();
  await expect(name(page)).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveCount(0);
  await expect(subjects(page)).toBeVisible();
  await goBack(page);
  await expect(subjects(page)).toBeHidden();

  // A finger goes through the day between two views, a key does not.
  await page.keyboard.press('p');
  await expect(here(page)).toHaveText(/Mes PR/);
  await page.keyboard.press('r');
  await expect(here(page)).toHaveText(/Reviews/);
  await goBack(page);
  await expect(here(page)).toHaveText(/Mes PR/);
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('a page opened from another space goes back to it', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await day(page, afternoon());
  await visit(page, 'Reviews');
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(name(page)).toHaveCount(0);
  await expect(here(page)).toHaveText(/Reviews/);
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('the back button goes back in a result before it closes it', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const { dialog, panel, send } = await invitation(page);
  const message = panel.getByLabel('Message de review');
  await goBack(page);
  await expect(send).toHaveCount(0);
  await expect(message).toHaveValue('Peux-tu vérifier les droits ?');
  await goBack(page);
  await expect(message).toHaveCount(0);
  const field = dialog.getByRole('textbox', { name: 'Ce qui doit changer' });
  await dialog.getByText('Demander une correction').tap();
  await field.fill('Garde le filtre');
  await goBack(page);
  await expect(field).toHaveCount(0);
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  await dialog.getByText('Demander une correction').tap();
  await expect(field).toHaveValue('Garde le filtre');
  await goBack(page);
  await goBack(page);
  await expect(dialog).toHaveCount(0);
  await expect(here(page)).toHaveText(/Mes PR/);
});

test('the back button waits for a lost publication before it closes the result', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const { dialog, peer } = await result(page);
  peer.flags.rejectedPatch = true;
  await dialog.getByText('Préparer la section Vérifications').tap();
  await dialog.getByRole('button', { name: 'Publier sur la PR' }).click();
  await dialog.getByRole('button', { name: 'Vérifier la publication' }).tap();
  const lost = dialog.getByRole('heading', { name: 'Publication non retrouvée' });
  await expect(lost).toBeVisible();
  await goBack(page);
  await expect(lost).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Vérifier la publication' })).toBeVisible();
  await goBack(page);
  await expect(dialog).toHaveCount(0);
});

test('the back button goes back from a new order to the orders, with what was typed', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) =>
      void Object.assign(factory, { enabled: true, acts: true, orders: [order('export', 'reviewing', now, { title: 'Exporter' })] }),
  });
  await visit(page, 'Usine');
  const form = page.getByRole('form', { name: 'Nouveau travail' });
  const writes = page.getByRole('region', { name: 'Usine', exact: true }).getByRole('button', { name: 'Nouveau travail' });
  await writes.tap();
  await form.getByLabel('Demande').fill('Réparer la redirection');
  await goBack(page);
  await expect(form).toHaveCount(0);
  await expect(page.getByRole('list', { name: 'Ordres' })).toBeVisible();
  await writes.tap();
  await expect(form.getByLabel('Demande')).toHaveValue('Réparer la redirection');
  await goBack(page);
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('the back button closes the lists of the field, and keeps its text', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, false, { prepare: (chat) => seedMessages(chat, 2) });
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  for (let i = 0; i < 2; i++) {
    await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).tap();
    await expect(page.getByRole('option').first()).toBeVisible();
    await goBack(page);
    await expect(page.getByRole('option')).toHaveCount(0);
  }
  await field.tap();
  await page.keyboard.type('/');
  await expect(page.getByRole('option').first()).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('option')).toHaveCount(0);
  await expect(field).toHaveValue('/');
  await leaves(page);
});

test('what closes by its own button leaves nothing to go back to', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await open(page, undefined, true, true);
  await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).tap();
  await page.getByRole('option').first().tap();
  await expect(page.getByRole('option')).toHaveCount(0);
  await visit(page, 'Aujourd’hui');
  await page.getByRole('button', { name: 'Chercher' }).tap();
  await page.getByRole('dialog').getByRole('button', { name: 'Fermer' }).tap();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await (await menu(page)).getByRole('menuitem', { name: 'Oublier cet ordinateur' }).tap();
  await confirm(page, 'Annuler');
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await leaves(page, 'Aujourd’hui');
});

test('a link to an order keeps the way back from an agent and from another order, while the bar leads to the day', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const dark = order('dark', 'building', now, { title: 'Thème sombre', threadId: 't-dark' });
  const exporter = order('export', 'building', now, { title: 'Exporter', threadId: 't-export' });
  await day(page, {
    today: true,
    asks: [],
    subjects: [
      { ...search, said: 'Regarde `dark` avant de fusionner.' },
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
    ],
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [dark, exporter] });
    },
  });

  // From an agent page -> link to an order -> Back returns to the agent -> Back returns to the day.
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // From an order -> link to another order -> Back returns to the first order -> Back returns to the day.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.getByRole('button', { name: 'Échange', exact: true }).tap();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // Opening from the bar while on another order still leads to the day at once.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.locator('nav [data-tab=others]').tap();
  await page.getByRole('dialog', { name: 'Travaux ouverts' }).getByRole('button', { name: /^Thème sombre/ }).tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});

test('order and agent links never pile up trail entries, drop closed tabs, survive new work and agent detours, and keep search origin', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  const dark = order('dark', 'building', now, { title: 'Thème sombre', threadId: 't-dark' });
  const exporter = order('export', 'building', now, { title: 'Exporter', threadId: 't-export' });
  await day(page, {
    today: true,
    asks: [],
    subjects: [
      { ...search, said: 'Regarde `dark` avant de fusionner.' },
      { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
      { ...portal, id: 't-dark', agent: 'Zora', slug: 'dark', state: 'working', said: 'Voir `t2` et `export`.' },
    ],
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, projects: ['portail'], orders: [dark, exporter] });
    },
  });

  // H2: agent <-> order round trips never accumulate duplicate Chief entries.
  await find(page, 'Nora');
  await expect(name(page)).toHaveText('Nora');
  for (let i = 0; i < 3; i++) {
    await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
    await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
    if (i === 2) break;
    const talk = page.getByRole('button', { name: 'Échange', exact: true });
    if (await talk.isVisible()) await talk.tap();
    await page.getByRole('link', { name: /Nora|t2/ }).first().tap();
    await expect(name(page)).toHaveText('Nora');
  }
  await expect.poll(() => page.evaluate(() => history.state?.entries ?? 0)).toBeLessThanOrEqual(3);
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // M1a: X -> link Y -> Nouveau travail -> Back leaves no dead press.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await page.getByRole('button', { name: 'Échange', exact: true }).tap();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await page.locator('nav [data-part=new-work]').tap();
  await expect(page.getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
  await goBack(page);
  await expect(page.getByRole('list', { name: 'Ordres' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  const openTalk = async () => {
    const talk = page.getByRole('button', { name: 'Échange', exact: true });
    if (await talk.isVisible()) await talk.tap();
  };

  // M1b: X -> link Y -> agent -> close agent keeps X on the next Back.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await openTalk();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await openTalk();
  await page.getByRole('link', { name: /Nora|t2/ }).first().tap();
  await expect(name(page)).toHaveText('Nora');
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await goBack(page);
  await expect(page.getByRole('heading', { level: 1, name: 'Exporter' })).toBeVisible();
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // M2: closing X from the bar drops X from the trail so Back does not reopen a closed order.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await openTalk();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await page.locator('nav [data-tab=others]').tap();
  await page.getByRole('dialog', { name: 'Travaux ouverts' }).getByRole('button', { name: /Fermer l’onglet Exporter/ }).tap();
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(here(page)).toHaveText(/^Aujourd’hui/);

  // L5: opening an in-hand order via search from another order returns to that order on Back.
  await page.locator('[data-work]').filter({ hasText: 'Exporter' }).getByRole('button').first().tap();
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await find(page, 'Thème sombre');
  await expect(page.locator('nav [data-lit]')).toContainText('Thème sombre');
  await goBack(page);
  await expect(page.locator('nav [data-lit]')).toContainText('Exporter');
  await goBack(page);
  await leaves(page, 'Aujourd’hui');
});
