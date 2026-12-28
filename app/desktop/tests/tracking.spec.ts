import { expect, test, type Page } from '@playwright/test';
import { journal, open, seedMessages } from './rig';
import type { Reading } from '../src/desktop';

/** The peer, the window and the watches share one date, so a deadline is never read against the real clock. */
const now = Date.parse('2026-12-15T10:00:00Z');
const minute = 60_000;

const watch = {
  conversation: 'thread:t1',
  thread: 't1',
  label: 'Navigation',
  deadline: now + 25 * minute,
  source: 'Ticket NAV-7',
  action: 'Choisir',
  checked: now - 6000,
  success: now - 6000,
  state: 'active' as 'active' | 'missing' | 'failed' | 'complete',
  alert: null as null | 'unknown' | 'sent',
};
type Line = Omit<typeof watch, 'deadline' | 'source' | 'action'> & {
  deadline: number | null;
  source: string | null;
  action: string | null;
};

async function start(
  page: Page,
  lines: Partial<Line>[] = [{}],
  { decisions = false, adjust, prepare }: {
    decisions?: boolean;
    adjust?: (board: Reading) => void;
    prepare?: (chat: Rig['chat']) => void;
  } = {},
) {
  let tick = 0;
  const rig = await open(
    page,
    (b) => {
      b.at = new Date(now + 1000 * tick++).toISOString();
      if (!decisions) b.needsYou.questions.items = [];
      adjust?.(b);
    },
    true,
    true,
    {
      now,
      prepare: (chat) => {
        lines.forEach((line, i) =>
          (chat.watches as Line[]).push({ ...watch, conversation: `thread:t${i + 1}`, thread: `t${i + 1}`, ...line }),
        );
        prepare?.(chat);
      },
    },
  );
  const calls = journal(rig.chat);
  return {
    ...rig,
    watches: rig.chat.watches as Line[],
    changes: () => calls.filter((q) => q.watch).map((q) => q.watch!.change),
    panel: page.locator('[data-part=tracking]'),
    summary: page.locator('[data-part=tracking] > summary'),
  };
}
type Rig = Awaited<ReturnType<typeof open>>;

const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const fontSize = (el: Element) => parseFloat(getComputedStyle(el).fontSize);

test('G9 · the closed summary tells an unconfirmed alert, and nothing more than the truth', { tag: '@component' }, async ({ page }) => {
  const { summary, watches, refresh, changes, panel } = await start(page);
  await expect(summary).toHaveText('Ce que je suis pour toi · Échéance sans alerte');

  watches[0].alert = 'unknown';
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi · Envoi d’alerte à vérifier');
  const label = summary.locator('[data-tone]');
  await expect(label).toHaveAttribute('data-tone', 'warning');
  await expect(label.locator('svg')).toBeVisible();
  expect(await label.evaluate(fontSize)).toBeGreaterThanOrEqual(14);
  await expect(panel).not.toHaveAttribute('open');
  await expect(page.getByText('Alerte transmise')).toHaveCount(0);

  // The exact proof settles it, and a delivered alert asks for nothing.
  watches[0].alert = 'sent';
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi');
  await summary.click();
  await expect(panel.getByText('Alerte transmise')).toBeVisible();
  await expect(panel.locator('[data-tone=warning]')).toHaveCount(0);
  expect(changes()).toEqual([]);
});

test('G9 · an uncertain alert never hides another risk', { tag: '@component' }, async ({ page }) => {
  const { summary, watches, refresh, panel, chat } = await start(page, [{ state: 'failed', alert: 'unknown' }]);
  const both = 'Ce que je suis pour toi · Suivi à vérifier · Envoi d’alerte à vérifier';
  await expect(summary).toHaveText(both);

  // The two risks may come from two different lines, a review included.
  watches[0].state = 'active';
  chat.proofs.request('delivered');
  chat.proofs.follow('stalled');
  await refresh();
  await expect(summary).toHaveText(both);
  watches[0].alert = null;
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi · Suivi à vérifier · Échéance sans alerte');
  await summary.click();
  await expect(panel.locator('[data-part=followup]')).toContainText('La lecture prévue est en retard.');
});

test('G9 · a follow-up phase this window does not know is not silent', { tag: '@component' }, async ({ page }) => {
  const { summary, panel } = await start(page, [], {
    prepare: (chat) => {
      chat.proofs.request('delivered');
      chat.proofs.follow('phase-inconnue');
    },
  });
  await expect(summary).toHaveText('Ce que je suis pour toi · Suivi à vérifier');
  await summary.click();
  await expect(panel.locator('[data-part=followup] [data-tone=warning]')).toHaveText('État du suivi à vérifier.');
});

test('G9 · the open line explains the uncertain alert and still tells a passed deadline', { tag: '@component' }, async ({ page }) => {
  const { summary, panel, watches, refresh, changes } = await start(page, [{ alert: 'unknown' }]);
  await summary.click();
  const line = panel.getByRole('article');
  const doubt = line.locator('[data-tone=warning]');
  await expect(doubt).toHaveText('Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.');
  expect(await doubt.evaluate(fontSize)).toBeGreaterThanOrEqual(14);
  await expect(line).not.toContainText('Échéance dépassée');
  await expect(line).not.toContainText('Aucune alerte avant l’échéance');

  watches[0].deadline = now - minute;
  await refresh();
  const passed = line.getByText('Échéance dépassée');
  await expect(passed).toBeVisible();
  expect(await passed.evaluate(fontSize)).toBeGreaterThanOrEqual(14);
  await expect(doubt).toHaveText('Fleet ignore si l’alerte est partie. Vérifie l’échéance ici. Aucun renvoi automatique.');

  watches[0].alert = 'sent';
  await refresh();
  await expect(line).toContainText('Alerte transmise');
  await expect(passed).toHaveCount(0);

  // No deadline, no promise about one.
  Object.assign(watches[0], { alert: null, deadline: null, source: null, action: null });
  await refresh();
  await expect(line).toContainText('Je vérifie la fin de la mission');
  await expect(line).not.toContainText(/échéance|alerte/i);
  expect(changes()).toEqual([]);
});

for (const width of [1280, 360])
  test(`G9 · a risk that arrives moves neither the reader, the focus nor the draft, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await page.setViewportSize({ width, height: 640 });
    const { summary, watches, refresh, chat, panel } = await start(page, [{ deadline: null }]);
    seedMessages(chat, 20);
    await refresh();
    const read = page.locator('[data-part=message]').nth(8);
    // The same message, whatever its rank once the oldest one leaves the page.
    const held = page.locator(`[data-turn-seq="${await read.getAttribute('data-turn-seq')}"]`);
    await composer(page).fill('Brouillon en cours');
    await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    const y = (await read.boundingBox())!.y;
    const height = (await summary.boundingBox())!.height;

    // The regular poll brings it: a click on « Actualiser » would move the focus by itself.
    Object.assign(watches[0], { state: 'missing', alert: 'unknown', deadline: watch.deadline });
    await page.clock.fastForward(5000);
    await expect(summary).toContainText('Suivi à vérifier · Envoi d’alerte à vérifier');
    // Narrow, the summary takes a second line: the case that could push the text away.
    if (width === 360) expect((await summary.boundingBox())!.height).toBeGreaterThan(height);
    await page.clock.runFor(96);
    await expect.poll(async () => Math.abs((await read.boundingBox())!.y - y)).toBeLessThan(2);
    await expect(composer(page)).toBeFocused();
    await expect(composer(page)).toHaveValue('Brouillon en cours');
    await expect(panel).not.toHaveAttribute('open');
    await expect(page.getByRole('dialog')).toHaveCount(0);

    // An answer that arrives with the next change of the summary is not counted twice.
    Object.assign(watches[0], { state: 'active', alert: null, deadline: null });
    seedMessages(chat, 21);
    await page.clock.fastForward(5000);
    await expect(summary).toHaveText('Ce que je suis pour toi');
    await expect(page.locator('[data-part=message]').last()).toContainText('Tour 20');
    await page.clock.runFor(96);
    expect(Math.abs((await held.boundingBox())!.y - y)).toBeLessThan(2);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  });

test('G9 · the doubt survives a lost connection and a reload', { tag: '@flow' }, async ({ page }) => {
  const { summary, panel, refresh, state, changes } = await start(page, [{ alert: 'unknown' }]);
  await summary.click();
  const line = panel.getByRole('article');
  await expect(line).toContainText('Je vérifie la fin de la mission et je la signale ici.');

  state.offline = true;
  await refresh();
  await expect(line).toContainText('Connexion interrompue · Suivi actif au dernier état reçu.');
  await expect(line).not.toContainText('Je vérifie');
  await expect(line).toContainText('Fleet ignore si l’alerte est partie');
  await expect(summary).toContainText('Envoi d’alerte à vérifier');
  await expect(line.getByRole('button', { name: 'Arrêter le suivi' })).toBeDisabled();
  await expect(panel.getByRole('checkbox')).toBeDisabled();

  state.offline = false;
  await refresh();
  await expect(line).toContainText('Je vérifie la fin de la mission');
  await expect(line.getByRole('button', { name: 'Arrêter le suivi' })).toBeEnabled();

  await page.reload();
  await expect(summary).toHaveText('Ce que je suis pour toi · Envoi d’alerte à vérifier');
  expect(changes()).toEqual([]);
});

test('G9 · the alert setting is one key away from a long list, and opening it changes nothing', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const { summary, panel, changes, refresh, state } = await start(
    page,
    Array.from({ length: 30 }, (_, i) => ({ label: `Mission ${i + 1}` })),
  );
  await expect(page.getByText('Avec Fleet')).toHaveCount(0);
  await summary.focus();
  await page.keyboard.press('Enter');
  await expect(panel.getByRole('article')).toHaveCount(30);
  await expect(panel.getByRole('article').first()).toContainText(
    'Aucune alerte avant l’échéance. Pour activer cette alerte, règle le silence coordonné dans « Alertes », en bas de ce volet.',
  );
  await expect(page.getByText('Avec Fleet')).toHaveCount(0);

  const section = panel.getByRole('region', { name: 'Alertes' });
  const box = section.getByRole('checkbox', { name: 'Silence coordonné avec Herdr et Slack' });
  await expect(section).not.toBeInViewport();
  await page.keyboard.press('Tab');
  await expect(panel.getByRole('button', { name: 'Aller au réglage des alertes' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(section).toBeFocused();
  await expect(section).toBeInViewport({ ratio: 1 });
  /** The section holds the focus, not the box: a key pressed once too often cannot switch it, it reads on. */
  const main = page.getByRole('main');
  await main.evaluate((el) => el.addEventListener('scrollend', () => el.toggleAttribute('data-read'), { once: true }));
  await page.keyboard.press('Space');
  await expect(main).toHaveAttribute('data-read');
  await page.keyboard.press('Enter');
  await expect(box).not.toBeChecked();
  await page.keyboard.press('Tab');
  await expect(box).toBeFocused();
  await expect(box).toBeInViewport({ ratio: 1 });
  expect(changes()).toEqual([]);

  await page.keyboard.press('Space');
  await expect(box).toBeChecked();
  expect(changes()).toEqual([{ kind: 'policy', quiet: true }]);
  await expect(panel.getByText('Aucune alerte avant l’échéance')).toHaveCount(0);

  // Escape folds the list and gives the place back.
  await section.focus();
  await page.keyboard.press('Escape');
  await expect(panel).not.toHaveAttribute('open');
  await expect(summary).toBeFocused();

  // Without a connection the way still leads there, and the box stays shut.
  state.offline = true;
  await refresh();
  await summary.focus();
  await page.keyboard.press('Enter');
  await panel.getByRole('button', { name: 'Aller au réglage des alertes' }).click();
  await expect(section).toBeFocused();
  await expect(box).toBeDisabled();
  expect(changes()).toHaveLength(1);
});

test('G9 · an active silence stays reachable once nothing is followed', { tag: '@flow' }, async ({ page }) => {
  const { summary, panel, changes } = await start(page, [{}], { prepare: (chat) => void (chat.state.quiet = true) });
  await summary.click();
  await panel.getByRole('button', { name: 'Arrêter le suivi' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect(panel).toContainText('Aucun suivi en cours.');
  await expect(panel.getByRole('button', { name: 'Aller au réglage des alertes' })).toHaveCount(0);
  const box = panel.getByRole('checkbox', { name: /Silence coordonné/ });
  await expect(box).toBeChecked();
  expect(changes()).toEqual([{ kind: 'stop', conversation: 'thread:t1' }]);
  await box.click();
  await expect(panel).toHaveCount(0);
  expect(changes().slice(1)).toEqual([{ kind: 'policy', quiet: false }]);
});

test('G9 · nothing followed and no silence keeps the home quiet', { tag: '@component' }, async ({ page }) => {
  const { panel } = await start(page, []);
  await expect(composer(page)).toBeVisible();
  await expect(panel).toHaveCount(0);
});

// The durable contract for a postponed reminder does not exist, so the window must not suggest one.
test('G9 · no reminder can be postponed, and stopping stays the one explicit way out', { tag: '@flow' }, async ({ page }) => {
  const { summary, panel, changes, watches } = await start(page, [
    { alert: 'unknown' },
    { label: 'Zendesk', state: 'failed' },
    { label: 'Facture', deadline: null, source: null, action: null },
  ]);
  await summary.click();
  await expect(panel.getByRole('article')).toHaveCount(3);
  await expect(panel.getByRole('button')).toHaveText([
    'Aller au réglage des alertes',
    'Arrêter le suivi',
    'Arrêter le suivi',
    'Arrêter le suivi',
  ]);
  await expect(panel).not.toContainText(/reporter|report[ée]|plus tard|rappelle|en sommeil|renvoyer/i);

  const line = panel.getByRole('article').filter({ hasText: 'Simplifier les menus' });
  const dialog = page.getByRole('alertdialog');
  await line.getByRole('button').click();
  await dialog.getByRole('button', { name: 'Annuler' }).click();
  await expect(dialog).toHaveCount(0);
  expect(changes()).toEqual([]);
  expect(watches).toHaveLength(3);

  await line.getByRole('button').click();
  await expect(dialog).toContainText('La mission continue. Aucun suivi ne reprend tout seul.');
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).dblclick();
  await expect(panel.getByRole('article')).toHaveCount(2);
  expect(changes()).toEqual([{ kind: 'stop', conversation: 'thread:t1' }]);
  // The other failure is still told.
  await expect(summary).toHaveText('Ce que je suis pour toi · Suivi à vérifier');
});

test('Two watches of one name each say which mission they stop', { tag: '@flow' }, async ({ page }) => {
  const threads = [['t1', 'web', 'prd-12-export-csv'], ['t2', 'api', 'prd-12-export-csv'], ['t3', 'web', 'tidy-the-menu']];
  const { summary, panel, changes } = await start(
    page,
    // The label is the slug of the thread, or its ticket. The last two threads have left the reading.
    ['prd-12-export-csv', 'prd-12-export-csv', 'PRD-3', 'nightly-audit', 'prd-12-export-csv'].map((label) => ({ label })),
    {
      adjust: (b) => {
        const [mission] = b.desktop.missions;
        b.desktop.missions = threads.map(([id, project, slug]) => ({
          ...mission,
          id: 'thread:' + id,
          name: slug,
          decisions: [],
          members: [{ ...mission.members[0], id, project, slug }],
        }));
      },
    },
  );
  await summary.click();
  const lines = panel.getByRole('article');
  await expect(lines.getByRole('heading')).toHaveText(['web/prd-12-export-csv', 'api/prd-12-export-csv', 'Tidy the menu', 'Nightly audit', 'Export csv']);
  for (const i of [0, 1, 4]) await expect(lines.nth(i).getByRole('heading')).toHaveAttribute('title', 'Export csv · PRD-12');
  await lines.nth(1).getByRole('button', { name: 'Arrêter le suivi' }).click();
  const dialog = page.getByRole('alertdialog', { name: 'Arrêter le suivi de « api/prd-12-export-csv » ?' });
  await dialog.getByRole('button', { name: 'Arrêter le suivi' }).click();
  await expect(lines.getByRole('heading')).toHaveText(['Export csv · PRD-12', 'Tidy the menu', 'Nightly audit', 'Export csv']);
  expect(changes()).toEqual([{ kind: 'stop', conversation: 'thread:t2' }]);
});

test('G9 · an uncertain alert is no decision to make', { tag: '@component' }, async ({ page }) => {
  const { watches, refresh, summary } = await start(page, [{}], { decisions: true });
  const rail = page.getByRole('navigation').first();
  await expect(page.getByRole('radio').first()).toBeVisible();
  await page.getByRole('main').focus();
  const before = await rail.innerText();
  const priority = await page.locator('[data-part=priority]').innerText();
  watches[0].alert = 'unknown';
  await refresh();
  await expect(summary).toContainText('Envoi d’alerte à vérifier');
  expect(await rail.innerText()).toBe(before);
  expect(await page.locator('[data-part=priority]').innerText()).toBe(priority);
  expect(await summary.evaluate((el) => !!el.querySelector('[data-tone=attention]'))).toBe(false);
  // The decision still comes first.
  const top = async (s: string) => (await page.locator(s).boundingBox())!.y;
  expect(await top('[data-part=priority]')).toBeLessThan(await top('[data-part=tracking]'));
});

test('G9 · a peer without review follow-ups still tells its watches', { tag: '@component' }, async ({ page }) => {
  let trimmed = 0;
  const { summary } = await start(page, [{ alert: 'unknown' }], {
    prepare: (chat) => {
      const handle = chat.handle;
      chat.handle = (q) => {
        const reply = handle(q);
        if (typeof reply === 'object' && reply && 'reviews' in reply) {
          trimmed++;
          return { ...reply, reviews: undefined } as typeof reply;
        }
        return reply;
      };
    },
  });
  await expect(summary).toHaveText('Ce que je suis pour toi · Envoi d’alerte à vérifier');
  await summary.click();
  await expect(page.getByRole('region', { name: 'Alertes' })).toBeVisible();
  expect(trimmed).toBeGreaterThan(0);
});

for (const fromPr of [false, true]) {
  test(`G9 · search reaches alert settings without a watch from ${fromPr ? 'Mes PR' : 'Fleet'}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 650 });
    const { panel, summary, changes, refresh } = await start(page, [], {
      prepare: chat => seedMessages(chat, 20),
    });
    await composer(page).fill('À reprendre demain');
    await expect(panel).toHaveCount(0);
    if (fromPr) await page.locator('nav').getByRole('button', { name: 'Mes PR', exact: true }).click();
    for (const words of ['silence', 'alertes']) {
      await page.keyboard.press('Control+k');
      const search = page.getByRole('searchbox', { name: 'Rechercher une destination' });
      await search.fill(words);
      await expect(page.getByRole('option', { name: /Réglage des alertes/ })).toBeVisible({ timeout: 1200 });
      await search.press('Enter');
      const section = panel.getByRole('region', { name: 'Alertes' });
      await expect(section).toBeFocused();
      await expect(section).toBeInViewport({ ratio: 1 });
      await expect(section.getByRole('checkbox')).not.toBeChecked();
      await page.keyboard.press('Escape');
      await expect(summary).toBeFocused();
      await refresh();
      await expect(panel).not.toHaveAttribute('open');
    }
    await expect(composer(page)).toHaveValue('À reprendre demain');
    expect(changes()).toEqual([]);
  });
}

test('G9 · review intervention remains visible when collapsed and never points to a retired tab', { tag: '@flow' }, async ({ page }) => {
  const { summary, panel, chat, refresh, changes } = await start(page, [], {
    prepare: chat => {
      chat.proofs.request('delivered');
      chat.proofs.follow('inspect');
    },
  });
  for (const phase of ['inspect', 'destination', 'decision', 'conflict']) {
    chat.proofs.follow(phase);
    await refresh();
    await expect(summary).toContainText('Suivi à vérifier', { timeout: 1200 });
  }
  chat.proofs.follow('decision');
  await refresh();
  await summary.click();
  const line = panel.locator('[data-part=followup]');
  await expect(line).toContainText('décision produit');
  await expect(line).not.toContainText(/\bFil\b/);
  expect(await line.locator('[data-tone=warning]').evaluate(fontSize)).toBeGreaterThanOrEqual(14);
  await summary.click();
  chat.proofs.follow('working');
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi');
  expect(changes()).toEqual([]);
});

test('I3 · only a pending deadline without an alert gets a neutral reminder', { tag: '@flow' }, async ({ page }) => {
  const { summary, panel, watches, refresh, changes } = await start(page);
  await expect(summary).toHaveText('Ce que je suis pour toi · Échéance sans alerte');
  await expect(summary.locator('[data-tone=warning], [data-tone=attention]')).toHaveCount(0);
  await summary.click();
  await expect(panel.getByRole('heading', { name: 'Alertes' })).toBeVisible();
  await expect(panel.getByText(/Aucune alerte avant l’échéance/)).toBeVisible();
  await summary.click();
  watches[0].state = 'complete';
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi');
  Object.assign(watches[0], { state: 'active', deadline: now - minute });
  await refresh();
  await expect(summary).toHaveText('Ce que je suis pour toi · Échéance dépassée');
  watches[0].alert = 'unknown';
  await refresh();
  await expect(summary).toContainText('Envoi d’alerte à vérifier');
  await expect(summary).not.toContainText('sans alerte');
  await summary.click();
  await expect(panel.getByText(/Vérifie l’échéance ici/)).toBeVisible();
  expect(changes()).toEqual([]);
});
