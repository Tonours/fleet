import { expect, test, type Page } from '@playwright/test';
import { journal, open } from './rig';

const panel = (page: Page) => page.getByRole('region', { name: 'Missions Linear' });

async function mission(page: Page, approve = true) {
  const rig = await open(page, undefined, true, true);
  await page.keyboard.press('2');
  const box = panel(page);
  await box.getByText('Confier ou retrouver une mission').click();
  await box.getByLabel('Lien ou identifiant Linear').fill('ENG-42');
  await page.keyboard.press('Enter');
  await box.getByText('Autoriser la prise en charge Linear').click();
  await box.getByText('Préparer le plan').click();
  await expect(box.getByText('Valider le plan · version 1')).toBeVisible();
  if (approve) await box.getByText('Valider le plan · version 1').click();
  return { rig, box };
}

test('an approved plan folds under the work it started', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const { box } = await mission(page, false);
  // Before approval the plan is what must be read, so it stays open.
  await expect(box.getByRole('heading', { name: /Plan · version 1 À valider/ })).toBeVisible();
  await expect(box.getByText('Dossiers utilise le même composant.')).toBeVisible();
  await box.getByText('Valider le plan · version 1').click();

  const plan = box.locator('[data-part=plan]');
  await expect(plan.locator('> summary')).toHaveText('Plan validé · version 1');
  await expect(box.getByText('Dossiers utilise le même composant.')).toBeHidden();
  const top = async (text: string) => (await box.getByText(text, { exact: true }).boundingBox())!.y;
  const folded = (await plan.boundingBox())!.y;
  expect(await top('Activité des agents')).toBeLessThan(folded);
  expect(await top('PR liées')).toBeLessThan(folded);
  await plan.locator('> summary').click();
  await expect(box.getByText('Dossiers utilise le même composant.')).toBeVisible();
  await expect(box.getByRole('heading', { name: 'Activité des agents' })).toHaveCount(1);
});

test('links are copied and states are in French', { tag: '@component' }, async ({ page }) => {
  await page.addInitScript(() => {
    const copied: string[] = [];
    Object.assign(window, { copied });
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async (text: string) => void copied.push(text) },
    });
  });
  const { box } = await mission(page);
  const pull = box.locator('[data-part=pull]');
  await expect(pull).toContainText('#42 · Ouverte');
  await expect(box.getByText('OPEN')).toHaveCount(0);
  await pull.getByRole('button', { name: 'Copier le lien' }).click();
  await expect(pull.getByText('Copié')).toBeVisible();
  await box.getByRole('button', { name: 'Copier le lien' }).first().click();
  expect(await page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual([
    'https://github.com/atelier/portail/pull/42',
    'https://linear.app/demo/issue/ENG-42',
  ]);
});

test('the title of an idea is whole and shown once', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, undefined, true, true);
  await page.keyboard.press('2');
  const box = panel(page);
  await box.getByText('Confier ou retrouver une mission').click();
  await box.getByText('Partir d’une idée').click();
  const sentence =
    'Les personnes sans droit d’export ne voient plus le bouton dans les contacts ce qui les déroute';
  await box.getByLabel('Problème').fill(sentence + '. La suite reste dans le problème.');
  await page.keyboard.press('Tab');
  await expect(box.getByLabel('Titre')).toHaveValue(sentence);
  // Past the limit of Linear the suggestion stops between two words.
  await box.getByLabel('Titre').fill('');
  await box.getByLabel('Problème').fill('déroutée '.repeat(60));
  await page.keyboard.press('Tab');
  const long = await box.getByLabel('Titre').inputValue();
  expect(new TextEncoder().encode(long).length).toBeLessThanOrEqual(240);
  expect(long).toMatch(/^(déroutée ?)+$/);
  await box.getByLabel('Titre').fill('Un titre entier');
  await box.getByLabel('Critères de réussite').fill('Critère');
  await box.getByLabel('Périmètre').fill('Contacts');
  await box.getByText('Relire le ticket').click();
  await expect(box.getByText('Un titre entier')).toHaveCount(1);
  await box.getByText('Créer le ticket').click();
  await expect(box.getByText('Création incertaine')).toBeVisible();
  await expect(box.getByText('Un titre entier')).toHaveCount(1);
  expect(chat.planning.flags.creates).toBe(1);
});

test('T24 · abandoning a mission asks first', { tag: '@flow' }, async ({ page }) => {
  const { rig, box } = await mission(page);
  await expect(box.getByText('Activité des agents')).toBeVisible();
  const calls = journal(rig.chat);
  const plans = () => calls.filter((q) => q.plan).map((q) => q.plan!.action);
  const trigger = box.getByRole('button', { name: 'Abandonner' });
  const dialog = page.getByRole('alertdialog', { name: 'Abandonner « ENG-42 » ?' });
  for (const leave of ['Annuler', 'Escape']) {
    await trigger.click();
    await expect(dialog).toContainText('Cet abandon est définitif.');
    await expect(dialog).toContainText('Les agents en cours seront arrêtés');
    if (leave === 'Escape') await page.keyboard.press(leave);
    else await dialog.getByRole('button', { name: leave }).click();
    await expect(dialog).toHaveCount(0);
    await expect(trigger).toBeFocused();
    expect(plans()).toEqual([]);
  }
  await trigger.click();
  // The question stays open while the source is lost, but it cannot be confirmed.
  rig.state.offline = true;
  await expect(dialog.getByText('Confirmer l’abandon')).toBeDisabled({ timeout: 15000 });
  rig.state.offline = false;
  await expect(dialog.getByText('Confirmer l’abandon')).toBeEnabled({ timeout: 15000 });
  await dialog.getByText('Confirmer l’abandon').dblclick();
  await expect(box.getByText('Mission abandonnée.')).toBeVisible();
  expect(plans()).toEqual(['abandon']);
});

test('T23 · a Linear link offers an import and waits for the click', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  const imports = () => calls.filter((q) => q.ticket?.action === 'import');
  await page.keyboard.press('2');
  const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
  const offer = page.locator('[data-part=import]');
  const draft = 'Peux-tu lire https://linear.app/demo/issue/ENG-42/exporter ?';

  for (const text of ['A-0', 'https://example.com/demo/issue/ENG-42', 'Bonjour']) {
    await composer.fill(text);
    await expect(offer).toHaveCount(0);
  }
  // Pasting or typing never imports by itself, and the message can be sent as it is.
  await composer.fill('');
  await composer.evaluate((el, text) => {
    el.focus();
    document.execCommand('insertText', false, text);
  }, draft);
  await expect(offer).toContainText('Importer ENG-42');
  await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
  await page.waitForTimeout(500);
  expect(imports()).toHaveLength(0);

  await offer.getByRole('button', { name: 'Importer ENG-42' }).dblclick();
  await expect(panel(page).getByRole('heading', { name: /ENG-42/ })).toBeVisible();
  await expect(panel(page).getByRole('button', { name: 'Fermer les missions' })).toBeFocused();
  expect(imports().map((q) => q.ticket!.id)).toEqual(['ENG-42']);
  expect(calls.filter((q) => q.message)).toEqual([]);
  await expect(composer).toHaveValue(draft);

  // The normal sending still carries the whole text.
  await composer.focus();
  await page.keyboard.press('Control+Enter');
  await expect(page.locator('[data-part=message]')).toContainText(draft);
  await expect(composer).toHaveValue('');
  expect(imports()).toHaveLength(1);
});

test('T23 · an operation to check goes before an import', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await page.keyboard.press('2');
  const box = panel(page);
  await box.getByText('Confier ou retrouver une mission').click();
  const held = rig.holdRequest('ticket');
  await box.getByLabel('Lien ou identifiant Linear').fill('ENG-7');
  await page.keyboard.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  held.release('timeout');
  await expect(box.getByText('Opération à vérifier')).toBeVisible();
  await box.getByText('Fermer les missions').click();
  const calls = journal(rig.chat);
  const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
  await composer.fill('ENG-42');
  await page.getByRole('button', { name: 'Importer ENG-42' }).click();
  await expect(box.getByText('Opération à vérifier')).toBeVisible();
  await expect(box.getByLabel('Lien ou identifiant Linear')).toHaveValue('ENG-42');
  await expect(composer).toHaveValue('ENG-42');
  expect(calls.filter((q) => q.ticket?.operation)).toEqual([]);
});

test('T23 · nothing is offered without the capability', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  await page.keyboard.press('2');
  await page.getByRole('textbox', { name: 'Message à Fleet' }).fill('ENG-42');
  await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeEnabled();
  await expect(page.locator('[data-part=import]')).toHaveCount(0);
});
