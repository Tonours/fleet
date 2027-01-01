import { expect, test, type Page } from '@playwright/test';
import { about, journal, open, openCheck, request, seedMessages, stopped, visit } from './rig';
import { syntheticEligibleCapability, syntheticFingerprint } from './scenario';
import type { MessageCapability, Reading } from '../src/desktop';

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const queue = (page: Page) => page.getByRole('region', { name: 'Messages en file' });

/** The line above the field counts the messages that wait. « Voir » unfolds them. */
async function unfold(page: Page) {
  await expect(queue(page)).toContainText(/(message|messages) (partira|partiront|attend|attendent)/);
  const see = queue(page).getByRole('button', { name: 'Voir' });
  if (await see.isVisible()) await see.click();
}

async function setup(page: Page, adjust?: (board: Reading) => void, now?: number) {
  const rig = await open(page, adjust, true, true, { now });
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
    await unfold(page);
    await expect(queue(page)).toContainText(text);
  };
  return {
    ...rig,
    enqueue,
    /** What the daemon says of the profile that would answer. */
    profile(change: Partial<MessageCapability>) {
      const capability = { ...syntheticEligibleCapability, ...change };
      rig.chat.state.available = capability.available;
      rig.chat.state.messageCapability = capability;
      rig.chat.state.profiles![0].messageCapability = capability;
      return capability;
    },
    /** The board notices a loss first here. A reading of the queue that fails before it stops the queue. */
    async link(up: boolean) {
      rig.options.failure = up ? '' : 'offline';
      await rig.refresh();
    },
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
  await unfold(page);
  await expect(queue(page)).toContainText('Déjà en file');
  await expect(queue(page)).toContainText('File restaurée en pause');
  await expect(composer(page)).toHaveValue('À préserver');
  expect(rig.sent()).toHaveLength(0);
});

for (const [stop, width, says] of [
  ['the link falls', 1512, /^Hors connexion depuis \d\d:\d\d\.$/],
  ['Fleet is paused', 1512, 'Fleet est en pause, rien ne part.'],
  ['the profile is not available', 2199, 'Envoi désactivé. Fleet n’a pas pu vérifier l’isolation de ce profil.'],
  ['the conversation is turned off', 2199, 'La conversation n’est pas activée sur ce poste.'],
] as const)
  test(`Steer · once ${stop}, what waits can be read and withdrawn, and does not leave`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 944 });
    const now = Date.parse('2026-07-16T10:00:00Z');
    await page.clock.install({ time: now });
    let stops = false;
    let capability: MessageCapability = syntheticEligibleCapability;
    const rig = await setup(page, (board) => {
      board.paused = stops && stop === 'Fleet is paused';
      if (stops && stop === 'the conversation is turned off') board.desktop.dialogue = false;
      board.desktop.chiefActions = capability.available;
      board.desktop.messageCapability = capability;
    }, now);
    const turn = async (on: boolean) => {
      stops = on;
      if (stop === 'the profile is not available')
        capability = rig.profile(on ? { available: false, reason: 'isolationUnverified' } : {});
      await (stop === 'the link falls' ? rig.link(!on) : rig.refresh());
    };
    await rig.enqueue('À garder');
    await rig.enqueue('À retirer');
    await queue(page).getByRole('button', { name: 'Replier' }).click();
    const waits = queue(page).getByRole('status');
    await expect(waits).toHaveText('Deux messages partiront ensuite.');

    await turn(true);
    const cause = stopped(page).getByRole('status');
    await expect(cause).toHaveText(says);
    await expect(waits).toHaveText('Deux messages attendent.');
    if (stop === 'the profile is not available') {
      // The cause sits right beside or directly above what waits, inside the same foot.
      const [causeBox, waitsBox] = [(await cause.boundingBox())!, (await waits.boundingBox())!];
      expect(Math.abs(waitsBox.y - causeBox.y)).toBeLessThanOrEqual(48);
    }
    await queue(page).getByRole('button', { name: 'Voir' }).click();
    if (stop !== 'the conversation is turned off') {
      // The messages take its whole width.
      const [line, list] = [page.locator('[data-part=line]:visible'), queue(page).getByRole('list')];
      for (const side of ['x', 'width'] as const) expect((await list.boundingBox())![side]).toBe((await line.boundingBox())![side]);
    }
    const list = queue(page).getByRole('list');
    await expect(list).toContainText('À garder');
    await queue(page).getByRole('button', { name: 'Retirer le message 2' }).click();
    rig.answer();
    await rig.refresh();
    // While the Chief works, the queue reads the conversation every second.
    await page.clock.runFor(1100);
    await expect(waits).toHaveText('Un message attend.');
    expect(rig.sent()).toEqual([]);

    await turn(false);
    if (stop === 'the profile is not available') {
      // The answer came meanwhile. The queue stopped there: the owner looks at the profile first.
      await expect(waits).toHaveText('Un message attend. Profil indisponible ou modifié. Vérifie le profil avant de reprendre.');
      await queue(page).getByRole('button', { name: 'Reprendre' }).click();
    }
    await expect.poll(() => rig.sent().map((m) => m.message)).toEqual(['À garder']);
    await expect(queue(page)).toHaveCount(0);
    await expect(stopped(page)).toHaveCount(0);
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
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  rig.answer();
  await expect.poll(() => rig.sent().length).toBe(1);
  await visit(page, 'Aujourd’hui');
  await unfold(page);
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
    let capability: MessageCapability = syntheticEligibleCapability;
    const rig = await setup(page, (board) => {
      board.desktop.messageCapability = capability;
    });
    await rig.enqueue('Vérifier la CI');
    await page.reload();
    await unfold(page);
    await expect(queue(page)).toContainText('Vérifier la CI');
    rig.answer();
    // Nothing can leave at all: the line says why, then what waits, and offers nothing that cannot work.
    capability = rig.profile({ available: false });
    await rig.refresh();
    await expect(stopped(page)).toBeVisible();
    await expect(queue(page).getByRole('status')).toHaveText('Un message attend.');
    await expect(queue(page).getByRole('button', { name: 'Reprendre' })).toHaveCount(0);
    expect(rig.sent()).toHaveLength(0);
    capability = rig.profile({ profileIdentity: { ...syntheticEligibleCapability.profileIdentity!, fingerprint: syntheticFingerprint('another') } });
    await rig.refresh();
    await expect(stopped(page)).toHaveCount(0);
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
  'Steer · continues after the last turn, never after one of an older page',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page);
    rig.answer();
    seedMessages(rig.chat, 25);
    const last = rig.chat.turns.at(-1)!;
    Object.assign(last, { state: 'pending', reply: null, finished: null });
    await rig.refresh();
    await expect(page.getByText('Tour 24', { exact: true })).toBeVisible();
    await rig.enqueue('Après le redémarrage');
    Object.assign(last, { state: 'interrupted', finished: Date.now() });
    const resume = queue(page).getByRole('button', { name: 'Reprendre après ce tour' });
    await expect(resume).toBeEnabled();
    await page.getByRole('button', { name: 'Messages précédents' }).press('Enter');
    const oldest = page.getByText('Tour 0', { exact: true });
    await expect(oldest).toBeVisible();
    await expect(resume).toBeDisabled();
    // The older messages stay on the screen until the last ones are read again.
    const held = rig.holdRequest('conversation');
    await page.getByRole('button', { name: 'Messages suivants' }).press('Enter');
    await expect.poll(held.waiting).toBe(true);
    await expect(oldest).toBeVisible();
    await expect(resume).toBeDisabled();
    held.release(rig.chat.handle({ conversation: { epoch: 'test', conversation: 'global' } }));
    await resume.click();
    await expect(queue(page)).toHaveCount(0);
    expect(rig.chat.turns.at(-1)).toMatchObject({ message: 'Après le redémarrage', previous: last.seq });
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
    await unfold(page);
    await expect(queue(page)).toContainText('notes.txt');
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    await composer(page).fill('Ne pas envoyer ce brouillon');
    await rig.link(false);
    // One line above the field: what stops the owner, what is kept, then what waits.
    await expect(stopped(page).getByRole('status')).toHaveText(/^Hors connexion depuis .+ Ton brouillon est gardé\.$/);
    await expect(queue(page).getByRole('status')).toHaveText('Un message attend.');
    rig.answer();
    expect(rig.sent()).toHaveLength(0);
    await rig.link(true);
    await expect.poll(() => rig.sent().length).toBe(1);
    await expect(queue(page)).toHaveCount(0);
    expect(rig.sent()[0].message).toContain('Vérifie le fichier\n\n[Pièce jointe : notes.txt');
    await expect(composer(page)).toHaveValue('Ne pas envoyer ce brouillon');
  },
);

test(
  'Steer · what the app proposes while a file goes to the queue stays in the field, and the message leaves once',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await setup(page, (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    });
    await openCheck(page);
    await page
      .locator('input[type=file]')
      .setInputFiles({ name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('local content') });
    await expect(page.locator('[data-part=attachment-chip]'), 'the file is read').toHaveCount(1);
    await composer(page).fill('Vérifie le fichier');
    const upload = rig.holdRequest('save_attachments');
    await page.getByRole('button', { name: 'Mettre en file' }).click();
    await expect.poll(upload.waiting).toBe(true);
    await request(page).getByRole('button', { name: 'M’en parler' }).click();
    await expect(about(page)).toHaveText('À propos de Slack');
    const proposed = await composer(page).inputValue();
    upload.release([{ name: 'notes.txt', mime: 'text/plain', size: 13, path: '/tmp/fleet-test-attachments/notes.txt' }]);
    await unfold(page);
    await expect(queue(page)).toContainText('Vérifie le fichier');
    await expect(about(page)).toHaveText('À propos de Slack');
    await expect(composer(page)).toHaveValue(proposed);
    await about(page).getByRole('button').click();
    await expect(composer(page)).toHaveValue('');
    await expect(page.locator('[data-part=attachment-chip]')).toHaveCount(0);
    rig.answer();
    await expect.poll(() => rig.sent().length).toBe(1);
    await expect(queue(page)).toHaveCount(0);
    expect(rig.sent()[0].message).toContain('Vérifie le fichier\n\n[Pièce jointe : notes.txt');
  },
);
