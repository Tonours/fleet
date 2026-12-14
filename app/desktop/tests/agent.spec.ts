import { test, expect } from '@playwright/test';
import { open } from './rig';
import { contacts } from './activity';

test('Private messages use one destination in Fil and Flotte', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, contacts, true);
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
  await field.fill('**Quel raccourci ?**');
  const agents = page.getByRole('complementary', { name: 'Agents de la flotte' });
  await agents.getByRole('button', { name: 'Navigation' }).click();
  await expect(page.getByRole('textbox', { name: 'Message direct à Navigation' })).toHaveValue('');
  await agents.getByRole('button', { name: 'Tests' }).click();
  await expect(field).toHaveValue('**Quel raccourci ?**');
  await expect(page.getByRole('button', { name: 'Envoyer à Tests' })).toBeEnabled();
  rig.chat.state.failAck = true;
  await field.press('Control+Enter');
  await expect(page.locator('article').getByText('**Quel raccourci ?**', { exact: true })).toBeVisible();
  await expect(field).toHaveValue('');
  expect(rig.chat.direct).toHaveLength(1);
  expect(rig.chat.turns).toHaveLength(0);
  await page.getByRole('navigation').getByRole('button', { name: 'Fil', exact: true }).click();
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  await expect(page.locator('article').getByText('**Quel raccourci ?**', { exact: true })).toBeVisible();
  expect(rig.chat.direct).toHaveLength(1);
});

test('A replacement with the same name inherits no private draft', { tag: '@flow' }, async ({ page }) => {
  let generation = 'v1';
  const rig = await open(
    page,
    (b) => {
      contacts(b);
      b.desktop.missions[0].members[1].generation = generation;
    },
    true,
  );
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
  await field.fill('Ancienne tâche');
  const send = page.getByRole('button', { name: 'Envoyer à Tests' });
  await expect(send).toBeEnabled();
  generation = 'v2';
  await rig.refresh();
  await expect(send).toBeDisabled();
  await page
    .getByRole('complementary', { name: 'Agents de la flotte' })
    .getByRole('button', { name: 'Tests' })
    .click();
  await expect(field).toHaveValue('');
  expect(rig.chat.direct).toHaveLength(0);
});

test('An absent receipt permits only the same private operation', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, contacts, true);
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
  await field.fill('Réponds au premier message.');
  const held = rig.holdRequest('agent-message');
  await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
  await expect.poll(held.calls).toBe(1);
  held.release('timeout');
  const op = await page.evaluate(() =>
    localStorage.getItem(
      Object.keys(localStorage).find((k) => k.includes(':agent:') && k.endsWith(':pending'))!,
    ),
  );
  expect(op).toBeTruthy();
  await page.getByRole('button', { name: 'Vérifier le reçu' }).click();
  await expect(field).not.toBeEditable();
  await page.getByRole('button', { name: 'Réessayer le même envoi' }).click();
  await expect(field).toHaveValue('');
  expect(rig.chat.direct.map((m) => m.operation)).toEqual([op]);
});

test(
  'Private history follows the reader through older messages and late replies',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, contacts, true);
    const now = Date.now() - 400000;
    for (let seq = 1; seq <= 30; seq++)
      rig.chat.direct.push({
        thread: 'Tests',
        mission: 'Navigation',
        generation: 'v1',
        operation: 'test-' + seq,
        seq,
        message: 'Message numéro ' + seq,
        sent: now + seq * 10000,
        received: null,
        answered: null,
        reply: null,
      });
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    const marker = page.getByText('Message numéro 13', { exact: true });
    await expect(marker).toBeVisible();
    const list = page.getByRole('region', { name: 'Fil privé de Tests' }).locator('[tabindex="0"]').first();
    await list.evaluate((n) => (n.scrollTop = 0));
    const y = (await marker.boundingBox())!.y;
    await page.getByRole('button', { name: 'Messages précédents' }).click();
    await expect(page.getByText('Message numéro 1', { exact: true })).toBeAttached();
    await expect.poll(async () => Math.abs((await marker.boundingBox())!.y - y)).toBeLessThan(1);
    Object.assign(rig.chat.direct[0], {
      received: now + 320000,
      answered: now + 330000,
      reply: '**Réponse tardive**',
    });
    await rig.refresh();
    await expect(page.locator('strong').filter({ hasText: 'Réponse tardive' })).toBeAttached({ timeout: 2000 });
    const agents = page.getByRole('complementary', { name: 'Agents de la flotte' });
    await agents.getByRole('button', { name: /Navigation/ }).click();
    await agents.getByRole('button', { name: /Tests/ }).click();
    await expect(marker).toBeAttached();
    await expect.poll(async () => Math.abs((await marker.boundingBox())!.y - y)).toBeLessThan(1);
  },
);

test(
  'Finished private threads remain readable after they leave the board',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        contacts(b);
        b.desktop.agentSend = false;
      },
      true,
    );
    rig.chat.direct.push({
      thread: 'Ancien',
      mission: 'Première mission',
      generation: 'v0',
      operation: 'past',
      seq: 1,
      message: 'Question publiée en privé',
      sent: Date.now() - 40000,
      received: null,
      answered: null,
      reply: null,
    });
    await page.getByRole('navigation').getByRole('button', { name: 'Flotte', exact: true }).click();
    for (let seq = 1; seq <= 41; seq++)
      rig.chat.activity.push({
        thread: 'Ancien',
        seq,
        at: new Date(Date.now() - 100000 + seq).toISOString(),
        kind: 'dependency',
        subject: 'Interface',
        text: 'Attente ' + seq,
      });
    await page.getByRole('button', { name: 'Échanges privés' }).click();
    await page.getByRole('button', { name: /Ancien/ }).click();
    await expect(page.getByText('Question publiée en privé')).toBeVisible();
    await expect(page.getByText('Interface · Attente 41', { exact: true })).toBeAttached();
    await page.getByRole('button', { name: 'Activité précédente' }).click();
    await expect(page.getByText('Interface · Attente 1', { exact: true })).toBeAttached();
    await expect(page.getByRole('button', { name: 'Activité précédente' })).toHaveCount(0);
    await expect(page.getByRole('textbox', { name: 'Message direct à Ancien' })).not.toBeEditable();
    await expect(page.getByRole('button', { name: 'Envoyer à Ancien' })).toHaveCount(0);
  },
);

test(
  'Erasing a pending private draft preserves lookup and allows new writing after a missing receipt',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, contacts, true);
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
    await field.fill('Message oublié');
    const held = rig.holdRequest('agent-message');
    await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
    await expect.poll(held.calls).toBe(1);
    held.release('timeout');
    await page.getByRole('navigation').getByRole('button', { name: 'Avec Fleet', exact: true }).click();
    await page.getByText('Historique des missions').click();
    await page.getByRole('button', { name: /Effacer les brouillons de ce poste/ }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Effacer les brouillons' }).click();
    await page.keyboard.press('3');
    await expect(field).toHaveValue('');
    await page.getByRole('button', { name: 'Vérifier le reçu' }).click();
    await page.getByRole('button', { name: 'Quitter la vérification' }).click();
    await expect(field).toBeEditable();
    expect(rig.chat.direct).toHaveLength(0);
  },
);

test(
  'Private messages and replies never enter the palette or the shared feed',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, contacts, true);
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    await page.getByRole('textbox', { name: 'Message direct à Tests' }).fill('Violet unique');
    await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
    await expect(page.getByText('Violet unique', { exact: true })).toBeVisible();
    Object.assign(rig.chat.direct[0], { received: Date.now(), answered: Date.now(), reply: 'Bleu unique' });
    await rig.refresh();
    await expect(page.getByText('Bleu unique', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Rechercher', exact: true }).click();
    const palette = page.getByRole('dialog');
    for (const text of ['Bleu unique', 'Violet unique']) {
      await palette.getByLabel('Rechercher une destination').fill(text);
      await expect(palette.getByRole('option')).toHaveCount(0);
    }
    await page.keyboard.press('Escape');
    await page.getByRole('navigation').getByRole('button', { name: 'Fil', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Fil', exact: true })).not.toContainText(
      /Bleu unique|Violet unique/,
    );
  },
);

test('A private refusal retires the history and composer together', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, contacts, true);
  rig.options.refuse = true;
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  await expect(page.getByRole('heading', { name: 'Flotte', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Échanges privés' })).toHaveCount(0);
  await expect(page.getByRole('textbox', { name: 'Message direct à Tests' })).toHaveCount(0);
  expect(rig.chat.direct).toHaveLength(0);
});

test(
  'Flotte opens the private composer for the selected worker with dated waits',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await open(page, contacts, true);
    await page.keyboard.press('3');
    await page.locator('[data-target="member:Zendesk"] summary').click();
    const opener = page.getByRole('button', { name: 'Fil privé de Zendesk' });
    await opener.scrollIntoViewIfNeeded();
    const y = (await opener.boundingBox())!.y;
    await opener.click();
    const panel = page.getByRole('complementary', { name: 'Mission de l’agent' });
    await expect(panel).toContainText('Attend Produit');
    await expect(panel).toContainText(/Depuis \d+:\d+/);
    await expect(page.getByRole('textbox', { name: 'Message direct à Zendesk' })).toBeEditable();
    expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
    await page.getByRole('button', { name: 'Toute la flotte' }).click();
    await expect(opener).toBeFocused();
    expect(Math.abs((await opener.boundingBox())!.y - y)).toBeLessThan(1);
  },
);

test(
  'A slow private read survives a snapshot and Fil focuses the composer',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, contacts, true);
    const held = rig.holdRequest('agent-history');
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    await expect.poll(held.calls).toBe(1);
    await expect(page.getByRole('textbox', { name: 'Message direct à Tests' })).toBeFocused();
    await rig.refresh();
    held.release({ messages: [], live: true, more: false });
    const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
    await expect(field).toBeEditable();
    expect(held.calls()).toBe(1);
    await field.fill('é'.repeat(4097));
    await field.press('Control+Enter');
    await expect(page.getByText('Message trop long. Limite de 8 Kio.')).toBeVisible();
    expect(rig.chat.direct).toHaveLength(0);
  },
);

test(
  'Read-only history settles a pending receipt after coordinator closure',
  { tag: '@flow' },
  async ({ page }) => {
    let orphan = false;
    const rig = await open(
      page,
      (b) => {
        contacts(b);
        const m = b.desktop.missions[0];
        m.members[1].privateRoot = 'Navigation';
        if (orphan) {
          m.root = 'Tests';
          m.members.shift();
          b.desktop.agentSend = false;
        }
      },
      true,
    );
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
    await field.fill('Réponds après la clôture.');
    const held = rig.holdRequest('agent-message');
    await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
    await expect.poll(held.calls).toBe(1);
    held.release('timeout');
    await expect(page.getByText('Envoi à vérifier.')).toBeVisible();
    const operation = await page.evaluate(() =>
      localStorage.getItem(Object.keys(localStorage).find((k) => k.endsWith(':pending'))!)!,
    );
    rig.chat.direct.push({
      thread: 'Tests',
      mission: 'Navigation',
      generation: 'v1',
      operation,
      seq: 1,
      message: 'Réponds après la clôture.',
      sent: Date.now(),
      received: null,
      answered: null,
      reply: null,
    });
    orphan = true;
    await rig.refresh();
    await expect(page.getByText('Envoi indisponible · Lecture seule.')).toBeVisible();
    await expect(field).toHaveValue('');
    await expect(page.getByText('Envoi à vérifier.')).toHaveCount(0);
    await expect(page.getByText('Travail terminé ou indisponible · Lecture seule.')).toHaveCount(0);
  },
);

for (const reused of [false, true])
  test(
    'An acknowledgement after remount clears only the delivered draft, same text reused ' + reused,
    { tag: '@flow' },
    async ({ page }) => {
      const rig = await open(page, contacts, true);
      await page.getByRole('button', { name: 'Écrire à Tests' }).click();
      const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
      await field.fill('Réponse en vol');
      const held = rig.holdRequest('agent-message');
      await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
      await expect.poll(held.calls).toBe(1);
      const operation = await page.evaluate(() =>
        localStorage.getItem(Object.keys(localStorage).find((k) => k.endsWith(':pending'))!)!,
      );
      const agents = page.getByRole('complementary', { name: 'Agents de la flotte' });
      await agents.getByRole('button', { name: 'Navigation' }).click();
      await agents.getByRole('button', { name: 'Tests' }).click();
      await expect(page.getByText('Envoi à vérifier.')).toBeVisible();
      const message = {
        thread: 'Tests',
        mission: 'Navigation',
        generation: 'v1',
        operation,
        seq: 1,
        message: 'Réponse en vol',
        sent: Date.now(),
        received: null,
        answered: null,
        reply: null,
      };
      rig.chat.direct.push(message);
      if (reused) {
        await rig.refresh();
        await expect(field).toHaveValue('');
        await field.fill(message.message);
      }
      held.release({ message });
      await expect
        .poll(() => page.evaluate(() => Object.keys(localStorage).some((k) => k.endsWith(':pending'))))
        .toBe(false);
      await rig.refresh();
      await agents.getByRole('button', { name: 'Navigation' }).click();
      await agents.getByRole('button', { name: 'Tests' }).click();
      await expect(field).toHaveValue(reused ? message.message : '', { timeout: 1500 });
      await expect(page.getByText('Envoi à vérifier.')).toHaveCount(0);
    },
  );

test('Switching recipients keeps the shared rail and its visibility', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, contacts, true);
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();
  const rail = page.getByRole('complementary', { name: 'Agents de la flotte' });
  await rail.getByRole('button', { name: 'Recherche' }).scrollIntoViewIfNeeded();
  const y = await rail.evaluate((el) => el.scrollTop);
  expect(y).toBeGreaterThan(0);
  await rail.getByRole('button', { name: 'Recherche' }).click();
  await expect(page.getByRole('button', { name: 'Envoyer à Recherche' })).toBeAttached();
  await expect.poll(() => rail.evaluate((el) => el.scrollTop), { timeout: 1000 }).toBe(y);
  await rail.getByRole('button', { name: 'Tests' }).click();
  await page.getByRole('button', { name: 'Masquer les agents' }).click();
  await page
    .getByRole('complementary', { name: 'Mission de l’agent' })
    .getByRole('button', { name: 'Navigation' })
    .click();
  await expect(page.getByRole('button', { name: 'Afficher les agents' })).toBeVisible();
});

for (const refused of ['original', 'retry'])
  test('An accepted message survives refusal of the ' + refused, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, contacts, true);
    await page.getByRole('button', { name: 'Écrire à Tests' }).click();
    const field = page.getByRole('textbox', { name: 'Message direct à Tests' });
    await field.fill('Réponds une fois');
    const held = rig.holdRequest('agent-message');
    await page.getByRole('button', { name: 'Envoyer à Tests' }).click();
    await expect.poll(held.calls).toBe(1);
    const operation = await page.evaluate(() =>
      localStorage.getItem(Object.keys(localStorage).find((k) => k.endsWith(':pending'))!)!,
    );
    const agents = page.getByRole('complementary', { name: 'Agents de la flotte' });
    await agents.getByRole('button', { name: 'Navigation' }).click();
    await agents.getByRole('button', { name: 'Tests' }).click();
    const read = rig.holdRequest('agent-message');
    await page.getByRole('button', { name: 'Vérifier le reçu' }).click();
    await expect.poll(read.calls).toBe(1);
    read.release({ message: null });
    const retry = rig.holdRequest('agent-message');
    await page.getByRole('button', { name: 'Réessayer le même envoi' }).click();
    await expect.poll(retry.calls).toBe(1);
    const [failed, accepted] = refused === 'original' ? [held, retry] : [retry, held];
    failed.release('rejected');
    if (refused === 'original') {
      retry.release('timeout');
      await expect(page.getByText('Confirmation indisponible. Vérifie le reçu.')).toBeVisible();
      await agents.getByRole('button', { name: 'Navigation' }).click();
      await agents.getByRole('button', { name: 'Tests' }).click();
    }
    await expect(page.getByText('Envoi à vérifier.')).toBeVisible({ timeout: 1500 });
    await expect(field).not.toBeEditable();
    const message = {
      thread: 'Tests',
      mission: 'Navigation',
      generation: 'v1',
      operation,
      seq: 1,
      message: 'Réponds une fois',
      sent: Date.now(),
      received: null,
      answered: null,
      reply: null,
    };
    rig.chat.direct.push(message);
    if (refused === 'retry') accepted.release({ message });
    await rig.refresh();
    await expect(field).toHaveValue('');
    await expect(page.getByText('Envoi à vérifier.')).toHaveCount(0);
  });

test('Older activity is still fetched when a message page is pending', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, contacts, true);
  for (let seq = 1; seq <= 41; seq++)
    rig.chat.activity.push({
      thread: 'Tests',
      seq,
      at: new Date(Date.now() - 100000 + seq).toISOString(),
      kind: 'dependency',
      subject: 'Interface',
      text: 'Attente ' + seq,
    });
  const now = Date.now() - 400000;
  for (let seq = 1; seq <= 30; seq++)
    rig.chat.direct.push({
      thread: 'Tests',
      mission: 'Navigation',
      generation: 'v1',
      operation: 'test-' + seq,
      seq,
      message: 'Message numéro ' + seq,
      sent: now + seq * 10000,
      received: null,
      answered: null,
      reply: null,
    });
  await page.getByRole('button', { name: 'Écrire à Tests' }).click();

  const older = page.getByRole('button', { name: 'Messages précédents' });
  await expect(older).toBeVisible();
  const held = rig.holdRequest('agent-history');
  await older.click();
  await expect.poll(held.calls).toBe(1);
  const activity = page.getByRole('button', { name: 'Activité précédente' });
  await activity.click();
  await expect.poll(held.calls).toBe(2);
  held.release({
    messages: rig.chat.direct.slice(0, 10),
    live: true,
    more: false,
  });
  await expect(page.getByText('Message numéro 1', { exact: true })).toBeAttached();
  await expect(page.getByText('Interface · Attente 1', { exact: true })).toBeAttached();
  await expect(older).toHaveCount(0);
  await expect(activity).toHaveCount(0);
});
