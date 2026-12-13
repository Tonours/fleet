import { expect, test, type Page } from '@playwright/test';
import { draftChoices, journal, open } from './rig';

const decision = (page: Page) => page.getByRole('dialog', { name: 'Décision' });
const reply = (page: Page) => page.locator('[data-action=decide]');
const storage = (page: Page) => page.evaluate(() => JSON.stringify(Object.entries(localStorage).sort()));

test('T28 · a loaded decision stays editable offline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  const dialog = decision(page);
  await reply(page).click();
  await expect(dialog.getByText(/1\/3/)).toBeVisible();

  rig.state.offline = true;
  await expect(dialog.getByText('Hors connexion · Envoi suspendu')).toBeVisible({ timeout: 8000 });
  await dialog.getByRole('radio', { name: /Griser/ }).check();
  await dialog.getByRole('textbox').fill('Même présentation');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('textbox').fill('Infobulle');
  await dialog.getByRole('button', { name: 'Retour' }).click();
  await expect(dialog.getByRole('textbox')).toHaveValue('Même présentation');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('checkbox', { name: 'Contacts' }).check();
  await dialog.getByText('Relire', { exact: true }).click();
  const send = dialog.getByRole('button', { name: 'Envoyer les 3 réponses' });
  await expect(send).toHaveAttribute('aria-disabled', 'true');
  await send.click({ force: true });
  expect(await storage(page)).toContain('Infobulle');

  rig.state.offline = false;
  await expect(send).toHaveAttribute('aria-disabled', 'false', { timeout: 15000 });
  await expect(dialog.getByText('Infobulle')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toEqual([]);
});

for (const change of ['none', 'replace'] as const)
  test(
    `T28 · a decision opened offline only shows its draft, then ${change}`,
    { tag: '@flow' },
    async ({ page }) => {
      const rig = await open(page, undefined, true, true);
      const calls = journal(rig.chat);
      const dialog = decision(page);
      await draftChoices(page);
      await dialog.getByRole('button', { name: 'Plus tard' }).click();
      rig.state.offline = true;
      await rig.refresh();
      const before = await storage(page);
      const reads = calls.length;

      await reply(page).click();
      await expect(dialog.getByRole('status')).toHaveText(
        'Hors connexion · Les questions seront chargées à la reconnexion',
      );
      const saved = dialog.locator('[data-part=saved]');
      await expect(saved).toContainText('Brouillon enregistré · à vérifier à la reconnexion');
      await expect(saved).toContainText('Même présentation');
      await expect(saved).toContainText('Infobulle');
      await expect(saved).toContainText('Sans réponse');
      await expect(dialog.locator('input, textarea')).toHaveCount(0);
      await expect(dialog.getByText('Envoi suspendu')).toHaveCount(0);
      expect(await storage(page)).toBe(before);
      expect(calls).toHaveLength(reads);

      // The normal reading resumes by itself and keeps the choices.
      rig.chat.decisions.flags.change = change;
      rig.state.offline = false;
      if (change === 'replace') {
        await expect(dialog.getByText(/La décision a changé/)).toBeVisible({ timeout: 15000 });
        await dialog.getByRole('button', { name: 'Ouvrir la version actuelle' }).click();
        await expect(dialog.getByText(/Ancienne saisie · Griser/)).toBeAttached();
      } else {
        await dialog.getByRole('button', { name: 'Retour' }).click();
        await expect(dialog.getByRole('textbox')).toHaveValue('Infobulle');
      }
      expect(calls.filter((q) => q.answer)).toEqual([]);
    },
  );

for (const [name, value] of [
  ['absent', null],
  ['unreadable', '{"detail":{"questions":[{"id":"x"}]}}'],
] as const)
  test(`T28 · an ${name} draft is never written offline`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const dialog = decision(page);
    await reply(page).click();
    await expect(dialog.getByText(/1\/3/)).toBeVisible();
    await dialog.getByRole('button', { name: 'Plus tard' }).click();
    await page.evaluate((text) => {
      for (const key of Object.keys(localStorage))
        if (key.endsWith(':draft')) {
          if (text) localStorage.setItem(key, text);
          else localStorage.removeItem(key);
        }
    }, value);
    rig.state.offline = true;
    await rig.refresh();
    const before = await storage(page);
    await reply(page).click();
    await expect(dialog.getByRole('status')).toContainText('Les questions seront chargées');
    await expect(dialog.locator('[data-part=saved], input, textarea')).toHaveCount(0);
    expect(await storage(page)).toBe(before);
  });

test('T28 · a pending answer is announced offline, not checked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const dialog = decision(page);
  await reply(page).click();
  await expect(dialog.getByText(/1\/3/)).toBeVisible();
  await dialog.getByRole('button', { name: 'Plus tard' }).click();
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((k) => k.endsWith(':draft'))!;
    localStorage.setItem(key.replace(/:draft$/, ':pending'), '1-2-3-4');
  });
  rig.state.offline = true;
  await rig.refresh();
  const calls = journal(rig.chat);
  await reply(page).click();
  await expect(dialog.getByRole('status')).toHaveText('Hors connexion · Envoi à vérifier à la reconnexion');
  await expect(dialog.getByText('Vérification de l’envoi…')).toHaveCount(0);
  expect(calls).toEqual([]);
});
