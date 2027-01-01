import { expect, test, type Page } from '@playwright/test';
import type { DecidedItem, Watch } from '../src/dialogue';
import { cause, day, name as subjectName, night, now, portal, search, type Subject } from './beside';
import { goBack, pocket, small, unfit } from './phone';
import {
  about,
  faint,
  filled,
  find,
  headline,
  here,
  journal,
  machine,
  plus,
  poll,
  scrolls,
  seedMessages,
  shapes,
  tinted,
  unmarked,
  visit,
} from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const minute = 60_000;
const pane = (page: Page) => page.locator('[data-part=chief-page]');
const title = (page: Page) => pane(page).getByRole('heading', { level: 1 });
const section = (page: Page, name: 'Tranché' | 'Surveillé' | 'Te prévient') =>
  pane(page).getByRole('region', { name, exact: true });
const today = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });
const field = (page: Page) => page.locator('#main-pane [data-part=composer] textarea');

const sampleWatch = (override: Partial<Watch> = {}): Watch => ({
  conversation: 'thread:t1',
  thread: 't1',
  label: 'portail/reparer-la-ci',
  deadline: now + 25 * minute,
  source: 'Ticket CI-42',
  action: 'Prévenir l’équipe',
  checked: now - minute,
  success: now - minute,
  state: 'active',
  alert: null,
  ...override,
});

const settledItem = (n: number, override: Partial<DecidedItem> = {}): DecidedItem => ({
  id: `dec-${n}`,
  at: new Date(now - (120 + n) * minute).toISOString(),
  by: 'chief',
  thread: 't2',
  asker: 'portail/filtres-de-recherche',
  question: `Question tranchée ${n} ?`,
  answer: `Réponse ${n}.`,
  why: null,
  ...override,
});

type StartOptions = {
  watches?: Watch[];
  decided?: { proposals: number; items: DecidedItem[] } | null;
  quiet?: boolean;
  reviewPhase?: string;
  subjects?: Subject[];
  prepare?: NonNullable<Parameters<typeof day>[1]['prepare']>;
  adjust?: NonNullable<Parameters<typeof day>[1]['adjust']>;
};

async function start(page: Page, opts: StartOptions = {}) {
  const base = night();
  const watches = opts.watches ?? [
    sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement', deadline: now - 10 * minute, source: 'Rotation' }),
    sampleWatch({ conversation: 'thread:w2', thread: 'w2', label: 'ci-de-clients', deadline: null, source: null, action: null }),
  ];
  const decided =
    opts.decided === null
      ? undefined
      : (opts.decided ?? {
          proposals: 2,
          items: [
            settledItem(1, { question: 'Garder l’ordre des colonnes ?', answer: 'Oui', why: 'Conforme aux autres écrans.' }),
            settledItem(2, { by: 'coordinator', question: 'Afficher le samedi et le dimanche ?', answer: 'Oui, comme les autres calendriers' }),
            settledItem(3, { thread: null, asker: null, by: 'specialist', question: 'Refuser les images de plus de 5 Mo ?', answer: 'Oui, avec un message' }),
          ],
        });
  const rig = await day(page, {
    subjects: opts.subjects ?? [{ ...portal, state: 'working' }, { ...search }],
    asks: [{ ...cause, minutes: 45 }],
    moved: opts.decided === null ? undefined : base.moved,
    decided: decided ?? { proposals: 0, items: [] },
    today: true,
    adjust: opts.adjust,
    prepare(chat) {
      if (opts.decided === null) chat.state.decided = undefined;
      if (opts.quiet) chat.state.quiet = true;
      for (const w of watches) chat.watches.push({ ...w });
      if (opts.reviewPhase) {
        chat.proofs.request('delivered');
        chat.proofs.follow(opts.reviewPhase);
      }
      opts.prepare?.(chat);
    },
  });
  const calls = journal(rig.chat);
  return {
    ...rig,
    calls,
    watchChanges: () => calls.filter((q) => q.watch).map((q) => q.watch!.change),
  };
}

async function openFromHeader(page: Page) {
  await page.locator('[data-part=open-chief-page]').click();
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
}

test('The page « Ce qu’il fait pour toi » opens from the Chief header, the + menu and search, and closes back to the day', { tag: '@flow' }, async ({ page }) => {
  await start(page);
  await openFromHeader(page);
  await expect(title(page)).toBeFocused();
  await expect(here(page)).toHaveText('Le Chief');
  await expect(page.locator('[data-part=open-chief-page]')).toHaveCount(0);
  await expect(headline(page)).toHaveText('Le Chief');

  // Escape returns to the day.
  await page.keyboard.press('Escape');
  await expect(today(page)).toBeVisible();
  await expect(pane(page)).toHaveCount(0);

  // Reachable from the + menu of the Chief composer.
  await (await plus(page)).getByRole('menuitem', { name: 'Ce qu’il fait pour toi' }).click();
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await expect(title(page)).toBeFocused();

  // Tab close returns to the day.
  await page.getByRole('button', { name: 'Fermer, revenir à la journée' }).click();
  await expect(today(page)).toBeVisible();

  // Reachable from Ctrl+K search.
  await find(page, 'Ce qu’il fait');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await expect(title(page)).toBeFocused();

  // Pressing 0 returns to the day.
  await page.keyboard.press('0');
  await expect(today(page)).toBeVisible();
});

test('Opening from search while a pending message is held back checks nothing by itself', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest, calls } = await start(page);
  seedMessages(chat, 2);
  chat.state.failAck = true;
  const op = holdRequest('operation');
  await field(page).fill('Vérifie les tests');
  await field(page).press('Enter');
  await expect.poll(op.waiting).toBe(true);
  await visit(page, 'Mes PR');
  op.release('timeout');
  const before = calls.filter((q) => q.operation).length;

  await find(page, 'Ce qu’il fait');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await poll(page);
  expect(calls.filter((q) => q.operation).length).toBe(before);
  await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
});

test('Tranché shows settled decisions with fold, attribution, proposals and Revenir dessus draft without sending', { tag: '@flow' }, async ({ page }) => {
  const items = [
    settledItem(1, { thread: 't2', asker: 'portail/filtres-de-recherche', question: 'Garder l’ordre des colonnes ?', answer: 'Oui', why: 'Conforme aux autres écrans.' }),
    settledItem(2, { thread: 'gone', asker: 'portail/factures', by: 'coordinator', question: 'Masquer le double ?', answer: 'Masquer, rien n’est supprimé' }),
    settledItem(3, { thread: null, asker: null, by: 'specialist', question: 'Limiter à 5 Mo ?', answer: 'Oui, avec un message' }),
    settledItem(4, { thread: 't2', question: 'Trier par date ?', answer: 'Oui' }),
    settledItem(5, { thread: 't2', question: 'Afficher les totaux ?', answer: 'Oui' }),
    settledItem(6, { thread: 't2', question: 'Exporter en UTF-8 ?', answer: 'Oui, avec BOM' }),
  ];
  const { calls } = await start(page, { decided: { proposals: 3, items } });
  await openFromHeader(page);
  const decided = section(page, 'Tranché');
  await expect(decided.getByRole('listitem')).toHaveCount(4);
  await expect(decided).toContainText('Conforme aux autres écrans.');
  await expect(decided).toContainText('Son coordinateur a répondu.');
  await expect(decided).toContainText('Un spécialiste a répondu.');
  await expect(decided).toContainText('J’ai aussi trié trois propositions.');
  // A question with no agent has no Revenir dessus button.
  await expect(decided.getByRole('listitem').nth(2).getByRole('button', { name: 'Revenir dessus' })).toHaveCount(0);

  // Unfold the rest and focus the first newly revealed row.
  await decided.getByRole('button', { name: '2 autres' }).click();
  await expect(decided.getByRole('listitem')).toHaveCount(6);
  await expect(decided.getByRole('listitem').nth(4)).toBeFocused();

  // Revenir dessus on an unreachable/gone agent stays on the page and drafts a message to the Chief.
  const goneBtn = decided.getByRole('listitem').nth(1).getByRole('button', { name: 'Revenir dessus' });
  await goneBtn.click();
  await expect(pane(page)).toBeVisible();
  await expect(about(page)).toContainText('Masquer le double ?');
  await expect(about(page)).toContainText('Son agent n’est plus joignable.');
  await expect(field(page)).toHaveValue('Finalement, ');
  await expect(field(page)).toBeFocused();
  expect(calls.filter((q) => q.message || q['agent-message'])).toEqual([]);

  // Revenir dessus on a live agent opens its page with a draft and Escape returns to Ce qu’il fait pour toi.
  await decided.getByRole('listitem').nth(0).getByRole('button', { name: 'Revenir dessus' }).click();
  await expect(subjectName(page)).toContainText('Nora');
  await expect(page.locator('#side-pane textarea')).toHaveValue('Finalement, ');
  expect(calls.filter((q) => q.message || q['agent-message'])).toEqual([]);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
});

test('Surveillé shows watch states, disambiguated names, review follow-ups and stops after confirmation only', { tag: '@flow' }, async ({ page }) => {
  const { watchChanges, chat } = await start(page, {
    watches: [
      sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement', deadline: now - 10 * minute, source: 'Rotation', alert: 'unknown' }),
      sampleWatch({ conversation: 'thread:w2', thread: 'w2', label: 'suivi-manquant', state: 'missing', deadline: null, source: null, action: null }),
      sampleWatch({ conversation: 'thread:w3', thread: 'w3', label: 'en-attente-silence', deadline: now + 20 * minute, source: 'Ticket', alert: null }),
    ],
    reviewPhase: 'phase-inconnue',
  });
  await openFromHeader(page);
  const watched = section(page, 'Surveillé');
  const rows = watched.locator('[data-part=chief-watch]');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0)).toContainText('Échéance dépassée');
  await expect(rows.nth(0)).toContainText('Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.');
  await expect(rows.nth(1)).toContainText('Suivi à vérifier · Mission introuvable dans Fleet');
  await expect(rows.nth(2)).toContainText('Aucune alerte avant l’échéance.');
  // No postpone/snooze action is ever offered.
  await expect(watched).not.toContainText(/reporter|plus tard|en sommeil/i);
  // Unknown review phase stays visible with warning.
  await expect(watched.locator('[data-part=followup] [data-tone=warning]')).toHaveText('État du suivi à vérifier.');

  // Cancelling stop does nothing.
  await rows.nth(0).getByRole('button', { name: 'Arrêter…' }).click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('La mission continue. Aucun suivi ne reprend tout seul.');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  await expect(dialog).toHaveCount(0);
  expect(watchChanges()).toEqual([]);

  // Confirming stop (even with double click) sends once, removes row, syncs with Tracking, and keeps focus inside section.
  await rows.nth(0).getByRole('button', { name: 'Arrêter…' }).click();
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).dblclick();
  await expect(rows).toHaveCount(2);
  expect(watchChanges()).toEqual([{ kind: 'stop', conversation: 'thread:w1' }]);
  await expect(rows.nth(0).getByRole('button', { name: 'Arrêter…' })).toBeFocused();
  // Tracking in Conversation right beside reflects the stop immediately.
  expect(chat.watches).toHaveLength(2);
  await expect(page.locator('[data-part=tracking] > summary')).not.toContainText('Envoi d’alerte à vérifier');
});

test('Stopping a watch that fails shows the failure in the dialog and keeps the watch', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement' })],
  });
  await openFromHeader(page);
  const orig = chat.handle;
  chat.handle = (q) => (q.watch ? Promise.reject('rejected') : orig(q));

  const watched = section(page, 'Surveillé');
  await watched.getByRole('button', { name: 'Arrêter…' }).click();
  const dialog = page.getByRole('alertdialog');
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect(dialog).toContainText('Arrêt du suivi refusé.');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  await expect(watched.locator('[data-part=chief-watch]')).toHaveCount(1);
});

test('Te prévient toggles coordinated silence, guards against failure, and syncs with Tracking', { tag: '@flow' }, async ({ page }) => {
  const { watchChanges, chat, holdRequest, state } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'en-attente-silence', deadline: now + 20 * minute })],
  });
  await openFromHeader(page);
  const alerts = section(page, 'Te prévient');
  const box = alerts.getByRole('checkbox', { name: 'Silence coordonné avec Herdr et Slack' });
  await expect(box).not.toBeChecked();
  await expect(section(page, 'Surveillé')).toContainText('Aucune alerte avant l’échéance.');

  const held = holdRequest('watch');
  await box.click();
  await expect.poll(held.waiting).toBe(true);
  await expect(box).toBeDisabled();
  held.pass();
  await expect(box).toBeChecked();
  await expect(section(page, 'Surveillé')).not.toContainText('Aucune alerte avant l’échéance.');
  expect(watchChanges()).toEqual([{ kind: 'policy', quiet: true }]);

  // Refusal keeps checkbox at real state and shows error inline.
  const orig = chat.handle;
  chat.handle = (q) => (q.watch ? Promise.reject('rejected') : orig(q));
  await box.click();
  await expect(alerts.getByRole('alert')).toContainText('Réglage refusé.');
  await expect(box).toBeChecked();
  chat.handle = orig;

  // Offline disables controls and warns on active watches without losing the page.
  state.offline = true;
  await poll(page);
  await expect(box).toBeDisabled();
  await expect(section(page, 'Surveillé')).toContainText('Suivi actif au dernier état reçu.');
  await expect(section(page, 'Surveillé').getByRole('button', { name: 'Arrêter…' })).toBeDisabled();
});

test('Conversation draft, queue, scroll position and older turns survive moving to and from « Ce qu’il fait pour toi »', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  const { chat, holdRequest } = await start(page);
  seedMessages(chat, 24);
  await poll(page);

  const main = page.locator('#main-pane main');
  await expect(main).toContainText('Tour 23');
  // Load older turns and scroll up into them.
  await main.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(main.getByText('Tour 2', { exact: true })).toBeVisible();
  await scrolls(main, 120);
  const topBefore = await main.evaluate((el) => el.scrollTop);

  // Move to « Ce qu’il fait pour toi » and back: older page and scroll survive.
  await openFromHeader(page);
  await expect(main.getByText('Tour 2', { exact: true })).toBeVisible();
  await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(topBefore);

  // Return to latest turns, type a draft and queue a message during a pending turn.
  await main.getByRole('button', { name: 'Messages suivants' }).click();
  await expect(field(page)).toBeVisible();
  chat.turns.push({
    operation: 'op-live',
    conversation: 'global',
    previous: 24,
    seq: 25,
    message: 'En cours',
    recipient: 'chief',
    sent: now,
    state: 'pending',
    reply: null,
    finished: null,
  });
  await poll(page);
  const opWait = holdRequest('operation');
  await field(page).fill('Message en file');
  await field(page).press('Enter');
  await expect(page.locator('#main-pane')).toContainText('Un message partira ensuite.');
  await field(page).fill('Brouillon gardé');

  // Move away to Aujourd’hui, Machine, and back to Ce qu’il fait pour toi.
  await visit(page, 'Aujourd’hui');
  await expect(today(page)).toBeVisible();
  await expect(field(page)).toHaveValue('Brouillon gardé');
  await machine(page);
  await expect(field(page)).toHaveValue('Brouillon gardé');
  await openFromHeader(page);
  await expect(field(page)).toHaveValue('Brouillon gardé');
  await expect(page.locator('#main-pane')).toContainText('Un message partira ensuite.');
  opWait.pass();
});

test('Empty and older-daemon states stay truthful without claiming nothing happened', { tag: '@component' }, async ({ page }) => {
  await start(page, { watches: [], decided: null });
  await openFromHeader(page);
  await expect(section(page, 'Tranché')).toContainText('Ce Fleet ne détaille pas les questions tranchées.');
  await expect(section(page, 'Surveillé')).toContainText('Aucun suivi en cours.');
  await expect(section(page, 'Te prévient').getByRole('checkbox')).not.toBeChecked();
});

test.describe('Phone', () => {
  test.use(small);

  test('On a phone upright and sideways, the page is reachable from + menu, Back works and touch targets fit', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await start(page);
    await (await plus(page)).getByRole('menuitem', { name: 'Ce qu’il fait pour toi' }).tap();
    await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
    await expect(here(page)).toHaveText('Le Chief');
    expect(await unfit(page)).toEqual([]);
    await goBack(page);
    await expect(today(page)).toBeVisible();

    await page.setViewportSize({ width: 844, height: 390 });
    await openFromHeader(page);
    await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
    expect(await unfit(page)).toEqual([]);
  });
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`Design and contrast checks hold across desk and phone widths in ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await start(page);
    await openFromHeader(page);
    for (const [width, height] of [[1440, 900], [1024, 768], [390, 844], [844, 390]] as const) {
      await page.setViewportSize({ width, height });
      await expect(title(page)).toBeVisible();
      expect(await faint(page, 'texts'), `${width}x${height}`).toEqual([]);
      expect(await shapes(page), `${width}x${height}`).toEqual([]);
      expect(await tinted(page), `${width}x${height}`).toEqual([]);
      expect(await unmarked(page), `${width}x${height}`).toEqual([]);
      expect(await filled(page), `${width}x${height}`).toEqual([]);
      const overflow = await pane(page).evaluate((el) =>
        [el, ...el.querySelectorAll('*')]
          .filter((x) => x.scrollWidth > x.clientWidth + 1 && x.clientWidth > 0)
          .map((x) => x.tagName),
      );
      expect(overflow, `${width}x${height}`).toEqual([]);
    }
  });
