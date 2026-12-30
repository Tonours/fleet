import { test, expect } from '@playwright/test';
import { about, open, poll, stopped } from './rig';
import type { Reading } from '../src/desktop';
import { personal, personalPage } from './personal';
import { readAt } from './scenario';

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
    await expect(page.getByText(/menu.tsx.*ligne d’origine 42.*Résolu.*Obsolète/)).toBeVisible();
    await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
    await page.getByRole('button', { name: 'Lire les fichiers' }).click();
    await expect(page.getByRole('button', { name: 'Fichiers', exact: true })).toBeFocused();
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
  await expect(page.getByRole('button', { name: 'Copier la révision ' + head })).toBeVisible();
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
    await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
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

test('An unavailable list keeps the dated detail and pauses reads', { tag: '@flow' }, async ({ page }) => {
  let available = true;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      if (!available) b.prs = null;
    },
    true,
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
  available = false;
  await rig.refresh();
  await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeDisabled();
  available = true;
  await rig.refresh();
  await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeEnabled();
});

test(
  'The focused section survives a push without retaining the old detail',
  { tag: '@flow' },
  async ({ page }) => {
    let head = 'a'.repeat(40);
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.prs!.groups![0].items[0].head = head;
      },
      true,
    );
    await page.keyboard.press('p');
    await page.getByRole('button', { name: /Affiner les droits/ }).click();
    const comments = page.getByRole('button', { name: 'Commentaires', exact: true });
    await comments.click();
    const held = rig.holdRequest('personal');
    head = 'b'.repeat(40);
    await poll(page);
    await expect.poll(held.calls).toBe(1);
    await expect(page.getByText('Faut-il aussi masquer le raccourci ?')).toHaveCount(0);
    await expect(comments).toBeFocused();
    held.release(personalPage({ head }, Date.now()));
    await expect(page.getByText('Faut-il aussi masquer le raccourci ?')).toBeVisible();
    await expect(comments).toBeFocused();
  },
);

test('A snapshot during proof reload schedules a fresh reading', { tag: '@flow' }, async ({ page }) => {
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
  const hold = rig.holdRequest('proof');
  await dialog.getByText('Recharger le résultat').click();
  await expect.poll(hold.calls).toBe(1);
  rig.chat.proofs.push();
  head = 'c'.repeat(40);
  await expect(dialog.getByText(/consultation seule/)).toBeVisible({ timeout: 8000 });
  hold.release('timeout');
  await expect(dialog.getByText(/Révision cccccccc/)).toBeVisible();
  await expect(dialog.getByText(/consultation seule/)).toHaveCount(0);
});

test('Pending deployment is distinct from a missing preview', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Démo', exact: true }).click();
  const hold = rig.holdRequest('personal');
  await page.getByRole('button', { name: 'Chercher une démo' }).click();
  await expect.poll(hold.calls).toBe(1);
  hold.release({
    ...personalPage({ head: 'a'.repeat(40), demo: true }, Date.now()),
    availability: 'pending',
  });
  await expect(page.getByText(/Déploiement en cours/)).toBeVisible();
});

test(
  'A removed file control returns focus to the files section on push',
  { tag: '@flow' },
  async ({ page }) => {
    let head = 'a'.repeat(40);
    await open(
      page,
      (b) => {
        personal(b);
        b.prs!.groups![0].items[0].head = head;
      },
      true,
    );
    await page.keyboard.press('p');
    const files = page.getByRole('button', { name: 'Fichiers', exact: true });
    await files.click();
    await page.getByRole('button', { name: 'Lire les fichiers' }).click();
    await expect(page.getByRole('button', { name: 'Fichiers', exact: true })).toBeFocused();
    await page.getByText('icon.png · Modifié').click();
    head = 'b'.repeat(40);
    await poll(page);
    await expect(page.getByRole('button', { name: 'Copier la révision ' + head })).toBeVisible();
    await expect(files).toBeFocused();
  },
);

test('A partial list cannot replace the chosen PR permanently', { tag: '@flow' }, async ({ page }) => {
  let partial = false;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      const rows = b.prs!.groups![0].items;
      if (!partial) rows.push({ ...rows[0], number: 999, title: 'Ma sélection' });
      else b.prs!.total = b.prs!.read + 1;
    },
    true,
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Ma sélection/ }).click();
  const files = page.getByRole('button', { name: 'Fichiers', exact: true });
  await files.click();
  await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
  await page.getByRole('button', { name: 'Lire les fichiers' }).focus();
  partial = true;
  await poll(page);
  await expect(page.getByRole('button', { name: /Ma sélection/ })).toHaveCount(0);
  await expect(page.getByRole('heading', { name: 'Ma sélection' })).toBeVisible();
  await expect(files).toBeFocused();
  await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeDisabled();
  partial = false;
  await rig.refresh();
  await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeEnabled();
  await expect(page.getByRole('heading', { name: 'Ma sélection' })).toBeVisible();
});

test('A base-only change rereads the detail once', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
  const hold = rig.holdRequest('personal');
  await page.getByRole('button', { name: 'Lire les fichiers' }).click();
  await expect.poll(hold.calls).toBe(1);
  hold.release({ version: 1, state: 'changed' });
  const reread = rig.holdRequest('personal');
  await expect.poll(reread.calls).toBe(1);
  await expect(page.getByText(/GitHub lu/)).toHaveCount(0);
  reread.release(personalPage({ head: 'a'.repeat(40) }, readAt));
  const again = rig.holdRequest('personal');
  await expect(page.getByRole('button', { name: 'Lire les fichiers' })).toBeEnabled();
  await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
  expect(again.calls()).toBe(0);
});

test('Files of the commit before never join the next one', { tag: '@flow' }, async ({ page }) => {
  let head = 'a'.repeat(40);
  const rig = await open(
    page,
    (b) => {
      personal(b);
      b.prs!.groups![0].items[0].head = head;
    },
    true,
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Fichiers', exact: true }).click();
  const before = rig.holdRequest('personal');
  await page.getByRole('button', { name: 'Lire les fichiers' }).click();
  await expect.poll(before.calls).toBe(1);
  const late = personalPage({ head, files: 1 }, Date.now());
  const after = rig.holdRequest('personal');
  head = 'b'.repeat(40);
  await rig.refresh();
  await expect.poll(after.calls).toBe(1);
  after.release(personalPage({ head }, Date.now()));
  await expect(page.getByText('Fichiers · 0 sur 1')).toBeVisible();
  before.release(late);
  await rig.refresh();
  await expect(page.getByText('Fichiers · 0 sur 1')).toBeVisible();
  await expect(page.getByText(/icon\.png/)).toHaveCount(0);
});

test('Restoring proofs clears an old GitHub error', { tag: '@flow' }, async ({ page }) => {
  let proofs = true;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      b.desktop.proofs = proofs;
    },
    true,
    true,
  );
  rig.chat.proofs.flags.detail = 'unavailable';
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  const dialog = page.getByRole('dialog');
  const error = dialog.getByText(/Impossible de vérifier cette PR sur GitHub/);
  await expect(error).toBeVisible();
  proofs = false;
  await expect(dialog.getByRole('heading', { name: 'Demande de review' })).toBeVisible({ timeout: 8000 });
  rig.chat.proofs.flags.detail = 'ok';
  proofs = true;
  await expect(dialog.getByText('Demander une correction')).toBeVisible({ timeout: 8000 });
  await expect(error).toHaveCount(0);
});

test(
  'A correction acknowledged across a push stays visible after reload',
  { tag: '@flow' },
  async ({ page }) => {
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
    await dialog.getByLabel('Ce qui doit changer').fill('Corriger le bouton');
    const hold = rig.holdRequest('proof');
    await dialog.getByText('Envoyer à l’agent').click();
    await expect.poll(hold.calls).toBe(1);
    rig.chat.proofs.push();
    head = 'c'.repeat(40);
    await expect(dialog.getByText(/consultation seule/)).toBeVisible({ timeout: 8000 });
    hold.release({ version: 1, state: 'waiting', action: 'correct' });
    await expect(dialog.getByText(/Révision cccccccc/)).toBeVisible();
    await expect(dialog.getByText(/Correction enregistrée/)).toBeVisible();
  },
);

test('A disconnected daemon keeps the dated PR without fresh reads', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true);
  await page.keyboard.press('p');
  await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
  rig.state.offline = true;
  await rig.refresh();
  await expect(page.getByText(/Dernière lecture disponible/)).toBeVisible();
  await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
  await expect(page.getByRole('button', { name: 'Actualiser le détail' })).toBeDisabled();
});

test('A later head cannot restore withdrawn evidence', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let head = 'a'.repeat(40);
  let proofs = true;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      b.desktop.proofs = proofs;
      b.prs!.groups![0].items[0].head = head;
    },
    true,
    true,
  );
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  const dialog = page.getByRole('dialog');
  const tally = dialog.locator('[data-part=tally]');
  await expect(tally).toHaveText('2 réussis · 1 bloqué');
  rig.chat.proofs.flags.detail = 'unlinked';
  await dialog.getByText('Recharger le résultat').click();
  await expect(tally).toHaveText('Bilan inconnu');
  head = 'c'.repeat(40);
  await page.clock.fastForward(5100);
  // The modal makes the background inaccessible, but the listed head still updates.
  await expect(page.locator('[aria-label="Détail GitHub"] button[aria-label="Copier la révision ' + head + '"]')).toHaveCount(1);
  await expect(tally).toHaveText('Bilan inconnu');
  await expect(dialog.getByText(/consultation seule/)).toHaveCount(0);
  rig.chat.proofs.flags.detail = 'unavailable';
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/Impossible de vérifier/)).toBeVisible();
  await expect(tally).toHaveText('Bilan inconnu');
  proofs = false;
  await page.clock.fastForward(5100);
  await expect(dialog.getByText('Recharger le résultat')).toHaveCount(0);
  proofs = true;
  await page.clock.fastForward(5100);
  await expect(dialog.getByText(/Impossible de vérifier/)).toBeVisible();
  await expect(tally).toHaveText('Bilan inconnu');
  rig.chat.proofs.flags.detail = 'ok';
  await dialog.getByText('Recharger le résultat').click();
  await expect(tally).toHaveText('2 réussis · 1 bloqué');
});

for (const [tab, name, extra] of [
  ['Démo', 'Chercher une démo', { demo: true }],
  ['Description', 'Actualiser le détail', {}],
  ['Fichiers', 'Lire les fichiers', { files: 1 }],
] as const) {
  test('Focus after a slow read · ' + name, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, personal, true);
    await page.keyboard.press('p');
    await expect(page.getByText(/GitHub lu à \d\d:\d\d/)).toBeVisible();
    const section = page.getByRole('button', { name: tab, exact: true });
    await section.click();
    const button = page.getByRole('button', { name, exact: true });
    const read = rig.holdRequest('personal');
    await button.focus();
    await page.keyboard.press('Enter');
    await expect.poll(read.calls).toBe(1);
    await page.waitForTimeout(400);
    read.release(personalPage({ head: 'a'.repeat(40), ...extra }, Date.now()));
    await expect(page.getByText('Lecture en cours…')).toHaveCount(0);
    await expect(tab === 'Fichiers' ? section : button).toBeFocused();
  });
}

test('Both partial discussion notices report the excerpt limit', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, personal, true);
  const request = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await expect.poll(request.calls).toBe(1);
  const first = personalPage({ head: 'a'.repeat(40) }, Date.now());
  if (!('detail' in first)) throw new Error('Missing PR fixture');
  const comments = { ...first.detail.comments, partial: true };
  request.release({ ...first, detail: { ...first.detail, comments, partial: true } });
  await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
  await expect(page.getByText(/750 caractères par commentaire/)).toHaveCount(2);
});

for (const event of ['push', 'outage', 'command', 'unlinked command']) {
  test('Evidence withdrawn during ' + event, { tag: '@flow' }, async ({ page }) => {
    let proofs = true;
    const command = event.endsWith('command');
    await page.clock.install();
    let head = 'a'.repeat(40);
    const rig = await open(
      page,
      (b) => {
        personal(b);
        b.desktop.proofs = proofs;
        b.prs!.groups![0].items[0].head = head;
      },
      true,
      true,
    );
    await page.keyboard.press('p');
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    const dialog = page.getByRole('dialog');
    const tally = dialog.locator('[data-part=tally]');
    await expect(tally).toHaveText('2 réussis · 1 bloqué');
    const held = rig.holdRequest('proof');
    await dialog.getByText(command ? 'Préparer la section Vérifications' : 'Recharger le résultat').click();
    await expect.poll(held.calls).toBe(1);
    if (event === 'push') {
      head = 'c'.repeat(40);
      await page.clock.fastForward(5100);
      await expect(dialog.getByText(/consultation seule/)).toBeVisible();
    } else if (event === 'outage') {
      proofs = false;
      await page.clock.fastForward(5100);
      await expect(dialog.getByText('Recharger le résultat')).toHaveCount(0);
    }
    held.release({ version: 1, state: event === 'command' ? 'ambiguous' : 'unlinked' });
    const retry = rig.holdRequest('proof');
    if (event === 'outage') {
      proofs = true;
      await page.clock.fastForward(5100);
    }
    if (command) {
      await expect(dialog.getByText(/Plusieurs missions|aucune mission/)).toBeVisible();
      expect(retry.calls()).toBe(0);
    } else {
      await expect.poll(retry.calls).toBe(1);
      retry.release('timeout');
      await expect(dialog.getByText(/Lecture impossible/)).toBeVisible();
    }
    await expect(tally).toHaveText('Bilan inconnu');
    await expect(dialog.getByText('Préparer la section Vérifications')).toHaveCount(0);
  });
}

test('G4 · a late decision keeps a requested empty conversation and its send status visible', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, personal, true, true, { eligible: false });
  const held = rig.holdRequest('decision');
  await page.reload();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Préparer un brouillon' }).click();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await expect(input).toBeFocused();
  held.release(rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
  await expect(page.getByRole('radio').first()).toBeVisible();
  await expect(stopped(page)).toBeInViewport({ ratio: 1 });
  await expect(input).toBeFocused();
});

test('G4 · a late decision keeps why nothing can be sent in view under a draft being typed', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  const rig = await open(page, personal, true, true, { eligible: false });
  const held = rig.holdRequest('decision');
  await page.reload();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Préparer un brouillon' }).click();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await expect(input).toBeFocused();
  await page.keyboard.type('Vérifie les droits d’export.');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('Préviens-moi');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('quand le correctif est prêt.');
  held.release(rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
  await expect(page.getByRole('radio').first()).toBeAttached();
  await expect(stopped(page)).toBeInViewport({ ratio: 1 });
  await expect(input).toBeFocused();
});

test('G4 · a late decision does not move a reader who scrolled after the jump, then typed', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  const rig = await open(page, personal, true, true, { eligible: false });
  const held = rig.holdRequest('decision');
  await page.reload();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Préparer un brouillon' }).click();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await expect(input).toBeFocused();
  const main = page.getByRole('main');
  const top = () => main.evaluate((el) => el.scrollTop);
  await expect(about(page)).toBeVisible();
  await expect(page.locator('[data-part=return]')).toBeAttached();
  /** Where the jump ends: the field has the focus before these two make room for themselves above it. */
  const jumped = await top();
  await input.hover();
  await page.mouse.wheel(0, -24);
  await expect.poll(top).toBeLessThan(jumped);
  await expect(input).toBeInViewport();
  await page.keyboard.type('Vérifie');
  /** The decision grows above the field: the field keeps its place in the window. */
  const place = (await input.boundingBox())!.y;
  held.release(rig.chat.decisions.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
  await expect(page.getByRole('radio').first()).toBeAttached();
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  expect((await input.boundingBox())!.y).toBeCloseTo(place, 0);
  await expect(input).toBeFocused();
});

test('G4 · a deliberate jump reveals the draft and returns to the comment after reflow', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.clock.install();
  let snapshots = 0;
  const rig = await open(page, board => {
    personal(board);
    snapshots++;
  }, true, true, { eligible: false });
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
  const origin = page.getByRole('button', { name: 'Préparer un brouillon' });
  await origin.press('Enter', { timeout: 2000 });
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await expect(input).toBeFocused();
  await expect(input).toBeEditable();
  await expect(input).toBeInViewport({ ratio: 1 });
  await expect(about(page)).toBeInViewport({ ratio: 1 });
  await expect(stopped(page)).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
  await input.fill('À vérifier');
  const main = page.getByRole('main');
  await main.evaluate(el => el.scrollTop = 0);
  const previous = snapshots;
  await page.clock.fastForward(5100);
  await expect.poll(() => snapshots).toBeGreaterThan(previous);
  await expect(input).toBeFocused();
  expect(await main.evaluate(el => el.scrollTop)).toBe(0);
  await page.setViewportSize({ width: 900, height: 650 });
  await page.getByRole('button', { name: /^Mes PR/ }).click();
  await expect(origin).toBeFocused();
  await expect(origin).toBeInViewport({ ratio: 1 });
  await expect(page.getByText('Faut-il aussi masquer le raccourci ?')).toBeInViewport({ ratio: 1 });
  expect(await main.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  const top = await main.evaluate(el => el.scrollTop);
  await origin.click();
  await expect(input).toHaveValue('À vérifier');
  await expect(input).toBeFocused();
  await page.getByRole('button', { name: /^Mes PR/ }).click();
  expect(Math.abs(await main.evaluate(el => el.scrollTop) - top)).toBeLessThanOrEqual(1);
  expect(rig.chat.state.dispatches).toBe(0);
});

test('G4 · a removed origin never silently opens its neighbour', { tag: '@flow' }, async ({ page }) => {
  let removed = false;
  const rig = await open(page, b => {
    personal(b);
    if (removed) {
      b.prs!.groups![0].items.shift();
      b.prs!.read = b.prs!.total = 2;
    }
  }, true, true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: 'En parler à Fleet' }).click();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill('Conserver cette note');
  removed = true;
  await rig.refresh();
  await page.getByRole('button', { name: /^Mes PR/ }).click();
  await expect(page.getByText(/atelier\/portail #42.*absente/)).toBeInViewport();
  await expect(page.getByRole('region', { name: 'Détail GitHub' })).toHaveCount(0);
  await page.getByRole('button', { name: /Navigation mobile/ }).click();
  await expect(page.getByRole('heading', { name: 'Navigation mobile' })).toBeVisible();
  await page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name: /^Fleet/ }).click();
  await expect(input).toHaveValue('Conserver cette note');
  await expect(about(page)).toContainText('PR #42');
});

test('G4 · reflow keeps the same comment when the inspector no longer fits beside it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, personal, true, true);
  const request = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await expect.poll(request.calls).toBe(1);
  const first = personalPage({ head: 'a'.repeat(40) }, Date.now());
  if (!('detail' in first)) throw new Error('Missing PR fixture');
  const items = Array.from({ length: 20 }, (_, i) => ({
    ...first.detail.comments.items[0],
    text: `Remarque numéro ${i + 1} sur le menu.`,
  }));
  request.release({ ...first, detail: { ...first.detail, comments: { items, partial: false } } });
  await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
  const comment = page.getByRole('article').filter({ hasText: 'Remarque numéro 8 sur le menu.' });
  await comment.evaluate(el => el.scrollIntoView({ block: 'start' }));
  const main = page.getByRole('main');
  await main.evaluate(el => el.scrollTop -= 12);
  const offset = async () => (await comment.boundingBox())!.y - (await main.boundingBox())!.y;
  const before = await offset();
  await page.getByRole('button', { name: 'En parler à Fleet' }).click();
  await page.setViewportSize({ width: 900, height: 650 });
  await page.getByRole('button', { name: /^Mes PR/ }).click();
  await expect(comment).toBeInViewport({ ratio: 1 });
  await expect(comment).toBeFocused();
  expect(Math.abs(await offset() - before)).toBeLessThanOrEqual(1);
});

for (const changed of [false, true]) {
  test(`G4 · a long PR comment keeps its paragraph or explains a changed revision, changed=${changed}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    let updated = false;
    const rig = await open(page, (board) => {
      personal(board);
      if (updated) board.prs!.groups![0].items[0].head = 'b'.repeat(40);
    }, true, true, { eligible: false });
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const first = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in first)) throw new Error('Missing PR fixture');
    const text = Array.from({ length: 44 }, (_, index) => `Remarque ${index + 1}.`).join('\n\n');
    expect(text.length).toBeLessThan(750);
    const item = { ...first.detail.comments.items[0], text, url: 'https://github.com/atelier/portail/pull/42#issuecomment-1' };
    const comments = { items: [item], partial: false };
    request.release({ ...first, detail: { ...first.detail, comments } });
    await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
    const paragraph = page.getByText('Remarque 16.', { exact: true });
    const main = page.getByRole('main');
    await paragraph.evaluate(el => el.scrollIntoView({ block: 'start' }));
    await main.evaluate(el => el.scrollTop -= 16);
    const offset = async () => (await paragraph.boundingBox())!.y - (await main.boundingBox())!.y;
    const original = await offset();
    await expect(paragraph).toBeInViewport({ ratio: 1 });
    await page.getByRole('button', { name: 'Préparer un brouillon' }).click();
    const input = page.getByRole('textbox', { name: 'Message à Fleet' });
    await input.fill('Revoir la remarque 16.');
    if (changed) {
      updated = true;
      await rig.refresh();
    }
    await page.setViewportSize({ width: 900, height: 650 });
    await page.getByRole('button', { name: /^Mes PR/ }).click();
    if (changed) {
      const warning = page.getByText(/La révision a changé.*commentaire/i);
      await expect(warning).toBeInViewport({ ratio: 1, timeout: 1800 });
      await expect(warning).toBeFocused();
      await expect(paragraph).toHaveCount(0);
    } else {
      await expect(paragraph).toBeInViewport({ ratio: 1, timeout: 1800 });
      await expect(paragraph).toBeFocused();
      expect(Math.abs(await offset() - original)).toBeLessThanOrEqual(1);
    }
    await page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name: /^Fleet/ }).click();
    await expect(input).toHaveValue('Revoir la remarque 16.');
    expect(rig.chat.state.dispatches).toBe(0);
  });
}

for (const count of [0, 1]) {
  test(`G8 · partial discussions and ${count} observed checks`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, personal, true);
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const first = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in first)) throw Error('Missing PR fixture');
    const { checks, threads } = first.detail;
    checks.items.length = count;
    request.release({ ...first, detail: { ...first.detail, partial: true,
      threads: [...threads, { ...threads[0], resolved: false }, { ...threads[0], resolved: null }],
    } });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(detail).toContainText('1 commentaire général · 3 fils');
    await expect(detail).toContainText('1 ouvert · 1 résolu · 1 de statut inconnu');
    await expect(detail).toContainText('Discussions partielles');
    await expect(detail.getByText('CI partielle')).toHaveCSS('font-size', '14px');
    await expect(detail.getByText(/Discussions partielles/)).toHaveCSS('font-size', '14px');
    // A date such as 21/12 holds 1/1, so the ratio must stand alone.
    await expect(detail).not.toContainText(/(?<![\d/])1\/1(?![\d/])/);
    await detail.getByRole('button', { name: 'CI', exact: true }).click();
    await expect(detail).toContainText(count ? '1 contrôle reçu' : 'Aucun contrôle reçu');
    await expect(detail).not.toContainText('Bilan réussi');
  });
}

test('G8 · a mission needs one matching GitHub repository and number', { tag: '@flow' }, async ({ page }) => {
  let matches = 0;
  const rig = await open(page, board => {
    personal(board);
    for (const [i, mission] of board.desktop.missions.entries()) {
      const repo = i < matches ? 'Atelier/Portail' : 'other/portail';
      mission.members[0].pr = { number: 42, state: 'open', url: `https://github.com/${repo}/pull/42` };
    }
  }, true);
  await page.keyboard.press('p');
  await expect(page.getByText('Les droits suivent le rôle.')).toBeVisible();
  const linked = page.getByText('Mission liée');
  await expect(linked).toHaveCount(0);
  matches = 1;
  await rig.refresh();
  await expect(linked).toBeVisible();
  matches = 2;
  await rig.refresh();
  await expect(linked).toHaveCount(0);
});

test('The linked mission tells the failure of any agent that holds the pull request', { tag: '@flow' }, async ({ page }) => {
  await open(page, b => {
    personal(b);
    b.desktop.missions = b.desktop.missions.slice(0, 1);
    const [mission] = b.desktop.missions;
    const pr = { number: 42, state: 'open', url: 'https://github.com/atelier/portail/pull/42' };
    const [agent] = mission.members;
    mission.members = [
      { ...agent, id: 'm1', state: 'resolved', stage: 'done', base: 'Finished', pr },
      { ...agent, id: 'm2', state: 'working', stage: 'checks', base: '#42 · Checks failed', pr },
      // Another pull request says nothing of this one.
      { ...agent, id: 'm3', state: 'blocked', stage: 'progress', base: 'Answer question', pr: { ...pr, number: 43, url: pr.url.replace('42', '43') } },
    ];
  }, true);
  await page.keyboard.press('p');
  await expect(page.getByText('Mission liée').locator('..')).toHaveText(/ · CI en échec$/);
});

test('G8 · return from a proof to the same comment after reflow', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, board => {
    personal(board);
    board.desktop.proofs = true;
    board.prs!.groups![0].items[0].head = '1eea25e893388db5b4cb999009c2860dbabca7f9';
  }, true, true);
  const request = rig.holdRequest('personal');
  await page.keyboard.press('p');
  await expect.poll(request.calls).toBe(1);
  const first = personalPage({ head: '1eea25e893388db5b4cb999009c2860dbabca7f9' }, Date.now());
  if (!('detail' in first)) throw Error('Missing PR fixture');
  first.detail.comments.items[0].text = Array.from({ length: 44 }, (_, i) => `Note ${i}.`).join('\n\n');
  request.release(first);
  await page.getByRole('button', { name: 'Commentaires', exact: true }).click();
  const paragraph = page.getByText('Note 16.', { exact: true });
  await paragraph.evaluate(el => el.scrollIntoView({ block: 'start' }));
  await page.getByRole('main').evaluate(el => el.scrollTop -= 16);
  const main = page.getByRole('main');
  const y = async () => (await paragraph.boundingBox())!.y - (await main.boundingBox())!.y;
  const before = await y();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await page.getByText('Navigation sur mobile').waitFor();
  await page.setViewportSize({ width: 900, height: 650 });
  await page.keyboard.press('Escape');
  await expect(paragraph).toBeFocused();
  expect(Math.abs(await y() - before)).toBeLessThanOrEqual(1);
  await rig.refresh();
  await expect(paragraph).toBeInViewport({ ratio: 1 });
  expect(Math.abs(await y() - before)).toBeLessThanOrEqual(1);
});

test('G8 · compact section navigation reveals the sample and its limits', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await open(page, personal, true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  const detail = page.getByRole('region', { name: 'Détail GitHub' });
  await detail.getByRole('button', { name: 'Commentaires', exact: true }).click();
  await expect(detail.getByText('Faut-il aussi masquer le raccourci ?')).toBeInViewport({ ratio: 1 });
  const ci = detail.getByRole('button', { name: 'CI', exact: true });
  await ci.click();
  await expect(ci).toBeFocused();
  await expect(detail.getByText('Contrôles partiels')).toBeInViewport({ ratio: 1 });
  await expect(detail.getByText('Build')).toBeInViewport({ ratio: 1 });
  await expect(detail.getByText('Révision aaaaaaaa')).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole('complementary', { name: 'État de la PR' }).getByText(/Build/)).toBeHidden();
});

for (const width of [900, 1440]) {
  test(`G8 · inspector reaches the checks from a long description at ${width}px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    const rig = await open(page, personal, true);
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in reply)) throw Error('Missing PR fixture');
    reply.detail.body = 'Révision à vérifier.\n\n'.repeat(55);
    reply.detail.checks.items = Array.from({ length: 14 }, (_, i) => ({
      name: 'Contrôle ' + i,
      status: i ? 'SUCCESS' : 'FAILURE',
    }));
    request.release(reply);
    const panel = page.getByRole('region', { name: 'Détail GitHub' });
    const all = page.getByRole('button', { name: 'Tous les contrôles lus' });
    await all.scrollIntoViewIfNeeded();
    await all.focus();
    await page.keyboard.press('Enter');
    const tab = panel.getByRole('button', { name: 'CI', exact: true });
    await expect(tab).toHaveAttribute('aria-pressed', 'true');
    await expect(tab).toBeFocused({ timeout: 1200 });
    await expect(tab).toBeInViewport({ ratio: 1 });
    await expect(panel.getByText('Contrôle 0', { exact: true })).toBeInViewport({ ratio: 1 });
    await expect(panel.getByText('Contrôles partiels')).toBeInViewport({ ratio: 1 });
    expect(request.calls()).toBe(1);
  });
}

test('T1 · mission titles follow the repository even for equal PR numbers', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await open(page, b => {
    personal(b);
    const prs = b.prs!.groups![0].items;
    prs.unshift({ ...prs[0], repo: 'atelier/docs', title: 'Mauvais dépôt' });
    b.desktop.missions = b.desktop.missions.slice(0, 1);
    const mission = b.desktop.missions[0];
    mission.name = 'portail-42-ci';
    mission.members = mission.members.slice(0, 1);
    mission.members[0].pr = { number: 42, state: 'open', url: 'https://github.com/Atelier/Portail/pull/42' };
  }, true);
  await page.keyboard.press('p');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  const linked = page.getByText('Mission liée').locator('..').getByText('Affiner les droits', { exact: true });
  await expect(linked).toHaveAttribute('title', 'Affiner les droits · portail-42-ci');
});

test('A pull request names its mission without its ticket, and whole in the tooltip', { tag: '@flow' }, async ({ page }) => {
  await open(page, b => {
    personal(b);
    b.desktop.missions = b.desktop.missions.slice(0, 1);
    const [mission] = b.desktop.missions;
    mission.name = 'prd-1234-export-csv';
    Object.assign(mission.members[0], { slug: mission.name, pr: { number: 42, state: 'open', url: 'https://github.com/atelier/portail/pull/42' } });
  }, true);
  await page.keyboard.press('p');
  const linked = page.getByText('Mission liée').locator('..');
  await expect(linked).toHaveText(/^Mission liéeExport csv · /);
  await expect(linked.getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-1234');
});

test('T1 continuity · an hour boundary never replaces the inspected PR', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  let elapsed = 0;
  const rig = await open(page, board => {
    personal(board);
    board.at = new Date(now + elapsed).toISOString();
    const pr = board.prs!.groups![0].items[0];
    pr.updatedAt = new Date(now - 59 * 60000).toISOString();
    board.prs!.groups![0].items.push({ ...pr, number: 456, title: 'Une voisine', updatedAt: new Date(now).toISOString() });
  }, true, false, { now });
  await page.keyboard.press('p');
  await page.keyboard.press('h');
  const title = page.getByRole('heading', { name: /Affiner les droits/ });
  await expect(title).toBeVisible();
  elapsed = 65000;
  await rig.refresh();
  await expect(page.getByRole('button', { name: /Affiner les droits/ })).toHaveCount(0);
  await expect(title).toBeVisible();
  await expect(page.getByText('Hors du filtre « Dernière heure »')).toBeVisible();
  await page.keyboard.press('h');
  await expect(title).toBeVisible();
  await expect(page.getByText('Hors du filtre « Dernière heure »')).toHaveCount(0);
});
