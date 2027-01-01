import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { confirm, invitation, journal, open, result, source } from './rig';

const prefix = 'fleet:dialogue:local:demo:review:atelier/portail#42:';
const receipt = { operation: 'lost-1', edit: 'edit-1' };
const spelled = { repo: 'Atelier/Portail', number: 42 };

const store = (page: Page, entries: Record<string, unknown>) =>
  page.evaluate((all) => {
    for (const [key, value] of Object.entries(all)) localStorage.setItem(key, JSON.stringify(value));
  }, entries);
/** What a request keeps, without what each space showed at its last visit. */
const keys = (page: Page) =>
  page.evaluate(() => Object.keys(localStorage).filter((key) => !/^fleet:(seen:|opened$)/.test(key)).sort());
/** The receipt still fits, the mark that should replace it does not. */
const saturate = (page: Page) =>
  page.evaluate(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (key.endsWith(':known')) throw new DOMException('full', 'QuotaExceededError');
      write.call(this, key, value);
    };
  });

/** Open the app with changing capabilities. GitHub is down unless `prs` is set. */
async function start(
  page: Page,
  board: { prs?: boolean; personal?: boolean; off?: ('proofs' | 'reviewRequest' | 'dialogue')[] },
) {
  const state = { prs: false, off: [] as string[], ...board };
  await page.clock.install();
  const rig = await open(
    page,
    (b: Reading) => {
      if (!state.prs) b.prs = null;
      if (state.personal) b.desktop.personalDetail = true;
      for (const name of state.off) Object.assign(b.desktop, { [name]: false });
    },
    true,
    true,
  );
  const calls = journal(rig.chat);
  const section = page.locator('[data-part=requests]');
  return {
    ...rig,
    calls,
    state,
    cut: (offline: boolean) => void (rig.state.offline = offline),
    section,
    peer: rig.chat.proofs,
    consult: section.getByRole('button', { name: /^Consulter la demande existante/ }),
    dialog: page.getByRole('dialog'),
    panel: page.getByRole('region', { name: 'Première demande de review' }),
    /** Let the board be read again, even behind a dialog. */
    poll: () => page.clock.fastForward(5100),
    /** No private call may open a conversation or mark news as read from Mes PR. */
    quiet: () => {
      expect(calls.filter((q) => q.conversation?.open)).toEqual([]);
      expect(calls.filter((q) => q.read?.mark)).toEqual([]);
    },
  };
}
const mine = async (page: Page) => {
  await expect(page.getByRole('navigation')).toBeVisible();
  await page.keyboard.press('p');
  await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
};

// --- T13: what stays reachable when the result is no longer current ---------

const histories = {
  'no request': undefined,
  'a finished history': 'refused',
  'a local receipt': 'receipt',
  'an uncertain delivery': 'unknown',
  'an active delivery': 'delivered',
};
for (const detail of ['unlinked', 'ambiguous', 'unavailable'])
  for (const [name, history] of Object.entries(histories))
    test(`T13 · ok to ${detail} with ${name}`, { tag: '@flow' }, async ({ page }) => {
      const { dialog, peer, chat, entry } = await result(page);
      const panel = dialog.getByRole('region', { name: 'Première demande de review' });
      const calls = journal(chat);
      await expect(dialog.getByText('Demander une review')).toBeEnabled();
      if (history === 'receipt') {
        await page.keyboard.press('Escape');
        await store(page, { [prefix + 'pending']: receipt });
        await entry.click();
        await expect(dialog.getByText('Retrouver ma demande de review')).toBeEnabled();
      } else if (history) peer.request(history);
      peer.flags.detail = detail;
      await dialog.getByText('Recharger le résultat').click();

      // The proofs follow the state of the reading.
      const proof = dialog.getByText('Exporter un contact sans permission');
      if (detail === 'unavailable') {
        await expect(dialog.getByText(/Dernière lecture du résultat/)).toBeVisible();
        await expect(proof).toBeVisible();
        for (const action of ['Compléter', 'Ajouter une vérification', 'Préparer la section Vérifications'])
          await expect(dialog.getByRole('button', { name: action, exact: true })).toBeDisabled();
      } else {
        await expect(dialog.getByText(/aucune mission|Plusieurs missions/)).toBeVisible();
        await expect(proof).toHaveCount(0);
        await expect(dialog.getByText('Ajouter une vérification')).toHaveCount(0);
      }

      // Only an existing request stays reachable.
      await expect.poll(() => calls.filter((q) => q.review?.action === 'detail').length).toBeGreaterThan(0);
      await expect(dialog.getByText('Vérification en cours…')).toHaveCount(0);
      await expect(dialog.getByText('Demander une review')).toHaveCount(0);
      await expect(dialog.getByText('Demandes existantes non vérifiées')).toHaveCount(0);
      const consult = dialog.getByText('Consulter la demande existante');
      if (!history) return expect(consult).toHaveCount(0);
      if (history === 'receipt') {
        await expect(consult).toHaveCount(0);
        await dialog.getByText('Retrouver ma demande de review').click();
        await expect(panel.getByRole('status')).toContainText('Aucun reçu');
      } else await consult.click();
      await expect(panel).toBeVisible();
      await expect(panel.getByText('Vérification en cours…')).toHaveCount(0);
      await expect(panel.getByText('Relire la demande')).toHaveCount(0);
      await expect(panel.getByLabel('Destinataire Slack')).toHaveCount(0);
      if (history === 'refused') {
        await panel.getByText('Historique des demandes').click();
        // Sent one hour before, on the day of the window: an hour alone.
        await expect(panel.getByText(/Envoi refusé/)).toHaveText(/^\d\d:\d\d · /);
        return;
      }
      if (history === 'receipt') return;
      if (history === 'unknown') {
        await panel.getByText('Vérifier dans Slack').click();
        await expect(panel.locator('strong')).toContainText('Message livré');
      }
      await panel.getByText('Retirer le suivi').click();
      await confirm(page, 'Confirmer le retrait');
      await expect(panel.getByRole('status')).toContainText('Suivi retiré');
      expect(calls.filter((q) => q.review?.action === 'revoke')).toHaveLength(1);
      expect(calls.filter((q) => q.review?.action === 'confirm')).toHaveLength(0);
      expect(peer.sending.posts).toBe(0);
    });

for (const detail of ['unlinked', 'unavailable'])
  test(
    `T13 · ok to ${detail} keeps the open panel and the typed timestamp`,
    { tag: '@flow' },
    async ({ page }) => {
      const { dialog, panel, send, peer } = await invitation(page);
      peer.sending.unknown = true;
      await send.click();
      await confirm(page, 'Envoyer la demande');
      await panel.getByLabel(/Horodatage Slack/).fill('1234567890.1');
      peer.flags.detail = detail;
      await dialog.getByText('Recharger le résultat').click();
      const state = dialog.getByText(
        detail === 'unlinked' ? /aucune mission/ : /Dernière lecture du résultat/,
      );
      await expect(state).toBeVisible();
      await expect(panel.getByLabel(/Horodatage Slack/)).toHaveValue('1234567890.1');
      peer.flags.detail = 'ok';
      await dialog.getByText('Recharger le résultat').click();
      await expect(state).toHaveCount(0);
      await expect(panel.getByLabel(/Horodatage Slack/)).toHaveValue('1234567890.1');
    },
  );

for (const outage of ['unavailable', 'changed', 'transport'])
  test(
    `T13 · a form open before ${outage} stays readable, disabled and unsent`,
    { tag: '@flow' },
    async ({ page }) => {
      const { dialog, peer, chat } = await result(page);
      const panel = dialog.getByRole('region', { name: 'Première demande de review' });
      const text = panel.getByLabel('Message de review');
      await dialog.getByText('Demander une review').click();
      await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
      await text.fill('Peux-tu vérifier les droits ?');
      await expect(panel.getByText('Relire la demande')).toBeEnabled();
      const calls = journal(chat);
      if (outage === 'transport') peer.flags.failRefresh = true;
      else peer.flags.detail = outage;
      await dialog.getByText('Recharger le résultat').click();
      await expect(dialog.getByText(/Dernière lecture du résultat/)).toBeVisible();
      await expect(text).toHaveValue('Peux-tu vérifier les droits ?');
      await expect(text).toBeDisabled();
      await expect(panel.getByLabel('Destinataire Slack')).toHaveValue('dm:lea');
      await expect(panel.getByText('Relire la demande')).toBeDisabled();

      // Folding it ends the exception, and nothing is left to open.
      await dialog.getByText('Retour au résultat').click();
      await expect(panel).toHaveCount(0);
      await expect(dialog.getByText(/Demander une review|Consulter la demande existante/)).toHaveCount(0);
      expect(calls.filter((q) => q.review && q.review.action !== 'detail')).toEqual([]);

      // The draft is intact once the result is current again.
      peer.flags.failRefresh = false;
      peer.flags.detail = 'ok';
      await dialog.getByText('Recharger le résultat').click();
      await dialog.getByText('Demander une review').click();
      await expect(text).toHaveValue('Peux-tu vérifier les droits ?');
      await expect(panel.getByText('Relire la demande')).toBeEnabled();
      expect(peer.sending.posts).toBe(0);
    },
  );

test('T13 · a held mission disables a new request and says why', { tag: '@flow' }, async ({ page }) => {
  const { dialog, chat } = await result(page);
  const panel = dialog.getByRole('region', { name: 'Première demande de review' });
  const handle = chat.handle;
  chat.handle = (q) => {
    const answer = handle(q);
    return q.proof ? Object.assign({}, answer, { held: 'paused' }) : answer;
  };
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/Mission en pause/)).toBeVisible();
  await dialog.getByText('Demander une review').click();
  await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await expect(panel.getByText('Relire la demande')).toBeDisabled();
});

test(
  'T13 · a form is not rendered again after reopening during an outage',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    const panel = dialog.getByRole('region', { name: 'Première demande de review' });
    peer.request('refused');
    await dialog.getByText('Demander une review').click();
    await expect(panel.getByText('Relire la demande')).toBeVisible();
    peer.flags.detail = 'unavailable';
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog.getByText(/Dernière lecture du résultat/)).toBeVisible();
    await expect(panel.getByText('Relire la demande')).toBeDisabled();
    await dialog.getByText('Retour au résultat').click();
    await dialog.getByText('Consulter la demande existante').click();
    await expect(panel.getByText('Historique des demandes')).toBeVisible();
    await expect(panel.getByText('Relire la demande')).toHaveCount(0);
  },
);

test(
  'T13 · an open form is removed when the pull request is unlinked',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    const panel = dialog.getByRole('region', { name: 'Première demande de review' });
    await dialog.getByText('Demander une review').click();
    await panel.getByLabel('Message de review').fill('À garder');
    peer.flags.detail = 'unlinked';
    await dialog.getByText('Recharger le résultat').click();
    await expect(panel.getByLabel('Message de review')).toHaveCount(0);
    await expect(panel).toBeVisible();
    expect(JSON.parse((await page.evaluate((k) => localStorage.getItem(k), prefix + 'draft'))!).text).toBe(
      'À garder',
    );
  },
);

test('T13 · a prepared message never survives an outage', { tag: '@flow' }, async ({ page }) => {
  const { dialog, panel, send, peer } = await invitation(page);
  peer.flags.detail = 'unavailable';
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/Dernière lecture du résultat/)).toBeVisible();
  await expect(send).toHaveCount(0);
  peer.flags.detail = 'ok';
  await dialog.getByText('Recharger le résultat').click();
  await expect(panel.getByText('Relire la demande')).toBeEnabled();
  await expect(send).toHaveCount(0);
  expect(peer.sending.posts).toBe(0);
});

test('T13 · a failed lookup says so and can be retried', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  peer.request('delivered');
  peer.sending.historyError = true;
  peer.flags.detail = 'unlinked';
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText('Demandes existantes non vérifiées')).toBeVisible();
  await expect(dialog.getByText('Consulter la demande existante')).toHaveCount(0);
  peer.sending.historyError = false;
  await dialog.getByText('Vérifier les demandes').click();
  await expect(dialog.getByText('Consulter la demande existante')).toBeVisible();
  await expect(dialog.getByText('Demandes existantes non vérifiées')).toHaveCount(0);
});

test('T13 · nothing but a local receipt shows while the result loads', { tag: '@flow' }, async ({ page }) => {
  const { dialog, entry, holdRequest } = await result(page);
  for (const pending of [false, true]) {
    await page.keyboard.press('Escape');
    if (pending) await store(page, { [prefix + 'pending']: receipt });
    const held = holdRequest('proof');
    await entry.click();
    await expect.poll(held.waiting).toBe(true);
    await expect(dialog.getByText('Demander une review')).toHaveCount(0);
    await expect(dialog.getByText('Retrouver ma demande de review')).toHaveCount(pending ? 1 : 0);
    held.release('timeout');
  }
});

// --- T29: reaching a request without its GitHub row --------------------------

test('T29 E1 · a local receipt is listed while GitHub is down', { tag: '@flow' }, async ({ page }) => {
  const { section, consult, panel, peer, calls, quiet } = await start(page, {});
  peer.request('unknown', { operation: receipt.operation });
  peer.sending.readError = true;
  await store(page, { [prefix + 'pending']: receipt });
  await page.reload();
  await mine(page);
  await expect(page.getByText('Lecture GitHub indisponible')).toBeVisible();
  await expect(section).toContainText('atelier/portail #42');
  await consult.click();
  await expect(panel.getByRole('status')).toContainText('Lecture du reçu impossible');
  peer.sending.readError = false;
  await panel.getByText('Consulter le reçu').click();
  await expect(panel.getByText('Consulter le reçu')).toHaveCount(0);
  expect(await keys(page)).toEqual([prefix + 'known']);
  expect(calls.filter((q) => q.review?.action === 'confirm')).toEqual([]);
  quiet();
});

test(
  'T29 E2 · an active delivery from elsewhere is listed and withdrawn once',
  { tag: '@flow' },
  async ({ page }) => {
    const { section, consult, dialog, panel, peer, calls, quiet } = await start(page, {});
    peer.request('delivered');
    peer.request('refused', { number: 77 });
    await mine(page);
    await expect(section).toContainText('atelier/portail #42');
    await expect(consult).toHaveCount(1);
    await consult.click();
    await panel.getByText('Retirer le suivi').click();
    await confirm(page, 'Confirmer le retrait');
    await expect(panel.getByRole('status')).toContainText('Suivi retiré');
    expect(calls.filter((q) => q.review?.action === 'revoke')).toHaveLength(1);
    // Once withdrawn, the request leaves the list and focus stays in the space.
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(section).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeFocused();
    expect((await keys(page)).filter((k) => k.endsWith(':known'))).toEqual([]);
    quiet();
  },
);

test('T29 E3 · an uncertain delivery outlives its receipt', { tag: '@flow' }, async ({ page }) => {
  const { state, dialog, panel, consult, section, peer, calls, quiet } = await start(page, { prs: true });
  await mine(page);
  await page.getByText('Affiner les droits').click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await dialog.getByText('Demander une review').click();
  await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await panel.getByText('Relire la demande').click();
  peer.sending.unknown = true;
  await panel.getByText('Confirmer l’envoi dans Slack').click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.getByText('Vérifier dans Slack')).toBeEnabled();
  expect(await keys(page)).toContain(prefix + 'known');
  expect(await keys(page)).not.toContain(prefix + 'pending');
  state.prs = false;
  await page.reload();
  calls.length = 0;
  await mine(page);
  await expect(section).toContainText('#42');
  await consult.click();
  await panel.getByText('Vérifier dans Slack').click();
  await expect(panel.getByText('Vérifier dans Slack')).toBeEnabled();
  await panel.getByText('Retirer le suivi').click();
  await confirm(page, 'Confirmer le retrait');
  await expect(panel.getByRole('status')).toContainText('Suivi retiré');
  expect(peer.sending.posts).toBe(1);
  quiet();
});

test('T29 E4 · no request, no section', { tag: '@flow' }, async ({ page }) => {
  const { section, calls, quiet } = await start(page, {});
  await mine(page);
  await expect.poll(() => calls.filter((q) => q.conversation).length).toBe(1);
  await expect(page.getByText('Lecture GitHub indisponible')).toBeVisible();
  await expect(section).toHaveCount(0);
  quiet();
});

test(
  'T29 E5 · a failed reading keeps local entries and can be retried',
  { tag: '@flow' },
  async ({ page }) => {
    const { section, consult, peer, holdRequest, quiet } = await start(page, {});
    peer.request('delivered', { number: 43 });
    await store(page, { [prefix + 'known']: spelled });
    const held = holdRequest('conversation');
    await mine(page);
    await expect.poll(held.waiting).toBe(true);
    held.release('timeout');
    await expect(section.getByRole('status')).toContainText('Demandes suivies non vérifiées');
    await expect(consult).toHaveCount(1);
    await expect(section).toContainText('Atelier/Portail #42');
    await section.getByText('Réessayer').click();
    await expect(consult).toHaveCount(2);
    await expect(section.getByRole('status')).toHaveCount(0);
    quiet();
  },
);

test('T29 E6 · losing the proofs keeps the dialog on the request', { tag: '@flow' }, async ({ page }) => {
  const { state, poll, dialog, panel, peer, calls } = await start(page, { prs: true });
  peer.request('unknown');
  await mine(page);
  await page.getByText('Affiner les droits').click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await dialog.getByText('Demander une correction').click();
  await dialog.getByLabel('Ce qui doit changer').fill('Revoir la marge');
  state.off = ['proofs'];
  await poll();
  await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Demande de review');
  await expect(dialog.getByText('Ce qui doit changer')).toHaveCount(0);
  await expect(dialog.getByText('Recharger le résultat')).toHaveCount(0);
  const before = calls.filter((q) => q.proof).length;
  const ts = panel.getByLabel(/Horodatage Slack/);
  await ts.fill('1234567890.1');
  await panel.getByText('Retirer le suivi').click();
  await confirm(page, 'Confirmer le retrait');
  await expect(panel.getByRole('status')).toContainText('Suivi retiré');
  await expect(panel.getByText('Relire la demande')).toHaveCount(0);
  expect(calls.filter((q) => q.proof)).toHaveLength(before);
  await expect(ts).toHaveValue('1234567890.1');

  // The proofs come back through a new reading, with the text still there.
  state.off = [];
  await poll();
  await expect(dialog.getByLabel('Ce qui doit changer')).toHaveValue('Revoir la marge');
  await expect(dialog.getByText('Envoyer à l’agent')).toBeEnabled();
  expect(calls.filter((q) => q.proof).map((q) => q.proof?.action)).toEqual(['detail', 'detail']);
});

test('T29 E6 · an answer from before the loss is ignored', { tag: '@flow' }, async ({ page }) => {
  const { state, poll, dialog, chat, holdRequest } = await start(page, { prs: true });
  const proof = dialog.getByText('Exporter un contact sans permission');
  const title = dialog.getByRole('heading', { level: 1 });
  await mine(page);
  await page.getByText('Affiner les droits').click();
  const first = holdRequest('proof');
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await expect.poll(first.waiting).toBe(true);
  state.off = ['proofs'];
  await poll();
  await expect(title).toHaveText('Demande de review');
  state.off = [];
  await poll();
  // Nothing is known of this result before it is read again.
  await expect(title).toHaveText('Résultat de la PR');
  const answer = chat.handle({
    proof: { action: 'detail', repo: 'atelier/portail', number: 42, epoch: 'demo' },
  });
  first.release(answer);
  const second = holdRequest('proof');
  await expect.poll(second.waiting).toBe(true);
  await expect(proof).toHaveCount(0);
  second.release(answer);
  await expect(proof).toBeVisible();
  await expect(title).toHaveText('Résultat livré');
});

test(
  'T29 E7 · losing everything closes the dialog and keeps the storage',
  { tag: '@flow' },
  async ({ page }) => {
    const { state, poll, dialog, options, refresh } = await start(page, { prs: true });
    await store(page, { [prefix + 'pending']: receipt, [prefix + 'known']: spelled });
    await mine(page);
    await page.getByText('Affiner les droits').click();
    const entry = page.getByRole('button', { name: 'Voir le résultat' });
    await entry.click();
    await expect(dialog.getByText('Retrouver ma demande de review')).toBeEnabled();
    const saved = await keys(page);
    expect(saved).toEqual([prefix + 'known', prefix + 'pending']);
    state.off = ['proofs', 'reviewRequest'];
    await poll();
    await expect(dialog).toHaveCount(0);
    await expect(page.locator('summary', { hasText: 'Affiner les droits' })).toBeFocused();
    options.refuse = true;
    await refresh();
    expect(await keys(page)).toEqual(saved);
  },
);

test(
  'T29 E8 · requests without proofs are reached from their own section',
  { tag: '@flow' },
  async ({ page }) => {
    const { section, consult, dialog, panel, peer, calls, quiet } = await start(page, {
      prs: true,
      off: ['proofs'],
    });
    peer.request('delivered');
    peer.follow('inspect');
    await mine(page);
    await page.getByText('Affiner les droits').click();
    await expect(page.getByText('Voir le résultat')).toHaveCount(0);
    calls.length = 0;
    await expect(section).toContainText('#42');
    await consult.click();
    await expect(dialog.getByRole('heading', { level: 1 })).toHaveText('Demande de review');
    await expect(panel.getByText('Retirer le suivi')).toBeVisible();
    await expect(panel.getByText('Relire la demande')).toHaveCount(0);
    await page.keyboard.press('Escape');
    quiet();

    // Same entry from the follow-ups of the conversation in Fleet.
    await page.keyboard.press('1');
    await page.getByText('Ce que je suis pour toi').click();
    await page.locator('[data-part=followup]').getByText('Consulter la demande existante').click();
    await expect(panel.getByText('Examiner le retour')).toBeVisible();
    expect(calls.filter((q) => q.proof)).toEqual([]);
  },
);

test('T29 E9 · without the capability nothing is added', { tag: '@flow' }, async ({ page }) => {
  const { section, dialog, panel, peer, calls } = await start(page, { prs: true, off: ['reviewRequest'] });
  peer.request('delivered', { number: 77 });
  await store(page, { [prefix + 'known']: spelled, [prefix + 'pending']: receipt });
  await page.reload();
  await mine(page);
  await page.getByText('Affiner les droits').click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  await expect(panel).toHaveCount(0);
  await expect(dialog.getByText(/demande de review|Demander une review/)).toHaveCount(0);
  await expect(section).toHaveCount(0);
  expect(calls.filter((q) => q.review)).toEqual([]);
});

test('T29 E10 · three sources make one row, other instances none', { tag: '@flow' }, async ({ page }) => {
  const { section, consult, peer } = await start(page, {});
  peer.request('delivered');
  await store(page, {
    [prefix + 'pending']: receipt,
    [prefix + 'known']: spelled,
    'fleet:dialogue:other:demo:review:atelier/autre#1:pending': receipt,
    'fleet:dialogue:local:older:review:atelier/autre#2:known': { repo: 'atelier/autre', number: 2 },
    'fleet:dialogue:local:demo:review:atelier/autre#3:draft': {},
  });
  await mine(page);
  await expect(consult).toHaveCount(1);
  await expect(section).toContainText('Atelier/Portail #42');
  await expect(section).not.toContainText('autre');
});

test('T29 E10 · a pull request with its own row is not repeated', { tag: '@flow' }, async ({ page }) => {
  const { section, consult, peer } = await start(page, { prs: true });
  peer.request('delivered');
  peer.request('delivered', { repo: 'atelier/ancien', number: 7 });
  await store(page, { [prefix + 'known']: spelled });
  await mine(page);
  await expect(section).toContainText('atelier/ancien #7');
  await expect(consult).toHaveCount(1);
  // Its row moved in the last hour, so the filter keeps it.
  await page.getByRole('checkbox', { name: /Dernière heure/ }).check();
  await expect(consult).toHaveCount(1);
});

test('T29 · a request whose row is filtered out stays reachable', { tag: '@flow' }, async ({ page }) => {
  const { section, consult, dialog, panel, peer } = await start(page, { prs: true });
  peer.request('delivered', { number: 43 });
  const known = prefix.replace('#42', '#43') + 'known';
  await store(page, { [known]: { repo: 'atelier/portail', number: 43 } });
  await mine(page);
  const row = page.locator('summary', { hasText: 'Navigation mobile' });
  const filter = page.getByRole('checkbox', { name: /Dernière heure/ });
  await expect(row).toBeVisible();
  await expect(section).toHaveCount(0);
  await filter.check();
  await expect(row).toHaveCount(0);
  await expect(section).toContainText('atelier/portail #43');
  await consult.click();
  await expect(panel.getByText('Retirer le suivi')).toBeEnabled();
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await filter.uncheck();
  await expect(row).toBeVisible();
  await expect(section).toHaveCount(0);
});

for (const proofs of [true, false])
  test(
    `T29 · a request opened offline is read on return, ${proofs ? 'with' : 'without'} proofs`,
    { tag: '@flow' },
    async ({ page }) => {
      const { consult, dialog, panel, peer, calls, cut, poll } = await start(page, {
        off: proofs ? [] : ['proofs'],
      });
      peer.request('delivered');
      await mine(page);
      await expect(consult).toHaveCount(1);
      cut(true);
      await poll();
      await expect(source(page)).toHaveAccessibleName(/, hors connexion depuis /);
      await consult.click();
      await expect(dialog.getByText('Hors connexion · envoi suspendu')).toBeVisible();
      await expect(panel).toBeVisible();
      // Nothing was read: that is not an empty history.
      await expect(panel.getByText('Aucune demande enregistrée')).toHaveCount(0);
      if (!proofs) await expect(panel.getByText('Demandes existantes non vérifiées')).toBeVisible();
      const before = calls.filter((q) => q.review).length;

      cut(false);
      await page.clock.fastForward(31000);
      await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
      await expect(panel.getByText('Retirer le suivi')).toBeEnabled();
      await expect(panel.getByText('Demandes existantes non vérifiées')).toHaveCount(0);
      expect(calls.filter((q) => q.review).length).toBeGreaterThan(before);
    },
  );

test(
  'T29 · reconnecting while a review reading is in flight retries after it fails',
  { tag: '@flow' },
  async ({ page }) => {
    const { consult, panel, peer, cut, poll, holdRequest } = await start(page, { off: ['proofs'] });
    peer.request('delivered');
    await mine(page);
    await expect(consult).toHaveCount(1);
    const held = holdRequest('review');
    await consult.click();
    await expect.poll(held.waiting).toBe(true);
    // Connection drops and returns before the stalled reading fails.
    cut(true);
    await poll();
    cut(false);
    await page.clock.fastForward(31000);
    held.release('timeout');
    await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
    await expect(panel.getByText('Retirer le suivi')).toBeEnabled();
  },
);

for (const personal of [false, true]) {
  for (const gone of [true, false])
    test(
      `T29 · closing finds the pull request (detail ${personal}) in ${gone ? 'the requests' : 'its row'} when it moved`,
      { tag: '@flow' },
      async ({ page }) => {
        const { state, poll, section, dialog, peer } = await start(page, { prs: gone, personal });
        peer.request('delivered');
        // A neighbour, so that the first control of the list is not the right one.
        peer.request('delivered', { number: 7 });
        await mine(page);
        await expect(section).toContainText('#7');
        const row = page.locator(personal ? 'button[data-pull]' : 'summary', { hasText: 'Affiner les droits' });
        const asked = section.getByRole('button', { name: /#42$/ });
        if (gone) {
          await row.click();
          await page.getByRole('button', { name: 'Voir le résultat' }).click();
        } else await asked.click();
        await expect(dialog).toBeVisible();
        state.prs = !gone;
        await poll();
        await expect(gone ? row : section.getByText('#42')).toHaveCount(0);
        if (!(personal && gone)) await expect(section.getByText('#7')).toHaveCount(1);
        await page.keyboard.press('Escape');
        await expect(dialog).toHaveCount(0);
        if (personal && gone) {
          const back = page.getByRole('region', { name: 'Détail GitHub' }).locator('[data-part=up]');
          await expect(back).toBeFocused();
          await back.click();
          await expect(section.getByText('#7')).toHaveCount(1);
          await expect(asked).toBeVisible();
        } else {
          await expect(gone ? asked : row).toBeFocused();
        }
      },
    );

  test(
    `T29 · closing finds the moved pull request even when the click kept focus on body (detail ${personal})`,
    { tag: '@flow' },
    async ({ page }) => {
      const { state, poll, section, dialog, peer } = await start(page, { prs: true, personal });
      peer.request('delivered');
      peer.request('delivered', { number: 7 });
      await mine(page);
      await expect(section).toContainText('#7');
      const row = page.locator(personal ? 'button[data-pull]' : 'summary', { hasText: 'Affiner les droits' });
      const asked = section.getByRole('button', { name: /#42$/ });
      await row.click();
      // WebKit button clicks can leave document.activeElement on body.
      await page.getByRole('button', { name: 'Voir le résultat' }).evaluate((el) => {
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
      });
      await expect(dialog).toBeVisible();
      state.prs = false;
      await poll();
      await expect(row).toHaveCount(0);
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      if (personal) {
        const back = page.getByRole('region', { name: 'Détail GitHub' }).locator('[data-part=up]');
        await expect(back).toBeFocused();
        await back.click();
        await expect(asked).toBeVisible();
      } else {
        await expect(asked).toBeFocused();
      }
    },
  );
}

for (const [name, history] of [
  ['E11 · an uncertain answer', false],
  ['E14 · an uncertain row found in the history', true],
] as const)
  test(`T29 ${name} keeps its receipt when storage is full`, { tag: '@flow' }, async ({ page }) => {
    const { state, dialog, panel, consult, section, peer } = await start(page, { prs: true });
    await mine(page);
    await page.getByText('Affiner les droits').click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    await dialog.getByText('Demander une review').click();
    await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
    await panel.getByText('Relire la demande').click();
    await expect(panel.getByText('Confirmer l’envoi dans Slack')).toBeVisible();
    await saturate(page);
    peer.sending.unknown = true;
    peer.sending.uncertain = history;
    await panel.getByText('Confirmer l’envoi dans Slack').click();
    await confirm(page, 'Envoyer la demande');
    await expect(panel.locator('strong')).toContainText('Envoi à vérifier');
    await expect(panel.getByText('Consulter le reçu')).toBeEnabled();
    expect(await keys(page)).toContain(prefix + 'pending');
    expect(await keys(page)).not.toContain(prefix + 'known');
    expect(peer.sending.posts).toBe(1);

    state.prs = false;
    state.off = ['dialogue'];
    await page.reload();
    await mine(page);
    await expect(section).toContainText('#42');
    await consult.click();
    // Storage works again: the request is handed over to its mark.
    await expect(panel.getByText('Vérifier dans Slack')).toBeEnabled();
    await expect(panel.getByText('Consulter le reçu')).toHaveCount(0);
    expect(await keys(page)).toContain(prefix + 'known');
    expect(await keys(page)).not.toContain(prefix + 'pending');
  });

for (const full of [false, true])
  test(
    `T29 E12 · closing before the refresh ends keeps the request${full ? ' with full storage' : ''}`,
    { tag: '@flow' },
    async ({ page }) => {
      const { state, chat, dialog, panel, section, peer } = await start(page, { prs: true });
      await mine(page);
      await page.getByText('Affiner les droits').click();
      await page.getByRole('button', { name: 'Voir le résultat' }).click();
      await dialog.getByText('Demander une review').click();
      await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
      await panel.getByText('Relire la demande').click();
      await expect(panel.getByText('Confirmer l’envoi dans Slack')).toBeVisible();
      peer.sending.unknown = true;
      // Answer the confirmation, then never answer the reading that follows it.
      let silent = false;
      const handle = chat.handle;
      chat.handle = (q) => {
        if (silent && q.review?.action === 'detail') return new Promise(() => {}) as never;
        const answer = handle(q);
        if (q.review?.action === 'confirm') silent = true;
        return answer;
      };
      if (full) await saturate(page);
      await panel.getByText('Confirmer l’envoi dans Slack').click();
      await confirm(page, 'Envoyer la demande');
      await expect(panel.locator('strong')).toContainText('Envoi à vérifier');
      await page.keyboard.press('Escape');
      await expect(dialog).toHaveCount(0);
      const saved = await keys(page);
      expect(saved.includes(prefix + 'known')).toBe(!full);
      expect(saved.includes(prefix + 'pending')).toBe(full);
      state.prs = false;
      state.off = ['dialogue'];
      await page.reload();
      await mine(page);
      await expect(section).toContainText('#42');
    },
  );

test(
  'T29 E13 · without conversations only marked requests are listed',
  { tag: '@flow' },
  async ({ page }) => {
    const { section, consult, panel, peer, calls } = await start(page, { off: ['dialogue'] });
    peer.request('delivered');
    peer.request('delivered', { number: 43 });
    await store(page, { [prefix + 'known']: spelled });
    await mine(page);
    await expect(section).toContainText('#42');
    await expect(consult).toHaveCount(1);
    await consult.click();
    await panel.getByText('Retirer le suivi').click();
    await confirm(page, 'Confirmer le retrait');
    await expect(panel.getByRole('status')).toContainText('Suivi retiré');
    expect(calls.filter((q) => q.conversation)).toEqual([]);
    expect(calls.filter((q) => q.review?.action === 'revoke')).toHaveLength(1);
  },
);

test('T29 · the mark follows the last request', { tag: '@flow' }, async ({ page }) => {
  const { dialog, panel, send } = await invitation(page);
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.getByText('Retirer le suivi')).toBeEnabled();
  expect(await keys(page)).toContain(prefix + 'known');
  await panel.getByText('Retirer le suivi').click();
  await confirm(page, 'Confirmer le retrait');
  await expect(panel.getByRole('status')).toContainText('Suivi retiré');
  await expect(dialog.getByText('Vérification en cours…')).toHaveCount(0);
  expect(await keys(page)).not.toContain(prefix + 'known');
});
