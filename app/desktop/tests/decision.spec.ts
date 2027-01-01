import { expect, test, type Page } from '@playwright/test';
import type { Detail, Prompt } from '../src/decisions';
import { appWindow, awake, draftChoices, headline, journal, open, precision, reviewChoices, secondClick, sends, visit } from './rig';

const card = (page: Page) => page.locator('[data-part=ask-decision]');
/** The questions answered since the app opened. They stay in the conversation. */
const answered = (page: Page) => page.locator('[data-part=answered]');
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
  await expect(card(page).getByText('Hors connexion : ta réponse reste ici.')).toBeVisible({ timeout: 8000 });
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

test('Picking a choice does not move the button under the answers', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const next = card(page).getByRole('button', { name: 'Continuer' });
  const first = card(page).getByRole('radio').first();
  /** Read at once: a frame after a pick the page scrolls, and it would do so between two readings. */
  const top = () =>
    next.evaluate((el) => el.getBoundingClientRect().y - el.closest('[data-part=ask-decision]')!.getBoundingClientRect().y);
  await expect(first).toBeVisible();
  for (const width of [340, 360, 390, 524, 540, 1512]) {
    // High enough for the button to stand under the answers, and not at the foot of the page.
    await page.setViewportSize({ width, height: 1600 });
    // The draft would come back with its choice already picked.
    await page.evaluate(() => localStorage.clear());
    await page.reload();
    await expect(first).toBeVisible();
    const before = await top();
    await first.check();
    await expect(card(page).getByRole('button', { name: 'Ajouter une précision' })).toBeVisible();
    expect(await top(), `at ${width} px`).toBe(before);
  }
});

test('A card gives the cause of a reading that failed, which is not always the connection', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();
  for (const [failure, cause] of [
    ['timeout', 'Fleet ne répond pas'],
    ['tooLarge', 'Relevé trop volumineux'],
    ['offline', 'Hors connexion'],
  ]) {
    rig.options.failure = failure;
    await rig.refresh();
    await expect(card(page).getByText(`${cause} : ta réponse reste ici.`)).toBeVisible();
  }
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
  await expect(card(page).getByText('Hors connexion · Envoi à vérifier au prochain relevé')).toBeVisible();
  await expect(card(page).getByText('Vérification de l’envoi…')).toHaveCount(0);
  expect(calls).toEqual([]);
});

test(
  'S1 · the choices are numbered rows with a radio, the advised one says so, and reason and cost stay in view',
  { tag: '@component' },
  async ({ page }) => {
    await open(page, undefined, true, true);
    const option = card(page).locator('[data-part=option]');
    await expect(option.first()).toContainText('Conseillé');
    await expect(option.last()).not.toContainText('Conseillé');
    await expect(card(page).getByText(/Contacts et Dossiers font déjà ce choix/)).toBeVisible();
    await expect(card(page).getByText('Deux agents attendent cette règle.')).toBeVisible();
    await expect(card(page).locator('[data-part=choice-key]')).toHaveText(['1', '2', '3']);
    await expect(card(page).getByRole('radio', { checked: true })).toHaveCount(0);
    await card(page).getByRole('radio', { name: /Masquer/ }).check();
    const disc = (i: number) => option.nth(i).locator('input').evaluate((el) => getComputedStyle(el).borderTopWidth);
    expect([await disc(0), await disc(1)]).toEqual(['1px', '6px']);
    const look = (i: number) =>
      option.nth(i).evaluate((el) => {
        const s = getComputedStyle(el);
        const probe = document.body.appendChild(document.createElement('i'));
        probe.style.color = 'var(--primary)';
        const chosen = getComputedStyle(probe).color;
        probe.remove();
        return { ink: s.color === getComputedStyle(document.body).color, edge: s.borderColor === chosen };
      });
    expect(await look(0)).toEqual({ ink: true, edge: false });
    expect(await look(1)).toEqual({ ink: true, edge: true });
  },
);

test('T20 · a choice is taken back before a word is written, and a precision stays open while others are ticked', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  await open(page, undefined, true, true);
  const next = card(page).getByRole('button', { name: 'Continuer' });
  const added = card(page).getByRole('textbox', { name: precision });
  const other = card(page).getByRole('button', { name: 'Autre réponse' });
  await card(page).getByRole('radio', { name: /Griser/ }).check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await expect(added).toBeFocused();
  await other.click();
  await expect(card(page).getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(card(page).getByRole('textbox', { name: 'Autre réponse' })).toBeFocused();
  await expect(next).toBeDisabled();

  await card(page).getByRole('radio', { name: /Griser/ }).check();
  await next.click();
  await card(page).getByRole('textbox', { name: 'Ta réponse' }).fill('Infobulle');
  await next.click();
  await card(page).getByRole('checkbox', { name: 'Dossiers' }).check();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await expect(added).toBeFocused();
  await expect(other).toHaveCount(0);
  await card(page).getByRole('checkbox', { name: 'Contacts' }).check();
  await expect(added).toBeVisible();
});

test('T20 · every kind of answer keeps its nature and its payload inline', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true);
  const next = card(page).getByRole('button', { name: /^(Continuer|Relire)$/ });
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();

  await card(page).getByRole('button', { name: 'Autre réponse' }).click();
  const other = card(page).getByRole('textbox', { name: /Autre réponse/ });
  await expect(other).toBeFocused();
  await other.fill('   ');
  await expect(next).toBeDisabled();
  await other.fill('Selon le rôle');
  await expect(next).toBeEnabled();

  await card(page).getByRole('radio', { name: /Griser/ }).check();
  await expect(card(page).getByRole('textbox', { name: precision })).toHaveValue('Selon le rôle');

  await card(page).getByRole('button', { name: 'Autre réponse' }).click();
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
  const multNote = card(page).getByRole('textbox', { name: precision });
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
  await card(page).getByRole('textbox', { name: precision }).fill('   ');
  await next.click();
  await expect(natures).toHaveText(['Autre réponse', 'Ta réponse']);
  await footer(page).dblclick();
  await expect(answered(page)).toHaveCount(3);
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

test('Answers that leave for one agent say how much is too long, and wait', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: (chat) => rewrite(chat, (detail) => { detail.questions[2].thread = 't0'; }) });
  const next = card(page).getByRole('button', { name: /^(Continuer|Relire)$/ });
  await card(page).getByRole('button', { name: 'Autre réponse' }).click();
  await card(page).getByRole('textbox').fill('a'.repeat(4000));
  await next.click();
  const second = card(page).getByRole('textbox', { name: 'Ta réponse' });
  await second.fill('b'.repeat(4000));
  const says = card(page).locator('[data-part=limit]');
  await expect(says).toHaveText('299 caractères de trop avec tes autres réponses');
  await expect(next).toBeDisabled();
  await card(page).getByRole('button', { name: 'Retour' }).click();
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();
  await expect(says, 'either can give way').toHaveText('299 caractères de trop avec tes autres réponses');
  await next.click();
  await second.fill('b'.repeat(4000 - 299));
  await next.click();
  await card(page).getByRole('checkbox', { name: 'Contacts' }).check();
  const choice = card(page).getByText('19 caractères de trop avec tes autres réponses');
  await expect(choice, 'a choice alone takes its room too').toBeVisible();
  await expect(next).toBeDisabled();
  await card(page).getByRole('button', { name: 'Retour' }).click();
  await second.fill('b'.repeat(4000 - 299 - 19));
  await next.click();
  await expect(card(page).getByRole('checkbox', { name: 'Contacts' })).toBeChecked();
  await expect(choice).toBeHidden();
  await next.click();
  await card(page).getByRole('button', { name: 'Modifier la réponse 1' }).click();
  await card(page).getByRole('textbox').fill('a'.repeat(4001));
  const review = card(page).getByRole('button', { name: 'Revenir à la relecture' });
  await expect(review).toBeDisabled();
  await card(page).getByRole('textbox').fill('a'.repeat(4000));
  await review.click();
  await expect(card(page).getByText('Relis tes réponses')).toBeVisible();
});

test('Answers kept from before, too long to leave together, say so when they are sent', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: (chat) => rewrite(chat, (detail) => { detail.questions[2].thread = 't0'; }) });
  await reviewChoices(page);
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((name) => name.includes(':decision:') && name.endsWith(':draft'))!;
    const draft = JSON.parse(localStorage[key]);
    draft.answers[0].text = 'a'.repeat(4000);
    draft.answers[1].text = 'b'.repeat(4000);
    localStorage[key] = JSON.stringify(draft);
  });
  await page.reload();
  await card(page).getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card(page).getByText('Question 1 sur 3')).toBeVisible();
  await expect(card(page).locator('[data-part=limit]')).toHaveText(/^\d+ caractères de trop avec tes autres réponses$/);
  expect(rig.chat.decisions.calls).toEqual([]);
});

test('9A-1 · a double click on `Relire` never sends', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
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
  await expect(answered(page)).toHaveCount(3);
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
  await expect(options.nth(0)).toContainText('Demander');
  await expect(options.nth(0)).toContainText('Conseillé');
  await expect(options.nth(0).locator('[data-part=choice-key]')).toHaveText('1');
  await expect(options.nth(1)).toContainText(long);
  await expect(options.nth(2)).toContainText('Masquer le bouton');
  await expect(options.nth(2)).toContainText('Le menu reste plus court');
});

test('AC-2 · switching spaces during an active inline send never cancels the send or triggers absent cleanup', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true);
  await reviewChoices(page);
  const calls = journal(rig.chat);
  const held = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect.poll(held.waiting).toBe(true);

  // Switch away to a PR sheet and immediately back to Aujourd’hui while `answer` is still in flight.
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await visit(page, 'Aujourd’hui');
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
  await expect(answered(page)).toHaveCount(3);
  await expect(answered(page).last()).toContainText('C’est transmis à l’agent.');
});

test('A decision that is left and read again keeps no button waiting for the first reading', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true, {
    prepare: (chat) => {
      const { handle } = chat;
      chat.handle = (request) => (request.decision ? 'timeout' : handle(request));
    },
  });
  const again = card(page).getByRole('button', { name: 'Recharger' });
  await expect(again).toBeVisible();
  const lost = rig.holdRequest('decision');
  await again.click();
  await expect(card(page).locator('button[data-waiting]')).toHaveAccessibleName('Lecture…');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  const next = rig.holdRequest('decision');
  await visit(page, 'Aujourd’hui');
  await expect.poll(next.waiting).toBe(true);
  next.release('timeout');
  await expect(again).toBeEnabled();
  await expect(card(page).locator('button[data-waiting]')).toHaveCount(0);
  lost.release('timeout');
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
  await awake(page);
  const delayed = rig.holdRequest('decision');
  await follow.click();
  await expect.poll(delayed.waiting).toBe(true);
  await expect(card(page).getByText('Envoi suspendu', { exact: true })).toBeVisible();
  await expect(card(page).locator('button[data-waiting]')).toHaveAccessibleName('Ouverture…');
  await expect(card(page).locator('button[data-waiting]')).toBeFocused();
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

test(
  'G7 · single motivated recommendation sits beside the option with zero preselection and lets the owner reject wrong advice',
  { tag: '@flow' },
  async ({ page }) => {
    const now = Date.parse('2026-12-15T10:00:00Z');
    const rig = await open(page, undefined, true, true, {
      now,
      compare: true,
      eligible: false,
      prepare: (chat) => {
        Object.assign(chat.decisions.item, {
          recommended: 'hide',
          reason: 'Le menu serait plus court.',
          comparison:
            'Contraintes du projet · Exporter doit rester visible et indiquer la permission manquante. Masquer le bouton rend cette explication impossible.',
        });
      },
    });
    const c = card(page);
    await expect(c.getByRole('radio', { name: /Griser/ })).toBeVisible();

    // Zero preselection and single occurrence of the recommended option wording and badge.
    await expect(c.locator('input:checked')).toHaveCount(0);
    await expect(c.getByRole('button', { name: 'Continuer' })).toBeDisabled();
    const facts = await c.evaluate((el) => {
      const text = (el as HTMLElement).innerText;
      return {
        repeatedLabel: (text.match(/Masquer le bouton/g) ?? []).length,
        repeatedBadge: (text.match(/Conseillé/g) ?? []).length,
        headingSize: parseFloat(getComputedStyle(el.querySelector('h2')!).fontSize),
        reasonInsideFirst: !!el
          .querySelector('[data-part=option]')
          ?.querySelector('[data-part=recommendation-reason]')
          ?.textContent?.includes('Le menu serait plus court.'),
        reasonSize: el.querySelector('[data-part=recommendation-reason]')
          ? parseFloat(getComputedStyle(el.querySelector('[data-part=recommendation-reason]')!).fontSize)
          : 0,
        choiceKeys: [...el.querySelectorAll('kbd[data-part=choice-key]')].map((k) => k.textContent?.trim()),
      };
    });
    expect(facts).toEqual({
      repeatedLabel: 1,
      repeatedBadge: 1,
      headingSize: 18,
      reasonInsideFirst: true,
      reasonSize: 14,
      choiceKeys: ['1', '2', '3'],
    });
    await expect(c.locator('[data-part=recommendation-note]')).toHaveCount(0);

    // Option previews stay paired by stable option key after moving recommended first.
    const imgs = card(page).locator('img');
    await expect(imgs).toHaveCount(2);
    const hideRender = rig.chat.decisions.item.renders!.find((r) => r.key === 'hide')!.png!;
    const greyRender = rig.chat.decisions.item.renders!.find((r) => r.key === 'grey')!.png!;
    await expect(imgs.nth(0)).toHaveAttribute('src', 'data:image/png;base64,' + hideRender);
    await expect(imgs.nth(1)).toHaveAttribute('src', 'data:image/png;base64,' + greyRender);

    // Comparison evidence contradicts the wrong recommendation and stays readable at 14 px.
    await expect(c.locator('summary').filter({ hasText: 'Comparer les options' })).toContainText('contraintes');
    await c.getByText('Comparer les options', { exact: true }).click();
    const proof = c.getByText(/Exporter doit rester visible/);
    await expect(proof).toBeVisible();
    expect(await proof.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(14);

    // Owner rejects the wrong recommendation by selecting option 2; nothing is sent yet.
    await c.getByRole('radio', { name: /Griser/ }).focus();
    await page.keyboard.press('2');
    await expect(c.getByRole('radio', { name: /Griser/ })).toBeChecked();
    await expect(c.getByRole('radio', { name: /Masquer/ })).not.toBeChecked();
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test(
  'G7 · missing recommendation and text-only recommendation render cleanly without preselection',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true, {
      compare: true,
      eligible: false,
      prepare: (chat) => {
        delete chat.decisions.item.recommended;
        delete chat.decisions.item.recommendedText;
        delete chat.decisions.item.reason;
      },
    });
    const c = card(page);
    const options = c.locator('[data-part=option]');
    await expect(options).toHaveCount(2);
    await expect(options.nth(0)).toContainText('Griser le bouton Exporter');
    await expect(options.nth(1)).toContainText('Masquer le bouton');
    await expect(c.getByText(/Conseillé|Recommand/)).toHaveCount(0);
    await expect(c.locator('input:checked')).toHaveCount(0);

    // Switching to a free-text recommendation without matching option key shows it once.
    rewrite(rig.chat, (d) => {
      d.revision = 'rev-text-rec';
      d.questions[0].recommended = undefined;
      d.questions[0].recommendedText = 'Griser partout\nSauf sur mobile.';
      d.questions[0].reason = 'Cohérence avec les autres écrans.';
    });
    await rig.refresh();
    await expect(c.locator('[data-part=recommendation-note]')).toHaveCount(1);
    await expect(c.locator('[data-part=recommendation-note]')).toContainText('Griser partout Sauf sur mobile.');
    await expect(c.locator('[data-part=recommendation-note]')).toContainText('Cohérence avec les autres écrans.');
    await expect(options.getByText('Conseillé')).toHaveCount(0);
    await expect(c.locator('input:checked')).toHaveCount(0);
  },
);

test('the button shows Enter only while Enter sends', { tag: '@flow' }, async ({ page }) => {
  let paused = false;
  const rig = await open(page, (b) => (b.paused = paused), true, true, {
    prepare: (chat) => rewrite(chat, (d) => (d.questions = d.questions.slice(0, 1))),
  });
  const c = card(page);
  const enter = c.locator('[data-part=enter-key]');
  await c.getByRole('radio').first().check();
  await expect(enter).toBeVisible();
  await c.getByRole('heading').focus();
  await expect(enter).toBeHidden();
  paused = true;
  await rig.refresh();
  await expect(c.getByRole('button', { name: sends })).toHaveAttribute('aria-disabled', 'true');
  await c.getByRole('radio').first().focus();
  await expect(enter).toBeHidden();
  await page.keyboard.press('Enter');
  expect(rig.chat.decisions.calls).toEqual([]);
});

test('the button that answers keeps its size when it shows Enter', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const review = await reviewChoices(page);
  const send = review.getByRole('button', { name: 'Envoyer les 3 réponses' });
  const enter = review.locator('[data-part=enter-key]');
  await expect(enter).toBeHidden();
  const { x, width } = (await send.boundingBox())!;
  await page.keyboard.press('Shift');
  await send.focus();
  await expect(enter).toBeVisible();
  expect(await send.boundingBox()).toMatchObject({ x, width });
});

test('a digit shows the option it chooses below the window, and Enter sends that one once its question has shown again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, undefined, true, true, {
    prepare: (chat) =>
      rewrite(chat, (d) => {
        d.questions = [
          { ...d.questions[0], options: Array.from({ length: 9 }, (_, i) => ({ key: `o${i + 1}`, label: `Option ${i + 1}\nUne\nDeux\nTrois` })) },
        ];
      }),
  });
  const c = card(page);
  const last = c.locator('[data-part=option]').nth(8);
  await page.getByRole('main').focus();
  await page.keyboard.press('0');
  await expect(headline(page)).toBeFocused();
  await expect(c.locator('input:checked')).toHaveCount(0);
  await page.keyboard.press('1');
  await expect(c.locator('[data-part=option]').first().locator('input')).toBeChecked();
  await expect(last).not.toBeInViewport();
  await page.keyboard.press('9');
  await expect(last).toBeInViewport();
  await expect(last.locator('input')).toBeFocused();
  await expect(last.locator('input')).toBeChecked();
  await expect(c.locator('input:checked')).toHaveCount(1);
  const question = c.locator('h2');
  await expect(question).not.toBeInViewport();
  await page.keyboard.press('Enter');
  await expect(question).toBeInViewport({ ratio: 1 });
  await expect(last).not.toBeInViewport();
  // The question took the place of the pick, which has the keyboard. A key on a control out of view only shows it
  // again (`broughtBack`, called by `Workspace` before the control gets the key): this press never reaches `send`.
  await page.keyboard.press('Enter');
  await expect(last).toBeInViewport();
  expect(rig.chat.decisions.calls).toEqual([]);
  await page.keyboard.press('Enter');
  await expect.poll(() => JSON.stringify(rig.chat.decisions.calls)).toContain('o9');
  expect(JSON.stringify(rig.chat.decisions.calls)).not.toContain('"o1"');
});

test(
  'G7 · keyboard journey covers comparison, free text, multiple bounds, single fix, interruption, stale revision, receipt and next decision without unintended submit',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize(appWindow);
    const now = Date.parse('2026-12-15T10:00:00Z');
    const rig = await open(page, undefined, true, true, {
      now,
      compare: true,
      eligible: false,
      prepare: (chat) => {
        Object.assign(chat.decisions.item, {
          recommended: 'hide',
          reason: 'Le menu serait plus court.',
          comparison: 'Contraintes du projet · Exporter doit rester visible.',
        });
      },
    });
    // Add a third option to the multiple-choice step in this test so max: 2 overflow is exercised.
    rewrite(rig.chat, (d) => {
      if (d.id !== 'group' || d.state !== 'open') return;
      d.revision = d.revision + '-g7';
      const multi = d.questions.find((q) => q.mode === 'multiple');
      if (multi && multi.options.length === 2) {
        multi.options.push({ key: 'search', label: 'Recherche' });
      }
    });
    await rig.refresh();
    await page.emulateMedia({ reducedMotion: 'reduce' });

    // Preserve Chief draft and refusal across the entire decision flow.
    const chiefComposer = page.getByRole('textbox', { name: 'Message au Chief' });
    await chiefComposer.fill('Brouillon Chief à préserver');
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();

    const c = card(page);
    await expect(c.getByRole('radio', { name: /Griser/ })).toBeVisible();
    const reducedTransition = await c
      .locator('[data-part=option-other]')
      .evaluate((el) => getComputedStyle(el).transitionDuration);
    expect(reducedTransition).toBe('0s');

    // Keyboard comparison toggle does not select or submit.
    const summary = c.locator('summary', { hasText: 'Comparer les options' });
    await summary.focus();
    await page.keyboard.press('Enter');
    await expect(c.getByText(/Exporter doit rester visible/)).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(c.getByText(/Exporter doit rester visible/)).toBeHidden();
    await expect(c.locator('input:checked')).toHaveCount(0);

    const radios = c.getByRole('radio');
    await radios.nth(0).focus();
    await page.keyboard.press('2');
    await expect(radios.nth(1)).toBeChecked();
    await page.keyboard.press('ArrowDown');
    await expect(c.locator('button[data-option-other]')).toBeFocused();
    await expect(radios.nth(1)).toBeChecked();
    await expect(c.getByRole('textbox')).toHaveCount(0);
    await page.keyboard.press('ArrowUp');
    await expect(radios.nth(1)).toBeFocused();

    // The row after the choices takes this one back: a free answer goes without a choice.
    await page.keyboard.press('3');
    const custom = c.getByRole('textbox', { name: 'Autre réponse' });
    await expect(custom).toBeFocused();
    await custom.type('Selon le rôle');
    await page.keyboard.press('Enter');
    await custom.type('avec trace');
    await expect(custom).toHaveValue('Selon le rôle\navec trace');
    expect(rig.chat.decisions.calls).toEqual([]);

    // Pick option 2 (`Griser`), which takes the text with it, and advance to Q2 with Enter on the radio.
    await radios.nth(1).focus();
    await page.keyboard.press('2');
    await expect(c.getByRole('textbox', { name: precision })).toHaveValue('Selon le rôle\navec trace');
    await page.keyboard.press('Enter');
    await expect(c.getByText('Question 2 sur 3')).toBeVisible();

    // Type free text in Q2, interrupt with offline mid-typing: focus, draft and 14 px limit stay intact.
    const q2Box = c.getByRole('textbox', { name: 'Ta réponse' });
    await q2Box.focus();
    await q2Box.fill('Demander la permission au responsable');
    rig.state.offline = true;
    const offlineNotice = c.getByText('Hors connexion : ta réponse reste ici.');
    await expect(offlineNotice).toBeVisible({ timeout: 10000 });
    expect(await offlineNotice.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(14);
    await expect(q2Box).toBeFocused();
    await expect(q2Box).toHaveValue('Demander la permission au responsable');
    await expect(chiefComposer).toHaveValue('Brouillon Chief à préserver');
    rig.state.offline = false;
    await expect(offlineNotice).toBeHidden({ timeout: 15000 });

    // Advance to Q3 (multiple choice) via keyboard button activation.
    const cont = c.getByRole('button', { name: 'Continuer' });
    await cont.focus();
    await page.keyboard.press('Enter');
    await expect(c.getByText('Question 3 sur 3')).toBeVisible();
    await expect(c.locator('h2')).toBeFocused();

    // Multiple-choice bounds are readable at 14 px, and digit shortcuts work immediately from the Q3 heading.
    const bounds = c.getByText(/Choisis entre 1 et 2 options/);
    expect(await bounds.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(14);
    await page.keyboard.press('1');
    await page.keyboard.press('2');
    await page.keyboard.press('3');
    // 3 selected > max 2: Relire stays disabled, limit warning appears, and Enter cannot advance or submit.
    await expect(c.getByText(/limite dépassée/)).toBeVisible();
    await expect(c.getByRole('button', { name: 'Relire' })).toBeDisabled();
    await page.keyboard.press('Enter');
    await expect(c.getByText('Question 3 sur 3')).toBeVisible();
    await page.keyboard.press('3');
    await expect(c.getByRole('button', { name: 'Relire' })).toBeEnabled();
    await page.keyboard.press('Enter');
    await expect(c.getByText('Relis tes réponses')).toBeVisible();
    expect(rig.chat.decisions.calls).toEqual([]);

    // Individual correction of answer 1 from review with one-step return to review.
    const edit1 = c.getByRole('button', { name: 'Modifier la réponse 1' });
    await edit1.focus();
    await page.keyboard.press('Enter');
    await expect(c.getByText('Question 1 sur 3')).toBeVisible();
    await expect(c.locator('h2')).toBeFocused();
    await page.keyboard.press('3');
    await expect(custom).toBeFocused();
    await custom.fill('Griser avec info-bulle');
    const backToReview = c.getByRole('button', { name: 'Revenir à la relecture' });
    await expect(backToReview).toBeVisible();
    await backToReview.focus();
    await page.keyboard.press('Enter');
    await expect(c.getByText('Relis tes réponses')).toBeVisible();
    await expect(c).toContainText('Griser avec info-bulle');
    await expect(c).toContainText('Demander la permission au responsable');

    // Stale revision on submit yields conflict, keeps focus inside card (not body) and blocks stale write.
    const conflictRefresh = rig.holdRequest('decision');
    rig.chat.decisions.flags.change = 'replace';
    const sendBtn = c.getByRole('button', { name: 'Envoyer les 3 réponses' });
    await sendBtn.focus();
    await page.keyboard.press('Enter');
    const conflictHeading = c.getByRole('heading', { name: 'Envoi suspendu' });
    await expect(conflictHeading).toBeVisible();
    await expect(conflictHeading).toBeFocused();
    await expect(answered(page)).toHaveCount(0);
    expect(rig.chat.decisions.calls).toHaveLength(1);
    expect(rig.chat.decisions.calls[0].revision).toBe('rev-group-g7');

    const openCurrent = c.getByRole('button', { name: 'Ouvrir la version actuelle' });
    // The reading that follows the refusal takes nothing away: the way on is there at once, and keeps the focus.
    await expect.poll(conflictRefresh.waiting).toBe(true);
    await expect(openCurrent).toBeEnabled();
    await openCurrent.focus();
    conflictRefresh.release(rig.chat.handle({ decision: { epoch: rig.state.epoch, id: 'group' } }));
    await page.waitForTimeout(150);
    await expect(openCurrent).toBeFocused();
    await awake(page);
    await page.keyboard.press('Enter');
    // It takes the place of the one that was refused: a press meant for that one does nothing here.
    await expect(c.getByRole('button', { name: 'Vérifier et continuer' })).toBeVisible();
    await awake(page);
    await c.getByRole('button', { name: 'Vérifier et continuer' }).click();
    await page.keyboard.press('1');
    await c.getByRole('button', { name: 'Revenir à la relecture' }).click();
    const submitFinal = c.getByRole('button', { name: 'Envoyer les 3 réponses' });
    await submitFinal.focus();
    await page.keyboard.press('Enter');

    await expect(answered(page)).toHaveCount(3);
    const sent = answered(page).getByText(/^C’est transmis/);
    await expect(sent).toHaveCount(1);
    expect(await sent.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(14);
    expect(rig.chat.decisions.calls).toHaveLength(2);
    expect(rig.chat.decisions.calls[1].revision).not.toBe('rev-group-g7');
    await expect(headline(page)).toBeFocused();
    await expect(c.getByText('Question 1 sur 3')).toHaveCount(0);
    await expect(c.locator('h2')).toHaveText('On garde les raccourcis du menu précédent ?');
    await page.keyboard.press('1');
    await expect(headline(page)).toBeFocused();
    await expect(c.getByRole('textbox')).toHaveValue('');
    expect(rig.chat.decisions.calls).toHaveLength(2);

    // Chief draft and refusal survived the entire flow untouched.
    await expect(chiefComposer).toHaveValue('Brouillon Chief à préserver');
    await expect(page.getByRole('button', { name: 'Envoyer', exact: true })).toBeDisabled();
    expect(rig.chat.state.dispatches).toBe(0);
  },
);

test('G7 · reading a comparison or navigating the footer cannot select an answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { eligible: false });
  const c = card(page);
  const summary = c.locator('summary', { hasText: 'Comparer les options' });
  await summary.focus();
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowDown');
  await expect.soft(summary).toBeFocused({ timeout: 500 });
  await expect.soft(c.locator('input:checked')).toHaveCount(0, { timeout: 500 });
  await c.getByRole('radio').last().check();
  const next = c.getByRole('button', { name: 'Continuer' });
  await next.focus();
  await page.keyboard.press('1');
  await expect.soft(next).toBeFocused({ timeout: 500 });
  await expect(c.getByRole('radio').last()).toBeChecked({ timeout: 500 });
  expect(rig.chat.decisions.calls).toEqual([]);
});

for (const width of [900, 1280])
  test(`G7 · an enlarged option preview cannot edit the choice behind it, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 820 });
    const rig = await open(page, undefined, true, true, { compare: true, eligible: false });
    const c = card(page);
    await page.getByRole('button', { name: /Agrandir/ }).first().click();
    const close = page.getByRole('dialog').getByRole('button', { name: 'Fermer' });
    await expect(close).toBeFocused();
    await page.keyboard.press('2');
    await expect(close).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(c.locator('input:checked')).toHaveCount(0, { timeout: 500 });
    expect(rig.chat.decisions.calls).toEqual([]);
  });

test('T1 continuity · Enter is a line break in a free response', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const question = card(page);
  await question.getByRole('radio', { name: /Griser/ }).check();
  await question.getByRole('button', { name: 'Ajouter une précision' }).click();
  const field = question.getByRole('textbox');
  await field.fill('Ligne 1');
  await field.press('Enter');
  await expect(field).toHaveValue('Ligne 1\n');
  await expect(question.locator('[data-part=enter-key]')).toBeHidden();
  await expect(question.getByText('Question 1 sur 3')).toBeVisible();
  expect(rig.chat.decisions.calls).toEqual([]);
});
