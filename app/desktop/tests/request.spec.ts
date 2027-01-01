import { expect, test, type Page } from '@playwright/test';
import { confirm, faint, filled, invitation, journal, open, result, secondClick } from './rig';

const question = (page: Page) => page.getByRole('alertdialog');

type Rig = Awaited<ReturnType<typeof invitation>>;
/** Deliver the prepared request, then give its follow-up a phase. */
async function deliver(page: Page, { send, panel, peer }: Rig, phase?: string) {
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
  if (!phase) return;
  peer.follow(phase);
  await panel.getByText('Actualiser la demande').click();
  await expect(panel.locator('[data-part=followup]')).toBeVisible();
}

// --- T25: four questions, each with its audience and its consequence ---------

const questions = {
  confirm: {
    trigger: 'Confirmer l’envoi dans Slack',
    title: 'Envoyer la demande à Léa Martin ?',
    says: 'ne peut plus être rappelé',
    yes: 'Envoyer la demande',
    during: 'Envoi…',
    prepare: async () => {},
  },
  revoke: {
    trigger: 'Retirer le suivi',
    title: 'Arrêter le suivi de la demande à Léa Martin ?',
    says: 'Un message déjà parti peut encore arriver',
    yes: 'Confirmer le retrait',
    during: 'Retrait…',
    prepare: (page: Page, rig: Rig) => deliver(page, rig),
  },
  retire: {
    trigger: 'Retirer cette question',
    title: 'Retirer cette question sans y répondre ?',
    says: 'suivi avec Léa Martin',
    yes: 'Confirmer le retrait de la question',
    during: 'Retrait…',
    prepare: async (page: Page, rig: Rig) => {
      await deliver(page, rig, 'obsolete');
      await rig.panel.getByText('Examiner la question précédente').click();
    },
  },
};
for (const [action, { trigger, title, says, yes, during, prepare }] of Object.entries(questions))
  test(`T25 · ${action} asks its own question and runs once`, { tag: '@flow' }, async ({ page }) => {
    const rig = await invitation(page);
    const { panel, dialog, chat } = rig;
    await prepare(page, rig);
    const calls = journal(chat);
    const sent = () =>
      calls.flatMap((q) => (q.review ? [q.review.action] : [])).filter((a) => a !== 'detail');
    const opener = panel.getByRole('button', { name: trigger });

    for (const refuse of [
      () => question(page).getByRole('button', { name: 'Annuler' }).click(),
      () => page.keyboard.press('Escape'),
    ]) {
      await opener.click();
      await expect(question(page)).toHaveAccessibleName(title);
      await expect(question(page)).toContainText(says);
      await expect(question(page).getByRole('button', { name: 'Annuler' })).toBeFocused();
      await refuse();
      await expect(question(page)).toHaveCount(0);
      // Only the question closes. The focus is back where it came from.
      await expect(dialog).toBeVisible();
      await expect(opener).toBeFocused();
    }
    expect(sent()).toEqual([]);

    const held = rig.holdRequest('review');
    await opener.click();
    await confirm(page, yes);
    await confirm(page, 'Fermer');
    // What asked waits in its place, with the keyboard, for as long as the answer takes.
    const waits = panel.locator('button[data-waiting]');
    await expect(waits).toHaveAccessibleName(during);
    await expect(waits).toBeFocused();
    await expect(panel.getByRole('button', { name: 'Consulter le reçu' })).toHaveCount(0);
    expect(held.calls()).toBe(1);
    held.pass();
    await expect.poll(sent).toEqual([action]);
    await expect(waits).toHaveCount(0);
    expect(sent()).toEqual([action]);
    // The keyboard never falls behind the dialog.
    await expect
      .poll(() => page.evaluate(() => !!document.activeElement?.closest('[role=dialog]')))
      .toBe(true);
  });

test('T25 · sharing captures names who will see them', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  await dialog.getByText('Voir les captures').click();
  await dialog.getByText('Préparer le partage des captures').click();
  const opener = dialog.getByRole('button', { name: 'Partager ces deux captures' });
  await opener.click();
  await expect(question(page)).toHaveAccessibleName('Partager les captures dans atelier/portail ?');
  await expect(question(page)).toContainText('Dépôt privé · lecteurs du dépôt');
  await expect(question(page)).toContainText('historique Git');
  // The question stands out from the dialog under it.
  await expect(page.locator('[role=presentation].bg-\\(--scrim\\)')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(opener).toBeFocused();
  expect(peer.flags.shared).toBe(0);
  await opener.click();
  await confirm(page, 'Partager les captures');
  await expect(dialog.getByText(/Captures partagées/)).toBeVisible();
  expect(peer.flags.shared).toBe(1);
});

test('A question keeps the keyboard, whatever the dialog under it asks for', { tag: '@flow' }, async ({ page }) => {
  const { dialog } = await result(page);
  await dialog.getByText('Voir les captures').click();
  await dialog.getByText('Préparer le partage des captures').click();
  await dialog.getByRole('button', { name: 'Partager ces deux captures' }).click();
  const no = question(page).getByRole('button', { name: 'Annuler' });
  await expect(no).toBeFocused();
  /** As it does once a late answer has changed it. */
  await dialog.locator('h1').evaluate((title: HTMLElement) => title.focus());
  await expect(no).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(dialog.getByRole('button', { name: 'Partager ces deux captures' })).toBeFocused();
});

test('T25 · a double click asks, it never answers', { tag: '@flow' }, async ({ page }) => {
  const { send, peer } = await invitation(page);
  await send.dblclick();
  await expect(question(page)).toBeVisible();
  // The second click of a pair lands on the button that has just appeared.
  await secondClick(page, question(page).getByRole('button', { name: 'Envoyer la demande' }));
  await expect(question(page)).toBeVisible();
  expect(peer.sending.posts).toBe(0);
});

// --- T26: the consent belongs to what was read -------------------------------

test(
  'T26 · a prepared message is void after a new check on the same commit',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, send, panel, peer, chat } = await invitation(page);
    const calls = journal(chat);
    // Same head, another `seen`.
    peer.flags.shared++;
    await dialog.getByText('Recharger le résultat').click();
    await expect(panel.getByText(/ont changé/)).toBeVisible();
    await expect(send).toBeDisabled();
    expect(calls.filter((q) => q.review?.action === 'confirm')).toEqual([]);
    await panel.getByText('Modifier la demande').click();
    await panel.getByText('Relire la demande').click();
    await expect(panel.getByRole('status')).toContainText('Publie');
  },
);

// --- The checks and the request are two views --------------------------------

test('the request has its own view and comes back with its draft', { tag: '@flow' }, async ({ page }) => {
  const { dialog, panel } = await invitation(page);
  const title = dialog.getByRole('heading', { level: 1 });
  const proof = dialog.getByText('Exporter un contact sans permission');
  await expect(title).toHaveText('Demande de review');
  await expect(proof).toHaveCount(0);
  await expect(dialog.getByText('Préparer la section Vérifications')).toHaveCount(0);
  await expect(dialog.locator('[data-part=tally]')).toHaveText('2 réussis · 1 bloqué');

  await dialog.getByText('Retour au résultat').click();
  await expect(title).toHaveText('Résultat livré');
  await expect(title).toBeFocused();
  await expect(proof).toBeVisible();
  await expect(panel).toHaveCount(0);
  await dialog.getByText('Demander une review').click();
  // The text is kept, the message prepared from it has to be read again.
  await expect(panel.getByLabel('Message de review')).toHaveValue('Peux-tu vérifier les droits ?');
  await expect(panel.getByLabel('Destinataire Slack')).toHaveValue('dm:lea');
  await expect(panel.getByText('Confirmer l’envoi dans Slack')).toHaveCount(0);
});

test('identifiers and commands stay in the details', { tag: '@flow' }, async ({ page }) => {
  const rig = await invitation(page);
  const { panel, dialog } = rig;
  const hidden = async (text: string | RegExp) => {
    for (const found of await dialog.getByText(text).all()) await expect(found).toBeHidden();
  };
  await hidden(/ULEA|TTEST/);
  await hidden(/[0-9a-f]{40}/);
  await panel.getByText('Détails techniques').click();
  await expect(panel.getByText(/TTEST · ULEA/)).toBeVisible();

  await deliver(page, rig, 'decision');
  await hidden(/fleet context/);
  await hidden(/issue-1/);
  // The dialog already names its PR.
  await expect(panel.locator('[data-part=followup]')).not.toContainText('#42');
  // The state of the follow-up comes before the message that was sent.
  const top = async (text: string) => (await panel.getByText(text).first().boundingBox())!.y;
  expect(await top('Une décision produit')).toBeLessThan(await top('Message privé à Léa Martin'));
  expect(await top('Retirer le suivi')).toBeLessThan(await top('Message privé à Léa Martin'));
});

test('an earlier question is quoted as it was written', { tag: '@component' }, async ({ page }) => {
  const rig = await invitation(page);
  await deliver(page, rig, 'obsolete');
  await rig.panel.getByText('Examiner la question précédente').click();
  const quote = rig.panel.locator('blockquote');
  await expect(quote).toHaveText('Faut-il inclure les comptes suspendus ?');
  const style = await quote.evaluate((el) => {
    const { borderLeftWidth, paddingLeft, whiteSpace, backgroundColor } = getComputedStyle(el);
    return { borderLeftWidth, inset: parseFloat(paddingLeft) > 0, whiteSpace, filled: backgroundColor };
  });
  expect(style).toMatchObject({ borderLeftWidth: '2px', inset: true, whiteSpace: 'pre-wrap' });
  expect(style.filled).not.toBe('rgba(0, 0, 0, 0)');
});

// --- T18: every link is copied, once per screen ------------------------------

test('T18 · links of the result are copied, never printed', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const copied: string[] = [];
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText: async (text: string) => void copied.push(text) },
    });
    Object.assign(window, { copied });
  });
  const copied = () => page.evaluate(() => (window as Window & { copied?: string[] }).copied);
  const rig = await invitation(page);
  const { dialog, panel, peer } = rig;
  await dialog.getByText('Retour au résultat').click();
  await dialog.getByText('Tests et diff').click();
  await expect(dialog.getByText(/https:\/\//)).toHaveCount(0);
  await dialog.getByText('Copier le lien des contrôles').click();
  await dialog.getByText('Copier le lien du diff').click();
  await expect(dialog.getByText('Copié')).toHaveCount(2);
  const pull = 'https://github.com/atelier/portail/pull/42';
  expect(await copied()).toEqual([pull + '/checks', pull + '/files']);

  await dialog.getByText('Demander une review').click();
  await panel.getByText('Relire la demande').click();
  await deliver(page, rig, 'inspect');
  expect(peer.sending.posts).toBe(1);
  const link = panel.getByRole('button', { name: 'Copier le lien du retour' });
  await expect(link).toHaveCount(1);
  await panel.getByText('Examiner le retour').click();
  await expect(panel.getByText('J’ai traité ce retour')).toBeVisible();
  await expect(link).toHaveCount(1);
  await link.click();
  expect((await copied())!.at(-1)).toBe(pull + '#issuecomment-7');
});

test('a follow-up outside the dialog still names its PR', { tag: '@flow' }, async ({ page }) => {
  let tick = 0;
  const { chat, refresh } = await open(
    page,
    (b) => {
      b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
    },
    true,
    true,
  );
  chat.proofs.request('delivered');
  chat.proofs.follow('inspect');
  await refresh();
  await page.getByText('Ce que je suis pour toi').click();
  const watch = page.locator('[data-part=followup]');
  await expect(watch).toContainText('atelier/portail #42');
  await expect(watch.getByRole('button', { name: 'Copier le lien du retour' })).toBeVisible();
});

// --- C7: no action leads without a current result ----------------------------

test('T3 · without proofs, handling a feedback is no main action', { tag: '@flow' }, async ({ page }) => {
  let proofs = true;
  const { chat, refresh } = await open(page, (b) => void (b.desktop.proofs = proofs), true, true);
  chat.proofs.request('delivered');
  chat.proofs.follow('inspect');
  const treat = async () => {
    await page.getByText('Examiner le retour').click();
    await expect(page.getByText('J’ai traité ce retour')).toBeEnabled();
  };
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await page.getByText('Demander une review').click();
  await treat();
  expect(await filled(page)).toEqual(['J’ai traité ce retour']);
  await page.keyboard.press('Escape');

  proofs = false;
  await refresh();
  await page.keyboard.press('0');
  await page.getByRole('button', { name: /^Consulter la demande existante/ }).click();
  await treat();
  expect(await filled(page)).toEqual([]);
});

test('The message for a review goes on while Fleet reads, and nothing is prepared with the words from before', { tag: '@flow' }, async ({ page }) => {
  const { dialog, holdRequest } = await result(page);
  const panel = dialog.getByRole('region', { name: 'Première demande de review' });
  const message = panel.getByLabel('Message de review');
  await dialog.getByText('Demander une review').click();
  await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await message.fill('Peux-tu relire');
  for (const [act, refused] of [['Actualiser la demande'], ['Relire la demande'], ['Relire la demande', true]] as const) {
    const held = holdRequest('review');
    await panel.getByText(act).click();
    await expect.poll(held.waiting).toBe(true);
    await message.focus();
    await page.keyboard.type(' vite');
    if (refused) held.release({ version: 1, state: 'invalid' });
    else held.pass();
    await expect(panel.locator('button[data-waiting]')).toHaveCount(0);
    await expect(message).toBeFocused();
  }
  await expect(message).toHaveValue('Peux-tu relire vite vite vite');
  await expect(panel.getByText('Confirmer l’envoi dans Slack')).toHaveCount(0);
  await expect(panel.getByText('Utilise une seule ligne'), 'nor refused').toHaveCount(0);
});

test('T3 · a form frozen by an outage has no main action', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  const outage = async (detail: string) => {
    peer.flags.detail = detail;
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog.getByText(/consultation seule/)).toHaveCount(detail === 'ok' ? 0 : 1);
  };
  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
  expect(await filled(page)).toEqual(['Relire la demande']);
  await outage('unavailable');
  await expect(dialog.getByText('Relire la demande')).toBeDisabled();
  expect(await filled(page)).toEqual([]);
  await outage('ok');
  expect(await filled(page)).toEqual(['Relire la demande']);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `G1 · the hint of the Slack timestamp reads well, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      const { send, panel, peer } = await invitation(page);
      peer.sending.unknown = true;
      await send.click();
      await confirm(page, 'Envoyer la demande');
      const field = panel.getByLabel(/Horodatage Slack/);
      await expect(field).toHaveAttribute('placeholder', '1234567890.123456');
      await expect(field).toHaveValue('');
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await faint(page)).toEqual([]);
      // The hint is measured, not skipped.
      await page.addStyleTag({ content: 'input::placeholder {opacity: 0.6 !important}' });
      expect(await faint(page, 'texts')).toEqual([expect.stringContaining('1234567890.123456')]);
    },
  );

test('G8 · a reassigned Slack route invalidates the prepared audience', { tag: '@flow' }, async ({ page }) => {
  const { chat, panel, send } = await invitation(page);
  const calls = journal(chat);
  const original = chat.handle;
  let id = 'UOTHER';
  chat.handle = q => q.review?.action === 'detail'
    ? { version: 1, state: 'ok', routes: [{ key: 'dm:lea', id }], history: [] } as ReturnType<typeof original>
    : original(q);
  await expect(send).toBeEnabled();
  await panel.getByText('Actualiser la demande').click();
  await expect(panel.getByText('Actualiser la demande')).toBeEnabled();
  await expect(send).toHaveCount(0);
  id = 'ULEA';
  await panel.getByText('Actualiser la demande').click();
  await expect(panel.getByText('Actualiser la demande')).toBeEnabled();
  await expect(send).toHaveCount(0);
  expect(calls.filter(q => q.review?.action === 'confirm')).toEqual([]);
});

test('G8 · a push closes the open Slack confirmation without sending', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  let head = '1eea25e893388db5b4cb999009c2860dbabca7f9';
  const { chat } = await open(page, b => { b.prs!.groups![0].items[0].head = head; }, true, true);
  const calls = journal(chat);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await dialog.getByText('Relire la demande').click();
  await dialog.getByText('Confirmer l’envoi dans Slack').click();
  await expect(question(page)).toBeVisible();
  chat.proofs.push();
  head = 'c'.repeat(40);
  await page.clock.fastForward(5100);
  await expect(question(page)).toHaveCount(0);
  await expect(dialog.getByText('Confirmer l’envoi dans Slack')).toHaveCount(0);
  expect(calls.filter(q => q.review?.action === 'confirm')).toEqual([]);
});

test('G8 · a disconnected preview cannot authorize Slack after recovery', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { chat, state, panel, send } = await invitation(page);
  const calls = journal(chat);
  await send.click();
  await expect(question(page)).toBeVisible();
  state.offline = true;
  await page.clock.fastForward(5100);
  await expect(question(page)).toHaveCount(0);
  state.offline = false;
  await page.clock.fastForward(10100);
  await expect(page.getByRole('dialog').getByText(/Hors connexion/)).toHaveCount(0);
  await expect(panel.getByLabel('Message de review')).toHaveValue('Peux-tu vérifier les droits ?');
  await expect(send).toHaveCount(0);
  expect(calls.filter(q => q.review?.action === 'confirm')).toEqual([]);
});

test('G8 · returning to a previous head cannot restore a Slack confirmation', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat, send, panel } = await invitation(page);
  const calls = journal(chat);
  const original = chat.handle;
  let changed = true;
  chat.handle = q => {
    const reply = original(q);
    if (!changed || !q.proof || !reply || typeof reply !== 'object' || !('current' in reply)) return reply;
    const view = structuredClone(reply) as unknown as import('../src/proofs').ResultView;
    view.head = 'c'.repeat(40);
    view.current.forEach(proof => { proof.head = view.head; });
    return view as unknown as typeof reply;
  };
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText('Révision cccccccc', { exact: true })).toBeVisible();
  changed = false;
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText('Révision 1eea25e8', { exact: true })).toBeVisible();
  await expect(send).toHaveCount(0);
  await expect(panel.getByLabel('Message de review')).toHaveValue('Peux-tu vérifier les droits ?');
  expect(calls.filter(q => q.review?.action === 'confirm')).toEqual([]);
});

test('G8 · inspecting a blocker from Slack preserves the draft without sending', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat, panel } = await invitation(page);
  const calls = journal(chat);
  await dialog.locator('[data-part=tally]').getByRole('button', { name: /bloqué/ }).click();
  await expect(dialog.getByRole('heading', { name: 'Navigation sur mobile' })).toBeFocused();
  await dialog.getByText('Demander une review').click();
  await expect(panel.getByLabel('Message de review')).toHaveValue('Peux-tu vérifier les droits ?');
  expect(calls.filter(q => q.review && q.review.action !== 'detail')).toEqual([]);
});
