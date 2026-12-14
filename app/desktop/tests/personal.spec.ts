import { test, expect } from '@playwright/test';
import { open } from './rig';
import type { Reading } from '../src/desktop';
import { personal, personalPage } from './personal';

test(
  'Read GitHub details without linked proofs and show the limits of each section',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, personal, true);
    await page.keyboard.press('p');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    await expect(page.getByText('Les droits suivent le rôle.')).toBeVisible();
    await page.getByRole('button', { name: 'CI', exact: true }).click();
    await expect(page.getByText('Contrôles partiels')).toBeVisible();
    await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
    await expect(page.getByText('Faut-il aussi masquer le raccourci ?')).toBeVisible();
    await expect(page.getByText(/menu.tsx.*42.*Résolu.*Obsolète/)).toBeVisible();
    await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
    await page.getByRole('button', { name: 'Lire les fichiers' }).click();
    await page.getByText('icon.png · Modifié').click();
    await expect(page.getByText('Extrait indisponible')).toBeVisible();
    await page.getByRole('button', { name: 'Démo', exact: true }).click();
    await page.getByRole('button', { name: 'Chercher une démo' }).click();
    await expect(page.getByText(/Aucune démo confirmée/)).toBeVisible();
    expect(rig.chat.turns).toHaveLength(0);
  },
);

test('A later head drops even a delayed private PR reply', { tag: '@flow' }, async ({ page }) => {
  let head = 'a'.repeat(40);
  const rig = await open(
    page,
    (b: Reading) => {
      personal(b);
      b.prs!.groups![0].items[0].head = head;
    },
    true,
  );
  const hold = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await expect.poll(hold.calls).toBe(1);
  const old = rig.chat.handle({ personal: { repo: 'atelier/portail', number: 42, head, epoch: 'test' } });
  head = 'b'.repeat(40);
  await rig.refresh();
  hold.release(old);
  await expect(page.getByText('Révision ' + head)).toBeVisible();
  await expect(page.getByText('Les droits suivent le rôle.')).toHaveCount(0);
});

test(
  'A failed reread dates the previous detail and pauses additional reads',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, personal, true);
    await page.keyboard.press('p');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
    const held = rig.holdRequest('personal');
    await page.getByRole('button', { name: 'Actualiser le détail' }).click();
    await expect.poll(held.calls).toBe(1);
    held.release('timeout');
    await expect(page.getByText(/Lecture GitHub incomplète/)).toBeVisible();
    await expect(page.getByText(/GitHub lu le/)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeDisabled();
    await page.getByRole('button', { name: 'Actualiser le détail' }).click();
    await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeEnabled();
  },
);

test(
  'A palette destination opens the matching PR even if the first row is another PR',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, personal, true);
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox').fill('Navigation mobile');
    await page.getByRole('option', { name: /Navigation mobile/ }).click();
    await expect(
      page.getByRole('region', { name: 'Détail GitHub' }).getByRole('heading', { name: 'Navigation mobile' }),
    ).toBeVisible({ timeout: 1500 });
  },
);

test(
  'After a push an old correction stays available for reading only',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.desktop.proofs = true;
      },
      true,
      true,
    );
    await page.keyboard.press('p');
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Adapter le menu');
    await dialog.getByText('Plus tard').click();
    rig.chat.proofs.push();
    await dialog.getByText('Recharger le résultat').click();
    await dialog.getByText(/Brouillon de correction de la révision/).click({ timeout: 1500 });
    await expect(dialog.getByText('Adapter le menu')).toBeVisible();
    await dialog.getByText('Demander une correction').click();
    await expect(dialog.getByLabel('Ce qui doit changer')).toHaveValue('');
    await expect(dialog.getByText('Envoyer à l’agent')).toBeDisabled();
  },
);

test('A snapshot push freezes an open correction until reread', { tag: '@flow' }, async ({ page }) => {
  let head = 'a'.repeat(40);
  const rig = await open(
    page,
    (b) => {
      personal(b);
      b.desktop.proofs = true;
      b.prs!.groups![0].items[0].head = head;
    },
    true,
    true,
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
  await dialog.getByText('Demander une correction').click();
  const draft = dialog.getByLabel('Ce qui doit changer');
  await draft.fill('Adapter le menu');
  const send = dialog.getByText('Envoyer à l’agent');
  await expect(send).toBeEnabled();
  rig.chat.proofs.push();
  head = 'c'.repeat(40);
  await expect(send).toBeDisabled({ timeout: 8000 });
  await expect(draft).toHaveValue('Adapter le menu');
  await expect(dialog.getByText(/consultation seule/)).toBeVisible();
});

test('The first PR stays selected when a poll reorders the list', { tag: '@flow' }, async ({ page }) => {
  let changed = false;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      const rows = b.prs!.groups![0].items;
      if (changed) rows.unshift({ ...rows[0], number: 999, title: 'Autre demande' });
    },
    true,
  );
  await page.keyboard.press('p');
  const detail = page.getByRole('region', { name: 'Détail GitHub' });
  await expect(detail.getByText('Les droits suivent le rôle.')).toBeVisible();
  changed = true;
  await rig.refresh();
  await expect(page.getByRole('button', { name: /Autre demande/ })).toBeVisible();
  await expect(detail.getByRole('heading', { name: /Affiner les droits/ })).toBeVisible({ timeout: 1500 });
});

test('Two file pages and a demo stay bound to the displayed revision', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true);
  const head = 'a'.repeat(40);
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  const request = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await expect.poll(request.calls).toBe(1);
  const first = personalPage({ head }, Date.now());
  if (!('detail' in first)) throw new Error('Missing PR fixture');
  request.release({ ...first, detail: { ...first.detail, changed: 21 } });
  await button('Fichiers').click();
  for (const n of [1, 2]) {
    const read = rig.holdRequest('personal');
    await button(n === 1 ? 'Lire les fichiers' : 'Fichiers suivants').click();
    await expect.poll(read.calls).toBe(1);
    const files = Array.from({ length: n === 1 ? 20 : 1 }, (_, i) => ({
      path: 'file-' + n + '-' + i,
      status: 'modified',
      partial: true,
      patch: '+ exemple',
    }));
    read.release({ ...personalPage({ head, files: n }, Date.now()), files });
    await expect(page.getByText('Fichiers · ' + (n === 1 ? 20 : 21) + ' sur 21')).toBeVisible();
  }
  await page.getByText('file-2-0 · Modifié').click();
  await expect(page.getByText('Extrait tronqué').last()).toBeVisible();
  await expect(button('Fichiers suivants')).toHaveCount(0);
  await button('Démo').click();
  const demo = rig.holdRequest('personal');
  await button('Chercher une démo').click();
  await expect.poll(demo.calls).toBe(1);
  demo.release({ ...personalPage({ head, demo: true }, Date.now()), demo: 'https://demo.example.test/42' });
  await expect(button('Copier le lien de la démo')).toBeVisible();
});
