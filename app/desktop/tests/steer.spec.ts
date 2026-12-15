import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';
import { syntheticEligibleCapability } from './scenario';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const queue = (page: Page) => page.getByRole('region', { name: 'Messages en file' });

async function setup(page: Page) {
  const rig = await open(page, undefined, true, true);
  seedMessages(rig.chat, 1);
  const first = rig.chat.turns[0];
  Object.assign(first, { state: 'pending', reply: null, finished: null });
  const calls = journal(rig.chat);
  await rig.refresh();
  await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible({ timeout: 2000 });
  const enqueue = async (text: string) => {
    await composer(page).fill(text);
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    await expect(queue(page)).toContainText(text);
  };
  return {
    ...rig,
    enqueue,
    sent: () => calls.flatMap((c) => (c.message ? [c.message] : [])),
    answer() {
      Object.assign(first, { state: 'answered', reply: 'Terminé', finished: Date.now() });
    },
  };
}

test('Steer · WebKit composition confirmation does not enqueue a partial word', { tag: '@flow' }, async ({ page }) => {
  const rig = await setup(page);
  await composer(page).fill('確認');
  await composer(page).dispatchEvent('keydown', { key: 'Enter', keyCode: 229 });
  await expect(composer(page)).toHaveValue('確認');
  await expect(queue(page)).toHaveCount(0);
  expect(rig.sent()).toHaveLength(0);
});

test('Steer · forgetting an unreadable receipt leaves the queue paused @flow', async ({ page }) => {
  const rig = await setup(page);
  await rig.enqueue('Vérifier la CI');
  await page.evaluate(
    (epoch) => localStorage.setItem(`fleet:dialogue:local:${epoch}:global:pending`, ''),
    rig.state.epoch,
  );
  rig.answer();
  await rig.refresh();
  await expect(queue(page)).toContainText('File suspendue');
  await page.getByRole('button', { name: 'Oublier le suivi local' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Oublier le suivi' }).click();
  await rig.refresh();
  await expect(queue(page)).toContainText('Vérifier la CI');
  expect(rig.sent()).toHaveLength(0);
  await queue(page).getByRole('button', { name: 'Reprendre' }).click();
  await expect.poll(() => rig.sent().map((m) => m.message)).toEqual(['Vérifier la CI']);
});

for (const [label, raw] of [
  ['invalid JSON', '{'],
  ['invalid item', JSON.stringify({ after: 'seed', checking: false, items: [{ message: 'Invalide' }] })],
  ['empty value', ''],
]) {
  test(`Steer · a new message can replace an unchanged outbox with ${label} @flow`, async ({ page }) => {
    const rig = await setup(page);
    const key = `fleet:dialogue:local:${rig.state.epoch}:global:outbox`;
    await page.evaluate(([k, value]) => localStorage.setItem(k, value), [key, raw]);
    await page.reload();
    await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
    await expect(queue(page)).toHaveCount(0);
    expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe(raw);
    await rig.enqueue('Message à retirer');
    await queue(page).getByRole('button', { name: 'Retirer le message 1' }).click();
    await expect(queue(page)).toHaveCount(0);
    expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBeNull();
    await rig.enqueue('Nouvelle instruction');
    rig.answer();
    await expect.poll(() => rig.sent().map((m) => m.message)).toEqual(['Nouvelle instruction']);
  });
}

test('Steer · recovery never overwrites an outbox changed since loading @flow', async ({ page }) => {
  const rig = await setup(page);
  const key = `fleet:dialogue:local:${rig.state.epoch}:global:outbox`;
  await rig.enqueue('Déjà en file');
  const newer = await page.evaluate((k) => {
    const value = localStorage.getItem(k)!;
    localStorage.setItem(k, '{');
    return value;
  }, key);
  await page.reload();
  await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
  await page.evaluate(([k, value]) => localStorage.setItem(k, value), [key, newer]);
  await composer(page).fill('À préserver');
  await composer(page).press('Enter');
  await expect(page.getByText('File locale indisponible. Brouillon conservé.')).toBeVisible();
  await expect(composer(page)).toHaveValue('À préserver');
  expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe(newer);
  await page.reload();
  await expect(queue(page)).toContainText('Déjà en file');
  await expect(queue(page)).toContainText('File restaurée en pause');
  await expect(composer(page)).toHaveValue('À préserver');
  expect(rig.sent()).toHaveLength(0);
});

test('Steer · runs in order, cancels and preserves the next draft', { tag: '@flow' }, async ({ page }) => {
  const rig = await setup(page);
  await rig.enqueue('D’abord le rapport');
  await rig.enqueue('À supprimer');
  await rig.enqueue('Puis les tests');
  await queue(page).getByRole('button', { name: 'Retirer le message 2' }).click();
  await expect(queue(page)).not.toContainText('À supprimer');
  await composer(page).fill('Encore en rédaction');
  await composer(page).press('Shift+Enter');
  expect(rig.sent()).toHaveLength(0);
  rig.answer();
  await expect
    .poll(() => rig.sent().map((m) => [m.message, m.previous]))
    .toEqual([
      ['D’abord le rapport', 1],
      ['Puis les tests', 2],
    ]);
  await expect(queue(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('Encore en rédaction\n');
  await expect(composer(page)).toBeFocused();
});

test('Steer · waits for each answer even in another space', { tag: '@flow' }, async ({ page }) => {
  const rig = await setup(page);
  const handle = rig.chat.handle;
  rig.chat.handle = (q) => {
    const result = handle(q);
    if (q.message) Object.assign(rig.chat.turns.at(-1)!, { state: 'pending', reply: null, finished: null });
    return result;
  };
  await rig.enqueue('Étape 1');
  await rig.enqueue('Étape 2');
  await page.getByRole('navigation', { name: 'Espaces' }).getByText('Mes PR').click();
  rig.answer();
  await expect.poll(() => rig.sent().length).toBe(1);
  await page.getByRole('navigation', { name: 'Espaces' }).getByText('Fleet').click();
  await expect(queue(page)).toContainText('Étape 2');
  await expect(queue(page)).not.toContainText('Étape 1');
  Object.assign(rig.chat.turns.at(-1)!, { state: 'answered', reply: 'OK', finished: Date.now() });
  await expect.poll(() => rig.sent().length).toBe(2);
  expect(rig.sent()[1].previous).toBe(2);
});

test(
  'Steer · a lost acknowledgement is reconciled without a second dispatch',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    await rig.enqueue('Envoi unique');
    rig.chat.state.failAck = true;
    rig.answer();
    await expect.poll(() => rig.sent().length).toBe(1);
    await expect(queue(page)).toHaveCount(0);
    await rig.refresh();
    expect(rig.sent()).toHaveLength(1);
  },
);

test(
  'Steer · restores paused after reload and refuses a changed profile',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    await rig.enqueue('Vérifier la CI');
    await page.reload();
    await expect(queue(page)).toContainText('Vérifier la CI');
    rig.answer();
    rig.chat.state.available = false;
    rig.chat.state.messageCapability = { ...syntheticEligibleCapability, available: false };
    await rig.refresh();
    expect(rig.sent()).toHaveLength(0);
    await queue(page).getByRole('button', { name: 'Reprendre' }).click();
    await expect(queue(page)).toContainText(/profil/i);
    expect(rig.sent()).toHaveLength(0);
    await queue(page).getByRole('button', { name: 'Retirer le message 1' }).click();
    await expect(queue(page)).toHaveCount(0);
  },
);

test(
  'Desktop · disables spelling and auto-correction in the composer and search',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, undefined, true, true);
    await expect(composer(page)).toHaveJSProperty('spellcheck', false);
    await expect(composer(page)).toHaveAttribute('autocorrect', 'off');
    await page.keyboard.press('Control+k');
    const search = page.locator('input[type=search]:visible').first();
    await expect(search).toHaveJSProperty('spellcheck', false);
    await expect(search).toHaveAttribute('autocorrect', 'off');
  },
);

test(
  'Steer · pauses on an interrupted turn until the owner continues',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    await rig.enqueue('Après le redémarrage');
    Object.assign(rig.chat.turns[0], { state: 'interrupted', finished: Date.now() });
    await expect(queue(page)).toContainText('Réponse interrompue');
    expect(rig.sent()).toHaveLength(0);
    await queue(page).getByRole('button', { name: 'Reprendre après ce tour' }).click();
    await expect(queue(page)).toHaveCount(0);
    expect(rig.sent()).toHaveLength(1);
  },
);

test(
  'Steer · never sends an unknown operation twice or consumes the next entry',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    await rig.enqueue('Reçu perdu');
    await rig.enqueue('À garder');
    rig.chat.state.drop = true;
    rig.answer();
    await expect(queue(page)).toContainText('Reçu introuvable');
    await queue(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
    await expect(queue(page)).toContainText('Reçu introuvable');
    await expect(queue(page)).toContainText('À garder');
    expect(rig.sent()).toHaveLength(1);
    await queue(page).getByRole('button', { name: 'Quitter la vérification' }).click();
    await expect(queue(page)).toContainText('File en pause');
    rig.chat.state.drop = false;
    await queue(page).getByRole('button', { name: 'Reprendre' }).click();
    await expect(queue(page)).toHaveCount(0);
    expect(rig.sent().map((m) => m.message)).toEqual(['Reçu perdu', 'À garder']);
  },
);

test(
  'Steer · keeps the original attachment and a newer draft through a connection loss',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    await page
      .locator('input[type=file]')
      .setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('local content') });
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(1);
    await composer(page).fill('Vérifie le fichier');
    await page.getByRole('button', { name: 'Mettre en file' }).click();
    await expect(queue(page)).toContainText('notes.txt');
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await composer(page).fill('Ne pas envoyer ce brouillon');
    rig.state.offline = true;
    await rig.refresh();
    await expect(queue(page)).toContainText('En pause');
    rig.answer();
    expect(rig.sent()).toHaveLength(0);
    rig.state.offline = false;
    await rig.refresh();
    await expect(queue(page)).toHaveCount(0);
    expect(rig.sent()).toHaveLength(1);
    expect(rig.sent()[0].message).toContain('Vérifie le fichier\n\n[Pièce jointe : notes.txt');
    await expect(composer(page)).toHaveValue('Ne pas envoyer ce brouillon');
  },
);
