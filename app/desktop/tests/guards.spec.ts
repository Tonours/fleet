import { test, expect, type Page } from '@playwright/test';
import {
  confirm,
  attention,
  faint,
  filled,
  invitation,
  journal,
  open,
  result,
  talk,
  tour,
  unmarked,
} from './rig';

// Rules that hold on every surface.

const sizes = [
  [360, 640],
  [420, 640],
  [900, 720],
  [1440, 900],
];

async function centred(page: Page) {
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width, height });
    const box = (await page.getByRole('dialog').boundingBox())!;
    expect(Math.abs(box.x + box.width / 2 - width / 2), width + ' px').toBeLessThan(1.5);
    expect(Math.abs(box.y + box.height / 2 - height / 2), width + ' px').toBeLessThan(1.5);
  }
  await page.setViewportSize({ width: 900, height: 720 });
}

test('T1 · every dialog stays centred', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  for (const key of ['?', 'Control+k']) {
    await page.keyboard.press(key);
    await centred(page);
    await page.keyboard.press('Escape');
  }
  await page.locator('[data-action=decide]').click();
  await expect(page.getByRole('dialog').getByText(/1\/3/)).toBeVisible();
  await centred(page);
  await page.keyboard.press('Escape');
  await page.keyboard.press('p');
  await page.getByText('Affiner les droits').click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await expect(page.getByText('Exporter un contact sans permission')).toBeVisible();
  await centred(page);
});

test('T2 · the read button keeps its word on one line', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await open(page, undefined, true, true);
  const lines = await page.getByRole('button', { name: 'Lu', exact: true }).evaluate((button) => {
    const range = document.createRange();
    range.selectNodeContents(button);
    return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
  });
  expect(lines).toBe(1);
});

test('T3 · one filled action at most, always the expected one', { tag: '@flow' }, async ({ page }) => {
  test.setTimeout(60000);
  await tour(page, async (name, main) => {
    expect.soft(await filled(page), name).toEqual(main ? [main] : []);
  });
});

test('T3 · talking or retrying leads when there is nothing to answer', { tag: '@flow' }, async ({ page }) => {
  const { state, refresh } = await open(page, undefined, true);
  expect(await filled(page)).toEqual(['En parler']);
  state.offline = true;
  await refresh();
  expect(await filled(page)).toEqual(['En parler']);
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();
  expect(await filled(page)).toEqual(['Réessayer']);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T4 · fields and secondary actions show a 3:1 outline, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => expect.soft(await faint(page), name).toEqual([]));
    },
  );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T9 · focus is neutral and orange marks a pending choice, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        // A first key press puts the page in keyboard mode, so scripted focus shows its outline.
        await page.keyboard.press('Tab');
        expect.soft(await unmarked(page), name).toEqual([]);
        const orange = await attention(page);
        expect
          .soft(
            orange.filter((text) => !text.startsWith('À décider') && text !== 'pastille'),
            name,
          )
          .toEqual([]);
        if (name === 'Fil') expect(orange.length).toBeGreaterThan(0);
      });
    },
  );

test.describe('T5 · three forms submit on purpose', { tag: '@flow' }, () => {
  test('watch activation', async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    const calls = journal(chat);
    const sent = () => calls.filter((q) => q.watch).length;
    await page.keyboard.press('2');
    await talk(page).getByRole('button', { name: 'MCP', exact: true }).click();
    await page.getByText('Suivre cette mission').click();
    await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).check();
    await page.getByRole('button', { name: 'Activer le suivi' }).click();
    expect(sent()).toBe(0);
    await page.getByLabel('Échéance locale').fill('2036-08-26T14:10');
    await page.getByLabel('Source de l’échéance').fill('Ticket MCP-75');
    await page.getByLabel('Action utile en cas de blocage').fill('Choisir le grisé');
    await page.keyboard.press('Enter');
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    expect(sent()).toBe(1);
    await page.getByRole('button', { name: 'Arrêter le suivi' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Arrêter le suivi' }).click();
    await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).uncheck();
    await page.getByRole('button', { name: 'Activer le suivi' }).click();
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    expect(calls.filter((q) => q.watch?.change.kind === 'start')).toHaveLength(2);
  });

  test('message', async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    await page.keyboard.press('2');
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    const turns = page.locator('[data-part=message]');
    await composer.fill('Premier');
    await page.keyboard.press('Enter');
    await expect(composer).toHaveValue('Premier\n');
    await composer.evaluate((el) =>
      el.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, isComposing: true, bubbles: true }),
      ),
    );
    expect(chat.state.dispatches).toBe(0);
    await page.keyboard.press('Control+Enter');
    await expect(turns).toHaveCount(1);
    await composer.fill('Deuxième');
    await page.keyboard.press('Meta+Enter');
    await expect(turns).toHaveCount(2);
    await composer.fill('Troisième');
    await page.getByRole('button', { name: 'Envoyer' }).dblclick();
    await expect(turns).toHaveCount(3);
    expect(chat.state.dispatches).toBe(3);
  });

  test('Linear import', async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    const calls = journal(chat);
    const imports = () => calls.filter((q) => q.ticket?.action === 'import').length;
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    const field = box.getByLabel('Lien ou identifiant Linear');
    await box.getByText('Confier ou retrouver une mission').click();
    await expect(box.getByText('Lecture en cours…')).toHaveCount(0);
    await field.press('Enter');
    await box.getByText('Partir d’une idée').click();
    await expect(box.getByLabel('Équipe et projet')).toBeVisible();
    expect(imports()).toBe(0);
    await box.getByText('Toutes les missions').click();
    await field.fill('ENG-42');
    await box.getByRole('button', { name: 'Retrouver le ticket' }).click();
    await expect(box.getByRole('heading', { name: /ENG-42/ })).toBeVisible();
    expect(imports()).toBe(1);
    await box.getByText('Toutes les missions').click();
    await expect(box.getByRole('button', { name: 'Retrouver le ticket' })).toBeEnabled();
    await field.press('Enter');
    await expect(box.getByRole('heading', { name: /ENG-42/ })).toBeVisible();
    expect(imports()).toBe(2);
  });
});

test('T7 · drafts keep their storage keys', { tag: '@flow' }, async ({ page }) => {
  const { dialog } = await result(page);
  const keys = () =>
    page.evaluate(() =>
      Object.keys(localStorage)
        .filter((key) => key.endsWith(':draft'))
        .sort(),
    );
  await dialog.getByText('Compléter', { exact: true }).click();
  await dialog.getByLabel('Comportement observé').fill('Test mobile');
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Demander une correction').click();
  await dialog.getByLabel('Ce qui doit changer').fill('Revoir la couleur');
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Message de review').fill('Merci de relire.');
  await page.keyboard.press('Escape');
  await page.keyboard.press('2');
  await page.getByRole('textbox', { name: 'Message à Fleet' }).fill('À finir');
  await page.getByText('Confier ou retrouver une mission').click();
  await page.getByText('Partir d’une idée').click();
  await page.getByLabel('Titre').fill('Exporter');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Fil', exact: true }).click();
  await page.locator('[data-action=decide]').click();
  await expect(page.getByRole('dialog').getByText(/1\/3/)).toBeVisible();
  const prefix = 'fleet:dialogue:local:demo:';
  const head = prefix + 'proof:atelier/portail#42:1eea25e893388db5b4cb999009c2860dbabca7f9:';
  expect(await keys()).toEqual([
    prefix + 'decision:group:draft',
    prefix + 'global:draft',
    prefix + 'mission:idea:draft',
    head + 'correct:draft',
    head + 'scenario:mobile:draft',
    prefix + 'review:atelier/portail#42:draft',
  ]);
});

test('T7 · an unconfirmed request keeps its receipt key', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, peer } = await invitation(page);
  peer.sending.lost = true;
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.getByRole('status')).toContainText('Réponse perdue');
  expect(
    await page.evaluate(() => Object.keys(localStorage).filter((key) => key.endsWith(':pending'))),
  ).toEqual(['fleet:dialogue:local:demo:review:atelier/portail#42:pending']);
});

test('T6 · two clicks in one frame confirm a review once', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, peer, chat } = await invitation(page);
  const calls = journal(chat);
  await send.click();
  const yes = page.getByRole('alertdialog').getByRole('button', { name: 'Envoyer la demande' });
  await yes.evaluate((button: HTMLElement) => {
    button.click();
    button.click();
  });
  await expect(panel).toContainText('Message livré dans Slack');
  expect(calls.filter((q) => q.review?.action === 'confirm')).toHaveLength(1);
  expect(peer.sending.posts).toBe(1);
});

test('T6 · a settled review leaves the receipt of another view', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, holdRequest } = await invitation(page);
  const held = holdRequest('review');
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect.poll(held.waiting).toBe(true);
  const key = 'fleet:dialogue:local:demo:review:atelier/portail#42:pending';
  const newer = JSON.stringify({ operation: 'newer', edit: 'next' });
  await page.evaluate(([k, v]) => localStorage.setItem(k, v), [key, newer]);
  held.release({ state: 'refused' });
  await expect(panel.getByRole('status')).toContainText('refusé');
  expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe(newer);
});
