import { expect, test, type Page } from '@playwright/test';
import { filled, journal, open, talk } from './rig';

const prefix = 'fleet:dialogue:local:demo:';
const pr = 'atelier/portail#42:';
const head = '1eea25e893388db5b4cb999009c2860dbabca7f9:';
const correction = { action: 'correct', slot: 'correct', check: {}, request: 'Revoir la couleur' };
const review = { text: 'Merci de relire.', route: '', edit: 'e1' };
// What erasing must leave alone: receipts, known requests, another source, another instance.
const kept: Record<string, string> = {
  [prefix + 'review:' + pr + 'pending']: JSON.stringify({ operation: 'lost', edit: 'e0' }),
  [prefix + 'review:atelier/portail#7:pending']: JSON.stringify({ operation: 'seven', edit: 'e7' }),
  [prefix + 'proof:' + pr + 'op:pending']: 'reçu',
  [prefix + 'review:' + pr + 'known']: JSON.stringify({ repo: 'atelier/portail', number: 42 }),
  'fleet:dialogue:macbook-work:demo:global:draft': 'Autre poste',
  'fleet:dialogue:local:demo2:global:draft': 'Autre instance',
};
const seeded: Record<string, string> = {
  [prefix + 'proof:' + pr + head + 'correct:draft']: JSON.stringify(correction),
  [prefix + 'review:' + pr + 'draft']: JSON.stringify(review),
};

const stored = (page: Page) => page.evaluate(() => ({ ...localStorage }) as Record<string, string>);

test(
  'T12 · erasing drafts is announced, then limited to this source and instance',
  { tag: '@flow' },
  async ({ page }) => {
    test.setTimeout(60000);
    await page.addInitScript(
      (items) => {
        if (sessionStorage.getItem('seeded')) return;
        sessionStorage.setItem('seeded', 'yes');
        for (const [key, value] of Object.entries(items)) localStorage.setItem(key, value);
      },
      { ...kept, ...seeded },
    );
    const { chat } = await open(page, undefined, true, true);
    const dialog = page.getByRole('dialog', { name: 'Décision' });
    const answer = page.locator('[data-part=priority] [data-action=decide]');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    const composer = talk(page).getByRole('textbox', { name: 'Message à Fleet' });

    // A full disk keeps this answer in memory only.
    await page.evaluate(() => {
      const save = Storage.prototype.setItem;
      Storage.prototype.setItem = function (key, value) {
        if (key.includes(':decision:')) throw new DOMException('full', 'QuotaExceededError');
        save.call(this, key, value);
      };
    });
    await answer.click();
    await dialog.getByRole('radio', { name: /Griser/ }).check();
    await dialog.getByText('Plus tard').click();

    const erase = page.getByRole('button', { name: /Effacer les brouillons de ce poste/ });
    const ask = page.getByRole('alertdialog', { name: 'Effacer les brouillons ?' });
    await page.keyboard.press('2');
    await page.getByText('Historique des missions').click();
    await erase.click();
    await ask.getByRole('button', { name: 'Annuler' }).click();
    await page.keyboard.press('1');
    await answer.click();
    await expect(dialog.getByRole('radio', { name: /Griser/ })).toBeChecked();
    await dialog.getByText('Plus tard').click();

    await page.keyboard.press('2');
    await composer.fill('À finir');
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByText('Partir d’une idée').click();
    await box.getByLabel('Titre').fill('Exporter');
    await box.getByText('Toutes les missions').click();
    const ref = box.getByLabel('Lien ou identifiant Linear');
    await ref.fill('ENG-42');
    await box.getByText('Retrouver le ticket').click();
    await box.getByText('Autoriser la prise en charge Linear').click();
    await box.getByText('Préparer le plan').click();
    await box.getByText('Modifier', { exact: true }).click();
    const feedback = box.getByLabel('Changements demandés');
    await feedback.fill('Garder le menu');

    const before = await stored(page);
    expect(
      Object.keys(before)
        .filter((key) => key.endsWith(':draft'))
        .sort(),
    ).toEqual([
      'fleet:dialogue:local:demo2:global:draft',
      prefix + 'global:draft',
      prefix + 'mission:idea:draft',
      prefix + 'proof:' + pr + head + 'correct:draft',
      prefix + 'review:' + pr + 'draft',
      'fleet:dialogue:macbook-work:demo:global:draft',
    ]);

    const calls = journal(chat);
    await page.getByText('Historique des missions').click();
    for (const cancel of [
      () => ask.getByRole('button', { name: 'Annuler' }).click(),
      () => page.keyboard.press('Escape'),
    ]) {
      await erase.click();
      for (const part of [
        'Ce poste',
        'messages à Fleet',
        'réponses aux décisions',
        'idée de mission Linear',
        'vérifications et corrections de PR',
        'messages de demande de review',
        'panneau Missions',
        'envois à vérifier',
      ])
        await expect(ask).toContainText(part);
      expect(await filled(page)).toEqual([]);
      await expect(ask.getByRole('button', { name: 'Annuler' })).toBeFocused();
      // Escape closes the confirmation, never the space behind it.
      await cancel();
      await expect(ask).toHaveCount(0);
      await expect(erase).toBeFocused();
      await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Avec Fleet');
      expect(await stored(page)).toEqual(before);
    }
    await expect(composer).toHaveValue('À finir');
    await expect(feedback).toHaveValue('Garder le menu');
    await box.getByText('Toutes les missions').click();
    await expect(ref).toHaveValue('ENG-42');
    await erase.click();
    await ask.getByRole('button', { name: 'Effacer les brouillons' }).click();
    await expect(ask).toHaveCount(0);
    await expect(composer).toHaveValue('');
    expect(await stored(page)).toEqual(kept);
    expect(
      calls.filter((q) => !('read' in q || 'conversation' in q || 'ticket' in q || 'decision' in q)),
    ).toEqual([]);
    await box.getByText('Confier ou retrouver une mission').click();
    await expect(ref).toHaveValue('');
    await box.getByRole('button', { name: /^ENG-42/ }).click();
    await box.getByText('Modifier', { exact: true }).click();
    await expect(feedback).toHaveValue('');
    await page.getByRole('button', { name: 'Fil', exact: true }).click();
    for (const reload of [false, true]) {
      if (reload) await page.reload();
      const desk = page.locator('[data-part=inline-decision]');
      await expect(desk.getByRole('radio')).toHaveCount(2);
      await expect(desk.getByRole('radio', { checked: true })).toHaveCount(0);
      await answer.click();
      await expect(dialog.getByText(/1\/3/)).toBeVisible();
      await expect(dialog.getByRole('radio', { checked: true })).toHaveCount(0);
      if (!reload) await dialog.getByText('Plus tard').click();
    }
    await dialog.getByText('Plus tard').click();
    await page.keyboard.press('2');
    await expect(composer).toBeEditable();
    await expect(composer).toHaveValue('');
    expect(await stored(page)).toEqual({ ...kept, [prefix + 'decision:group:draft']: expect.any(String) });
    // An uncertain send can still be checked.
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Mes PR' }).click();
    await page.getByText('Affiner les droits').click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    await page.getByRole('button', { name: 'Retrouver ma demande de review' }).click();
    await expect(page.getByRole('dialog').getByText(/Aucun reçu pour le moment/)).toBeVisible();
  },
);
