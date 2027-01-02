import { expect, test, type Page } from '@playwright/test';
import type { DecidedItem, Watch } from '../src/dialogue';
import { cause, day, name as subjectName, night, now, portal, search, type Subject } from './beside';
import { order } from './factory';
import { enlarge, goBack, pocket, small, unfit } from './phone';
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
  // Daemon returns decided items oldest-first (questions.rs:683).
  at: new Date(now - (180 - n * 10) * minute).toISOString(),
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
  await expect(page.locator('[data-part=opening] h1')).toHaveText('Le Chief');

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
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  op.release('timeout');
  const before = calls.filter((q) => q.operation).length;

  await find(page, 'Ce qu’il fait');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await poll(page);
  expect(calls.filter((q) => q.operation).length).toBe(before);
  await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
});

test('Tranché shows newest settled decisions first, with fold, attribution, proposals, Revenir dessus focus return and offline staleness', { tag: '@flow' }, async ({ page }) => {
  // Oldest (1) to newest (6), matching daemon questions.rs:683.
  const items = [
    settledItem(1, { thread: 't2', question: 'Exporter en UTF-8 ?', answer: 'Oui, avec BOM' }),
    settledItem(2, { thread: 't2', question: 'Afficher les totaux ?', answer: 'Oui' }),
    settledItem(3, { thread: 't2', question: 'Trier par date ?', answer: 'Oui' }),
    settledItem(4, { thread: null, asker: null, by: 'specialist', question: 'Limiter à 5 Mo ?', answer: 'Oui, avec un message' }),
    settledItem(5, { thread: 'gone', asker: 'portail/factures', by: 'coordinator', question: 'Masquer le double ?', answer: 'Masquer, rien n’est supprimé' }),
    settledItem(6, { thread: 't2', asker: 'portail/filtres-de-recherche', question: 'Garder l’ordre des colonnes ?', answer: 'Oui', why: 'Conforme aux autres écrans.' }),
  ];
  const { calls, state } = await start(page, { decided: { proposals: 3, items } });
  await openFromHeader(page);
  const decided = section(page, 'Tranché');
  const rows = decided.getByRole('listitem');
  await expect(rows).toHaveCount(4);
  // Newest 4 shown first: 6, 5, 4, 3.
  await expect(rows.nth(0)).toContainText('Garder l’ordre des colonnes ?');
  await expect(rows.nth(1)).toContainText('Masquer le double ?');
  await expect(rows.nth(2)).toContainText('Limiter à 5 Mo ?');
  await expect(rows.nth(3)).toContainText('Trier par date ?');
  await expect(decided).toContainText('Conforme aux autres écrans.');
  await expect(decided).toContainText('Son coordinateur a répondu.');
  await expect(decided).toContainText('Un spécialiste a répondu.');
  await expect(decided).toContainText('J’ai aussi trié trois propositions.');
  // A question with no agent has no Revenir dessus button.
  await expect(rows.nth(2).getByRole('button', { name: 'Revenir dessus' })).toHaveCount(0);

  // Unfold the rest and focus the first newly revealed row (dec-2).
  await decided.getByRole('button', { name: '2 autres' }).click();
  await expect(rows).toHaveCount(6);
  await expect(rows.nth(4)).toContainText('Afficher les totaux ?');
  await expect(rows.nth(5)).toContainText('Exporter en UTF-8 ?');
  await expect(rows.nth(4)).toBeFocused();

  // Revenir dessus on an unreachable/gone agent stays on the page and drafts a message to the Chief.
  await rows.nth(1).getByRole('button', { name: 'Revenir dessus' }).click();
  await expect(pane(page)).toBeVisible();
  await expect(about(page)).toContainText('Masquer le double ?');
  await expect(about(page)).toContainText('Son agent n’est plus joignable.');
  await expect(field(page)).toHaveValue('Finalement, ');
  await expect(field(page)).toBeFocused();
  expect(calls.filter((q) => q.message || q['agent-message'])).toEqual([]);

  // Revenir dessus on a live agent opens its page with a draft; Escape returns to Ce qu’il fait pour toi with focus on the row.
  const firstBtn = rows.nth(0).getByRole('button', { name: 'Revenir dessus' });
  await firstBtn.click();
  await expect(subjectName(page)).toContainText('Nora');
  await expect(page.locator('#side-pane textarea')).toHaveValue('Finalement, ');
  expect(calls.filter((q) => q.message || q['agent-message'])).toEqual([]);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await expect(rows.nth(0).getByRole('button', { name: 'Revenir dessus' })).toBeFocused();

  // Offline marks Tranché with a staleness date.
  state.offline = true;
  await poll(page);
  await expect(decided.locator('[data-tone=warning]')).toContainText('Relevé jusqu’à');
});

test('Surveillé shows watch states, named stop buttons, uniform stop style, inherited time size and stops after confirmation only', { tag: '@flow' }, async ({ page }) => {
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
  // Each stop button carries its watch name in its accessible name and shares one visual variant.
  const stop0 = rows.nth(0).getByRole('button', { name: /Arrêter.*Cl[eé] de paiement/i });
  const stop2 = rows.nth(2).getByRole('button', { name: /Arrêter.*En attente silence/i });
  await expect(stop0).toBeVisible();
  await expect(stop2).toBeVisible();
  const variants = await rows.locator('[data-watch-stop]').evaluateAll((els) => [...new Set(els.map((el) => el.getAttribute('data-variant')))]);
  expect(variants).toHaveLength(1);
  // Time inside .fact inherits the 12.5px fact font size (not global 14px).
  const sizes = await rows.nth(0).locator('.fact').evaluate((fact) => {
    const t = fact.querySelector('time')!;
    return { fact: parseFloat(getComputedStyle(fact).fontSize), time: parseFloat(getComputedStyle(t).fontSize) };
  });
  expect(sizes.time).toBeCloseTo(sizes.fact, 1);
  // No postpone/snooze action is ever offered.
  await expect(watched).not.toContainText(/reporter|plus tard|en sommeil/i);
  // Unknown review phase stays visible with warning.
  await expect(watched.locator('[data-part=followup] [data-tone=warning]')).toHaveText('État du suivi à vérifier.');

  // Cancelling stop does nothing.
  await stop0.click();
  const dialog = page.getByRole('alertdialog');
  await expect(dialog).toContainText('La mission continue. Aucun suivi ne reprend tout seul.');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  await expect(dialog).toHaveCount(0);
  expect(watchChanges()).toEqual([]);

  // Confirming stop (even with double click) sends once, removes row, syncs with Tracking, and keeps focus inside section.
  await stop0.click();
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).dblclick();
  await expect(rows).toHaveCount(2);
  expect(watchChanges()).toEqual([{ kind: 'stop', conversation: 'thread:w1' }]);
  await expect(rows.nth(0).locator('[data-watch-stop]')).toBeFocused();
  // Tracking in Conversation right beside reflects the stop immediately.
  expect(chat.watches).toHaveLength(2);
  await expect(page.locator('[data-part=tracking] > summary')).not.toContainText('Envoi d’alerte à vérifier');
});

test('Stopping a watch that fails shows refusal in dialog; lost response closes dialog and clears warning once watch leaves', { tag: '@flow' }, async ({ page }) => {
  const { chat, calls } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement' })],
  });
  await openFromHeader(page);
  const orig = chat.handle;
  chat.handle = (q) => (q.watch ? Promise.reject('rejected') : orig(q));

  const watched = section(page, 'Surveillé');
  await watched.locator('[data-watch-stop]').click();
  const dialog = page.getByRole('alertdialog');
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect(dialog).toContainText('Arrêt du suivi refusé.');
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  await expect(watched.locator('[data-part=chief-watch]')).toHaveCount(1);

  // Lost response: dialog closes instead of covering the page or re-sending, shows inline warning, and clears once watch is gone.
  let lostStopCalls = 0;
  chat.handle = (q) => {
    if (q.watch) {
      lostStopCalls++;
      return Promise.reject('timeout');
    }
    return orig(q);
  };
  await watched.locator('[data-watch-stop]').click();
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(watched.getByRole('alert')).toContainText('Modification à vérifier');
  expect(lostStopCalls).toBe(1);

  // On next poll the watch has actually left on the daemon: warning clears automatically.
  chat.handle = orig;
  chat.watches.length = 0;
  await poll(page);
  await expect(watched.locator('[data-part=chief-watch]')).toHaveCount(0);
  await expect(watched.getByRole('alert')).toHaveCount(0);
});

test('Te prévient toggles coordinated silence, keeps focus, reports accurate Tout de suite copy, and syncs with Tracking', { tag: '@flow' }, async ({ page }) => {
  const { watchChanges, chat, holdRequest, state } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'en-attente-silence', deadline: now + 20 * minute })],
  });
  await openFromHeader(page);
  const alerts = section(page, 'Te prévient');
  const box = alerts.getByRole('checkbox', { name: /Silence coordonné avec Herdr et Slack.*désactivé/i });
  await expect(box).not.toBeChecked();
  await expect(alerts).not.toContainText('échéances à risque');
  await expect(section(page, 'Surveillé')).toContainText('Aucune alerte avant l’échéance.');

  const held = holdRequest('watch');
  await box.focus();
  await page.keyboard.press('Space');
  await expect.poll(held.waiting).toBe(true);
  await expect(box).toHaveAttribute('aria-disabled', 'true');
  // Focus stays on the control while saving, never falling to body.
  await expect(box).toBeFocused();
  held.pass();
  const checkedBox = alerts.getByRole('checkbox', { name: /Silence coordonné avec Herdr et Slack.*activé/i });
  await expect(checkedBox).toBeChecked();
  await expect(checkedBox).toBeFocused();
  await expect(alerts).toContainText('échéances à risque');
  await expect(section(page, 'Surveillé')).not.toContainText('Aucune alerte avant l’échéance.');
  expect(watchChanges()).toEqual([{ kind: 'policy', quiet: true }]);

  // Refusal keeps checkbox at real state, keeps focus, and shows error inline.
  const orig = chat.handle;
  chat.handle = (q) => (q.watch ? Promise.reject('rejected') : orig(q));
  await checkedBox.click();
  await expect(alerts.getByRole('alert')).toContainText('Réglage refusé.');
  await expect(checkedBox).toBeChecked();
  await expect(checkedBox).toBeFocused();
  chat.handle = orig;

  // Offline disables controls and warns on active watches without losing the page.
  state.offline = true;
  await poll(page);
  await expect(checkedBox).toBeDisabled();
  await expect(section(page, 'Surveillé')).toContainText('Suivi actif au dernier état reçu.');
  await expect(section(page, 'Surveillé').locator('[data-watch-stop]')).toBeDisabled();
});

test('Watch change during an in-flight conversation read does not stall polling', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, calls } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement' })],
  });
  await openFromHeader(page);
  const conv = holdRequest('conversation');
  await poll(page);
  await expect.poll(conv.waiting).toBe(true);

  // Change policy while the conversation read is still in flight.
  await section(page, 'Te prévient').getByRole('checkbox').click();
  await expect(section(page, 'Te prévient').getByRole('checkbox')).toBeChecked();
  conv.pass();

  // Subsequent polls must keep reading the conversation (6 polls -> 6 reads, not 0).
  let reads = calls.filter((q) => q.conversation).length;
  for (let i = 0; i < 6; i++) {
    await poll(page);
    await expect.poll(() => calls.filter((q) => q.conversation).length).toBeGreaterThan(reads);
    reads = calls.filter((q) => q.conversation).length;
  }
});

test('A leaving watch never pulls the silence toggle under a resting pointer or takes a click within 300 ms', { tag: '@flow' }, async ({ page }) => {
  const { chat, watchChanges } = await start(page, {
    watches: [
      sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement', deadline: null, source: null, action: null }),
      sampleWatch({ conversation: 'thread:w2', thread: 'w2', label: 'ci-de-clients', deadline: null, source: null, action: null }),
    ],
  });
  await openFromHeader(page);
  const watched = section(page, 'Surveillé');
  const alerts = section(page, 'Te prévient');
  const silence = alerts.getByRole('checkbox');

  // 1. Hand resting on the second watch's stop button: first watch leaves remotely -> second watch stays under the pointer!
  const stop2 = watched.locator('[data-watch-stop="thread:w2"]');
  const box2 = (await stop2.boundingBox())!;
  await page.mouse.move(box2.x + box2.width / 2, box2.y + box2.height / 2);
  chat.watches.splice(0, 1);
  await poll(page);
  await page.mouse.click(box2.x + box2.width / 2, box2.y + box2.height / 2);
  await expect(page.getByRole('alertdialog')).toContainText('Ci de clients');
  await page.getByRole('alertdialog').getByRole('button', { name: 'Annuler' }).click();
  expect(watchChanges()).toEqual([]);

  // 2. Hand resting on the last watch's stop button: last watch leaves remotely -> silence toggle does NOT slide under the pointer!
  await page.mouse.move(0, 0);
  await expect(watched.locator('[data-part=chief-watch]')).toHaveCount(1);
  const lastStop = watched.locator('[data-watch-stop="thread:w2"]');
  const lastBox = (await lastStop.boundingBox())!;
  const silenceTopBefore = (await silence.boundingBox())!.y;
  await page.mouse.move(lastBox.x + lastBox.width / 2, lastBox.y + lastBox.height / 2);
  chat.watches.length = 0;
  await poll(page);
  const silenceTopAfter = (await silence.boundingBox())!.y;
  expect(silenceTopAfter).toBeGreaterThanOrEqual(silenceTopBefore - 2);
  await page.mouse.click(lastBox.x + lastBox.width / 2, lastBox.y + lastBox.height / 2);
  await expect(silence).not.toBeChecked();
  expect(watchChanges()).toEqual([]);
});

test('A decision that comes never puts another question under the pointer', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { decided: { proposals: 0, items: [settledItem(1), settledItem(2)] } });
  await openFromHeader(page);
  const settled = section(page, 'Tranché');
  const rows = settled.locator('[data-decided]');
  const back = settled.locator('[data-decided=dec-2]').getByRole('button', { name: 'Revenir dessus' });
  const { x, y, width, height } = (await back.boundingBox())!;
  const at = [x + width / 2, y + height / 2] as const;
  await page.mouse.move(...at);
  chat.state.decided = { proposals: 1, items: [settledItem(1), settledItem(2), settledItem(3)] };
  await poll(page);
  // The words under the list tell that the new reading is there.
  await expect(settled).toContainText('J’ai aussi trié');
  await expect(rows).toHaveCount(2);
  await page.mouse.click(...at);
  await expect(page.locator('#side-pane')).toContainText('Question tranchée 2');
  await expect(page.locator('#side-pane')).not.toContainText('Question tranchée 3');
  await page.mouse.move(0, 0);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(rows).toHaveCount(3);
  await expect(rows.first()).toContainText('Question tranchée 3');
});

test('While a message leaves, the silence and the stops wait for it in sight', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, watchChanges } = await start(page);
  await openFromHeader(page);
  const silence = section(page, 'Te prévient').getByRole('checkbox');
  const stops = section(page, 'Surveillé').locator('[data-watch-stop]');
  const sent = holdRequest('message');
  await field(page).fill('Où en es-tu ?');
  await field(page).press('Enter');
  await expect.poll(sent.calls).toBe(1);
  await expect(silence).toBeDisabled();
  await expect(stops.first()).toBeDisabled();
  sent.pass();
  await expect(silence).toBeEnabled();
  await silence.click();
  await expect(silence).toBeChecked();
  expect(watchChanges()).toEqual([{ kind: 'policy', quiet: true }]);
});

test('300 ms arrival guard drops a pointer click on silence right after a watch disappears without hover', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, watchChanges } = await start(page, {
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement', deadline: null, source: null, action: null })],
  });
  await openFromHeader(page);
  const silence = section(page, 'Te prévient').getByRole('checkbox');
  /** The mouse alone: `click` first waits for the button to keep still, and the clock no longer runs. */
  const press = async () => {
    const { x, y, width, height } = (await silence.boundingBox())!;
    await page.mouse.click(x + width / 2, y + height / 2);
  };
  await page.mouse.move(0, 0);
  // A busy machine can take more than 300 ms to make the first press.
  await page.clock.pauseAt((await page.evaluate(() => Date.now())) + 1000);
  chat.watches.length = 0;
  await poll(page);
  await expect(section(page, 'Surveillé').locator('[data-part=chief-watch]')).toHaveCount(0);

  // Immediate pointer click (< 300 ms) is dropped.
  await press();
  await expect(silence).not.toBeChecked();
  expect(watchChanges()).toEqual([]);

  // After 300 ms, a pointer click toggles silence normally.
  await page.clock.runFor(350);
  await press();
  await expect(silence).toBeChecked();
  expect(watchChanges()).toEqual([{ kind: 'policy', quiet: true }]);
});

test('After sending a message and 31 min away, Tranché matches the Chief link instead of showing empty', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const items = [
    settledItem(1, { question: 'Garder le cache ?', answer: 'Oui' }),
    settledItem(2, { question: 'Compresser le CSV ?', answer: 'Non' }),
  ];
  const { chat } = await start(page, { decided: { proposals: 0, items } });
  // Chief says it settled two questions in the conversation.
  const main = page.locator('#main-pane');
  await expect(main).toContainText('J’ai tranché deux questions pour toi.');

  // Owner sends a message (marks the reading on the daemon).
  await field(page).fill('Merci');
  await field(page).press('Enter');
  await expect(main).toContainText('Merci');

  // 31 minutes pass with no new decisions on the daemon.
  chat.state.decided = { proposals: 0, items: [] };
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward('31:00');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await poll(page);

  // Chief's message still links those two questions, and Ce qu'il fait pour toi shows the exact same two.
  await expect(main).toContainText('J’ai tranché deux questions pour toi.');
  await openFromHeader(page);
  const decided = section(page, 'Tranché');
  await expect(decided.getByRole('listitem')).toHaveCount(2);
  await expect(decided).toContainText('Compresser le CSV ?');
  await expect(decided).toContainText('Garder le cache ?');
  await expect(decided).not.toContainText('Aucune question tranchée');
});

test('From Ce qu’il fait pour toi, following an order link in the Chief conversation returns here on Escape and Back', { tag: '@flow' }, async ({ page }) => {
  await pocket(page);
  await start(page, {
    prepare(chat) {
      Object.assign(chat.factory, {
        enabled: true,
        acts: true,
        projects: ['portail'],
        orders: [order('dark', 'reviewing', now, { title: 'Thème sombre' })],
      });
      seedMessages(chat, 1);
      chat.turns[0].reply = 'Regarde `dark` qui attend ta relecture.';
    },
  });
  await openFromHeader(page);
  const link = page.locator('#main-pane').getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' });
  await link.click();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');

  // Same route with Back (history.back): returns to Ce qu'il fait pour toi, then to the day.
  await link.click();
  await expect(page.getByRole('heading', { level: 1, name: 'Thème sombre' })).toBeVisible();
  await goBack(page);
  await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
  await goBack(page);
  await expect(today(page)).toBeVisible();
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
    await goBack(page);
    await expect(today(page)).toBeVisible();
  });

  test('At 320 px width with 200% text, Ce qu’il fait pour toi does not overflow horizontally', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await page.setViewportSize({ width: 320, height: 640 });
    await start(page);
    await (await plus(page)).getByRole('menuitem', { name: 'Ce qu’il fait pour toi' }).tap();
    await expect(title(page)).toHaveText('Ce qu’il fait pour toi');
    await page.evaluate(() => {
      document.documentElement.style.fontSize = '200%';
    });
    const overflow = await pane(page).evaluate((el) =>
      [el, ...el.querySelectorAll('*')]
        .filter((x) => x.scrollWidth > x.clientWidth + 1 && x.clientWidth > 0)
        .map((x) => `${x.tagName}.${x.className}`),
    );
    expect(overflow).toEqual([]);
    await page.evaluate(() => {
      document.documentElement.style.fontSize = '';
    });
    await enlarge(page, 2);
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

test('Held lists count arrivals, action buttons match widths, and stopping a watch does not mark silence as saving', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await start(page, {
    decided: { proposals: 0, items: [settledItem(1), settledItem(2)] },
    watches: [sampleWatch({ conversation: 'thread:w1', thread: 'w1', label: 'cle-de-paiement' })],
  });
  await openFromHeader(page);
  const decided = section(page, 'Tranché');
  const watched = section(page, 'Surveillé');
  const alerts = section(page, 'Te prévient');

  // 1. « Revenir dessus » and « Arrêter… » share the same width.
  const revisitW = (await decided.getByRole('button', { name: 'Revenir dessus' }).first().boundingBox())!.width;
  const stopW = (await watched.locator('[data-watch-stop]').first().boundingBox())!.width;
  expect(stopW, 'Arrêter… matches Revenir dessus width').toBeCloseTo(revisitW, 1);

  // 2. Arriving decisions while a hand rests on Tranché are counted without shifting the rows, and clicking the count releases them.
  const backBtn = decided.locator('[data-decided=dec-2]').getByRole('button', { name: 'Revenir dessus' });
  const backBox = (await backBtn.boundingBox())!;
  await page.mouse.move(backBox.x + backBox.width / 2, backBox.y + backBox.height / 2);
  chat.state.decided = { proposals: 0, items: [settledItem(1), settledItem(2), settledItem(3)] };
  await poll(page);
  const more = pane(page).locator('[data-part=more]');
  await expect(more).toContainText('1 décision de plus');
  expect((await backBtn.boundingBox())!.y).toBeCloseTo(backBox.y, 1);
  await more.click();
  await expect(decided.locator('[data-decided]')).toHaveCount(3);

  // 3. Arriving watches while a hand rests on Surveillé are counted too.
  const stopBtn = watched.locator('[data-watch-stop="thread:w1"]');
  const stopBox = (await stopBtn.boundingBox())!;
  await page.mouse.move(stopBox.x + stopBox.width / 2, stopBox.y + stopBox.height / 2);
  chat.watches.push(sampleWatch({ conversation: 'thread:w2', thread: 'w2', label: 'ci-de-clients' }));
  await poll(page);
  await expect(more).toContainText('1 suivi de plus');
  await more.click();
  await expect(watched.locator('[data-part=chief-watch]')).toHaveCount(2);

  // 4. While a watch stop is in flight, the silence button is disabled without saying « Enregistrement… ».
  const silence = pane(page).locator('[data-section=alerts] [role=checkbox]');
  const held = holdRequest('watch');
  await expect(async () => {
    await watched.locator('[data-watch-stop="thread:w1"]').click();
    await expect(page.getByRole('alertdialog')).toBeVisible({ timeout: 500 });
  }).toPass();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect.poll(held.waiting).toBe(true);
  await expect(silence).toBeDisabled();
  await expect(silence).not.toContainText('Enregistrement');
  held.pass();
  await expect(silence).toBeEnabled();
});
