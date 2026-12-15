import { expect, test, type Page } from '@playwright/test';
import type { Detail, Prompt } from '../src/decisions';
import { draftChoices, journal, open, reviewChoices, secondClick } from './rig';

const card = (page: Page) => page.locator('[data-part=ask-decision]');
const storage = (page: Page) => page.evaluate(() => JSON.stringify(Object.entries(localStorage).sort()));

type Chat = Awaited<ReturnType<typeof open>>['chat'];

/** Change what the daemon answers when the decision is read. */
function rewrite(chat: Chat, change: (detail: Detail) => void) {
  const original = chat.handle;
  chat.handle = (q) => {
    const reply = original(q);
    if (!q.decision || !('id' in q.decision) || !reply || typeof reply !== 'object') return reply;
    const detail = structuredClone(reply) as unknown as Detail;
    change(detail);
    return detail as unknown as typeof reply;
  };
}

const footer = (page: Page) => card(page).getByRole('button', { name: /^(Continuer|Relire|Envoyer.*)$/ });

test('T28 · a loaded inline decision stays editable offline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();

  rig.state.offline = true;
  await expect(card(page).getByText('Hors connexion · Envoi suspendu')).toBeVisible({ timeout: 8000 });
  await card(page).getByRole('radio', { name: /Griser/ }).check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await card(page).getByRole('textbox').fill('Même présentation');
  await card(page).getByRole('button', { name: 'Continuer' }).click();
  await card(page).getByRole('textbox').fill('Infobulle');
  await card(page).getByRole('button', { name: 'Retour' }).click();
  await expect(card(page).getByRole('textbox')).toHaveValue('Même présentation');
  await card(page).getByRole('button', { name: 'Continuer' }).click();
  await card(page).getByRole('button', { name: 'Continuer' }).click();
  await card(page).getByRole('checkbox', { name: 'Contacts' }).check();
  await card(page).getByText('Relire', { exact: true }).click();
  const send = card(page).getByRole('button', { name: 'Envoyer les 3 réponses' });
  await expect(send).toHaveAttribute('aria-disabled', 'true');
  await send.click({ force: true });
  expect(await storage(page)).toContain('Infobulle');

  rig.state.offline = false;
  await expect(send).toHaveAttribute('aria-disabled', 'false', { timeout: 15000 });
  await expect(card(page).getByText('Infobulle')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toEqual([]);
});

test('T28 · a pending answer is announced offline, not checked, even when question disappears', { tag: '@flow' }, async ({ page }) => {
  let dropQuestions = false;
  const rig = await open(
    page,
    (b) => {
      if (dropQuestions) b.needsYou.questions.items = [];
    },
    true,
    true,
  );
  await draftChoices(page);
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((k) => k.endsWith(':draft'))!;
    localStorage.setItem(key.replace(/:draft$/, ':pending'), '1-2-3-4');
  });
  // Hold any online check while we reload with zero snapshot questions, then go offline.
  const held = rig.holdRequest('decision');
  dropQuestions = true;
  await page.reload();
  await expect(card(page)).toBeVisible();
  await expect(card(page).getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  rig.state.offline = true;
  held.release('offline');
  await rig.refresh();
  const calls = journal(rig.chat);
  await expect(card(page).getByText('Hors connexion · Envoi à vérifier à la reconnexion')).toBeVisible();
  await expect(card(page).getByText('Vérification de l’envoi…')).toHaveCount(0);
  expect(calls).toEqual([]);
});

test(
  'S1 · the inline options show numbered rows, recommendation badge, and keep reason and cost',
  { tag: '@component' },
  async ({ page }) => {
    await open(page, undefined, true, true);
    const option = card(page).locator('[data-part=option]');
    await expect(option.first()).toContainText('Recommandé');
    await expect(option.last()).not.toContainText('Recommandé');
    await expect(card(page).getByText(/Contacts et Dossiers font déjà ce choix/)).toBeVisible();
    await expect(card(page).getByText('Deux agents attendent cette règle.')).toBeVisible();
    await expect(option.locator('svg:visible')).toHaveCount(0);
    await card(page).getByRole('radio', { name: /Masquer/ }).check();
    await expect(option.last().locator('svg')).toBeVisible();
    await expect(option.first().locator('svg')).toBeHidden();
    const look = (i: number) =>
      option.nth(i).evaluate((el) => {
        const s = getComputedStyle(el);
        return { ink: s.color === getComputedStyle(document.body).color, edge: s.borderColor === s.color };
      });
    expect(await look(0)).toEqual({ ink: true, edge: false });
    expect(await look(1)).toEqual({ ink: true, edge: true });
  },
);

test('T20 · every kind of answer keeps its nature and its payload inline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const next = card(page).getByRole('button', { name: /^(Continuer|Relire)$/ });
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();

  // Inline numbered `Autre…` reveals an inline textarea in place.
  await card(page).getByRole('button', { name: /Autre…/ }).click();
  const other = card(page).getByRole('textbox', { name: /Autre réponse/ });
  await expect(other).toBeFocused();
  await other.fill('   ');
  await expect(next).toBeDisabled();
  await other.fill('Selon le rôle');
  await expect(next).toBeEnabled();

  // Selecting an option keeps precision optional.
  await card(page).getByRole('radio', { name: /Griser/ }).check();
  await expect(card(page).getByRole('textbox', { name: 'Précision (facultative)' })).toHaveValue('Selon le rôle');

  // Switch back to `Autre…` and continue to step 2 (text question).
  await card(page).getByRole('button', { name: /Autre…/ }).click();
  await expect(card(page).getByRole('radio', { checked: true })).toHaveCount(0);
  await next.click();
  const textField = card(page).getByRole('textbox', { name: 'Ta réponse' });
  await expect(next).toBeDisabled();
  await textField.fill('Infobulle\navec un lien');
  await card(page).getByRole('button', { name: 'Retour' }).click();
  await expect(card(page).getByRole('textbox', { name: /Autre réponse/ })).toHaveValue('Selon le rôle');
  await next.click();
  await expect(textField).toHaveValue('Infobulle\navec un lien');
  await next.click();

  // Step 3 (multiple): precision alone never satisfies `min`.
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  const multNote = card(page).getByRole('textbox', { name: 'Précision (facultative)' });
  await multNote.fill('Sauf les archives');
  await expect(next).toBeDisabled();
  await card(page).getByRole('checkbox', { name: 'Dossiers' }).check();
  await expect(card(page).getByText('Choisis entre 1 et 2 options · 1 choisie')).toBeVisible();
  await card(page).getByRole('checkbox', { name: 'Contacts' }).check();
  await next.click();

  // Review names every text.
  const natures = card(page).locator('section small');
  await expect(natures).toHaveText(['Autre réponse', 'Ta réponse', 'Précision']);
  await card(page).getByRole('button', { name: 'Modifier la réponse 3' }).click();
  await card(page).getByRole('textbox', { name: 'Précision (facultative)' }).fill('   ');
  await next.click();
  await expect(natures).toHaveText(['Autre réponse', 'Ta réponse']);
  await footer(page).dblclick();
  await expect(card(page).getByText('Réponses enregistrées')).toBeVisible();
  expect(rig.chat.decisions.calls.map((c) => c.answers)).toEqual([
    [
      { id: 'q0', keys: [], text: 'Selon le rôle' },
      { id: 'hint', keys: [], text: 'Infobulle\navec un lien' },
      { id: 'screens', keys: ['files', 'contacts'], text: null },
    ],
  ]);
});

test('T21 · S2 · a conflict is told question by question inline', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await reviewChoices(page);
  const added: Prompt = {
    id: 'added',
    text: 'Faut-il prévenir les équipes ?',
    seen: 'v9',
    opened: 0,
    status: 'open',
    asker: 'API',
    thread: 't1',
    mode: 'text',
    options: [],
  };
  rewrite(rig.chat, (d) => {
    const [export_, hint, screens] = d.questions;
    d.state = 'conflict';
    d.revision = 'rev-2';
    d.questions = [
      added,
      { ...screens, max: 1, seen: 'v8' },
      { ...export_, status: 'answered', by: 'Léa', answer: { key: 'hide', at: '2026-09-27T09:12:00Z' } },
    ];
    expect(hint.id).toBe('hint');
  });
  await expect(card(page).getByRole('heading', { name: 'Envoi suspendu' })).toBeVisible({ timeout: 15000 });
  const rows = card(page).locator('[data-part=change]');
  await expect(rows).toHaveCount(4);
  await expect(rows.nth(0)).toHaveText('AjoutéeFaut-il prévenir les équipes ?');
  await expect(rows.nth(1)).toContainText('Modifiée');
  await expect(rows.nth(2)).toContainText('Répondue ailleurs');
  await expect(rows.nth(3)).toContainText('Retirée');
  await expect(card(page).getByRole('button', { name: /Envoyer/ })).toHaveCount(0);
  expect(rig.chat.decisions.calls).toEqual([]);
});

test('9A-1 · a double click on `Relire` never sends', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const calls = journal(rig.chat);
  await draftChoices(page);
  await card(page).getByRole('checkbox', { name: 'Contacts' }).check();
  await card(page).getByRole('button', { name: 'Relire', exact: true }).dblclick();
  const send = card(page).getByRole('button', { name: 'Envoyer les 3 réponses' });
  await expect(send).toBeVisible();
  await secondClick(page, send);
  await expect(card(page).getByText('Relis tes réponses')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toEqual([]);
  await send.focus();
  await page.keyboard.press('Enter');
  await expect(card(page).getByText('Réponses enregistrées')).toBeVisible();
  expect(calls.filter((q) => q.answer)).toHaveLength(1);
});

test('G9 · F20 · recommended option moves first and keeps wording and ink', { tag: '@flow' }, async ({ page }) => {
  const long =
    'Griser le bouton Exporter dans tous les écrans où la permission manque, même quand une autre action reste disponible à côté de lui';
  const detailed = 'Masquer le bouton\nLe menu reste plus court';
  const rig = await open(page, undefined, true, true);
  rewrite(rig.chat, (d) => {
    d.revision = 'rev-reordered';
    d.questions[0].options = [
      { key: 'grey', label: long },
      { key: 'hide', label: detailed },
      { key: 'ask', label: 'Demander' },
    ];
    d.questions[0].recommended = 'ask';
  });
  await rig.refresh();
  const options = card(page).locator('[data-part=option]');
  // Recommended option `ask` is sorted first with badge `Recommandé` and index `1`.
  await expect(options.nth(0)).toContainText('Demander');
  await expect(options.nth(0)).toContainText('Recommandé');
  await expect(options.nth(1)).toContainText(long);
  await expect(options.nth(2)).toContainText('Masquer le bouton');
  await expect(options.nth(2)).toContainText('Le menu reste plus court');
});

test('AC-2 · switching spaces during an active inline send never cancels the send or triggers absent cleanup', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await reviewChoices(page);
  const calls = journal(rig.chat);
  const held = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect.poll(held.waiting).toBe(true);

  // Switch away to Mes PR and immediately back to Fleet while `answer` is still in flight.
  await page.getByRole('navigation').getByRole('button', { name: 'Mes PR' }).click();
  await page.getByRole('navigation').getByRole('button', { name: 'Fleet' }).click();
  await page.waitForTimeout(150);
  // No concurrent `decision` operation lookup may run while `send()` owns the lock.
  expect(calls.filter((c) => c.decision && 'operation' in c.decision)).toEqual([]);

  // Release the held `answer` RPC with a committed receipt.
  held.release({
    state: 'committed',
    operation: 'op-held',
    id: 'group',
    committed: '2026-12-14T12:00:00Z',
    recipients: [{ thread: 't1', label: 'Agent', state: 'delivered' }],
  });
  await expect(card(page).getByText('Réponses enregistrées')).toBeVisible();
});

test('An off-list successor is read by exact ID and never replaced by another decision', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();
  const calls = journal(rig.chat);
  // Only private detail changed. The public page still lists the original group and q1.
  rewrite(rig.chat, (detail) => {
    if (detail.id === 'group') {
      detail.state = 'conflict';
      detail.successor = 'updated';
    }
  });
  await rig.refresh();
  const follow = card(page).getByRole('button', { name: 'Ouvrir la version actuelle' });
  await expect(follow).toBeVisible();
  const delayed = rig.holdRequest('decision');
  await follow.click();
  await expect.poll(delayed.waiting).toBe(true);
  await expect(card(page).getByText('Envoi suspendu', { exact: true })).toBeVisible();
  delayed.release(rig.chat.handle({ decision: { epoch: 'test', id: 'q1' } }));
  await expect(card(page).getByText(/Version demandée indisponible/)).toBeVisible();
  await expect(card(page).getByRole('radio')).toHaveCount(0);
  await follow.click();
  await expect(card(page).getByRole('radio', { name: /Griser avec une icône/ })).toBeVisible();
  await rig.refresh();
  await expect(card(page).getByRole('radio', { name: /Griser avec une icône/ })).toBeVisible();
  expect(calls.some((q) => q.decision && 'id' in q.decision && q.decision.id === 'updated')).toBe(true);
  expect(calls.filter((q) => q.answer)).toEqual([]);
});
