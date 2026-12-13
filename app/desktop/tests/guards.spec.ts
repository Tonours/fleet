import { test, expect, type Locator, type Page } from '@playwright/test';
import {
  confirm,
  attention,
  faint,
  filled,
  invitation,
  journal,
  open,
  result,
  talk,
  tour,
  unmarked,
  warm,
} from './rig';

// Rules that hold on every surface.

const sizes = [
  [360, 640],
  [420, 640],
  [900, 720],
  [1440, 900],
];

async function centred(page: Page) {
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width, height });
    const box = (await page.getByRole('dialog').boundingBox())!;
    expect(Math.abs(box.x + box.width / 2 - width / 2), width + ' px').toBeLessThan(1.5);
    expect(Math.abs(box.y + box.height / 2 - height / 2), width + ' px').toBeLessThan(1.5);
  }
  await page.setViewportSize({ width: 900, height: 720 });
}

test('T1 · every dialog stays centred', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  for (const key of ['?', 'Control+k']) {
    await page.keyboard.press(key);
    await centred(page);
    await page.keyboard.press('Escape');
  }
  await page.locator('[data-action=decide]').click();
  await expect(page.getByRole('dialog').getByText(/1\/3/)).toBeVisible();
  await centred(page);
  await page.keyboard.press('Escape');
  await page.keyboard.press('p');
  await page.getByText('Affiner les droits').click();
  await page.getByRole('button', { name: 'Voir le résultat' }).click();
  await expect(page.getByText('Exporter un contact sans permission')).toBeVisible();
  await centred(page);
});

// --- AC-3: every dialog at 150 % and 200 % ------------------------------------

/** Larger text at each width, then what the zoom of the window leaves of 900 x 720. */
const enlarged: [width: number, height: number, root: number][] = [
  ...[24, 32].flatMap((root) => sizes.map(([w, h]) => [w, h, root] as [number, number, number])),
  [600, 480, 16],
  [450, 360, 16],
];

/** What is wrong with the top dialog at each enlarged size. */
async function misfits(page: Page) {
  const found: string[] = [];
  for (const [width, height, root] of enlarged) {
    await page.setViewportSize({ width, height });
    await page.evaluate((px) => (document.documentElement.style.fontSize = px + 'px'), root);
    const faults = await page.evaluate(() => {
      const layers = document.querySelectorAll('[role=dialog], [role=alertdialog]');
      const layer = layers[layers.length - 1];
      if (!layer) return ['aucun dialogue'];
      const faults: string[] = [];
      const box = layer.getBoundingClientRect();
      const inside = (r: DOMRect) =>
        r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5;
      if (
        Math.abs(box.x + box.width / 2 - innerWidth / 2) > 1.5 ||
        Math.abs(box.y + box.height / 2 - innerHeight / 2) > 1.5
      )
        faults.push('décentré');
      if (!inside(box)) faults.push('hors de la fenêtre');
      // Under 14rem of width the fixed parts may leave no room: the whole dialog then scrolls to its footer.
      const narrow = innerWidth / parseFloat(getComputedStyle(document.documentElement).fontSize) < 14;
      if (layer.scrollHeight > layer.clientHeight + 1 && !narrow) faults.push('pied hors de vue');
      for (const el of [document.documentElement, layer, ...layer.querySelectorAll('*')])
        // The text of a one-line field scrolls inside it, a hidden label has no size.
        if (
          !el.matches('input, label.sr-only, [cmdk-label]') &&
          el.scrollWidth > el.clientWidth + 1 &&
          getComputedStyle(el).overflowX !== 'visible'
        )
          faults.push('déborde · ' + (el.className || el.tagName));
      const body = [...layer.querySelectorAll('*')].find((el) => getComputedStyle(el).overflowY === 'auto')!;
      if (body.clientHeight < 64) faults.push('corps de ' + body.clientHeight + ' px');
      // What stays in place: the header and the footer.
      for (const el of layer.querySelectorAll('button, input')) {
        if (body.contains(el)) continue;
        el.scrollIntoView({ block: 'nearest' });
        const r = el.getBoundingClientRect();
        const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
        if (!inside(r) || !hit || !el.contains(hit)) faults.push('inatteignable · ' + el.textContent);
      }
      layer.scrollTop = 0;
      return faults;
    });
    found.push(...faults.map((fault) => `${width} x ${height} · ${root} px · ${fault}`));
  }
  await page.evaluate(() => document.documentElement.removeAttribute('style'));
  await page.setViewportSize({ width: 900, height: 720 });
  return found;
}

/** The words of a button stay on one line. */
const lines = (button: Locator) =>
  button.evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
  });

test('AC-3 · each step of every dialog fits at 150 % and 200 %', { tag: '@flow' }, async ({ page }) => {
  test.setTimeout(120000);
  const seen = new Set<string>();
  await tour(page, async (name) => {
    if (!(await page.getByRole('dialog').count())) return;
    seen.add(name.split(' · ')[0]);
    expect.soft(await misfits(page), name).toEqual([]);
  });
  expect([...seen]).toEqual(['Aide', 'Recherche', 'Décision', 'Résultat', 'Review']);
});

const asking: Record<string, (page: Page) => Promise<void>> = {
  'Effacer les brouillons ?': async (page) => {
    await open(page, undefined, true, true);
    await page.keyboard.press('2');
    await page.getByText('Historique des missions').click();
    await page.getByRole('button', { name: /Effacer les brouillons de ce poste/ }).click();
  },
  'Arrêter le suivi de « Navigation » ?': async (page) => {
    const { chat } = await open(page, undefined, true, true);
    const now = Date.now();
    chat.watches.push({
      conversation: 'global',
      thread: 't1',
      label: 'Navigation',
      deadline: now + 86400000,
      source: 'Ticket MCP-75',
      action: 'Choisir le grisé',
      state: 'active',
      checked: now,
      success: now,
      alert: null,
    });
    await page.keyboard.press('2');
    await page.getByText('Ce que je suis pour toi').click();
    await page.getByRole('button', { name: 'Arrêter le suivi' }).click();
  },
  'Abandonner « ENG-42 » ?': async (page) => {
    await open(page, undefined, true, true);
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByLabel('Lien ou identifiant Linear').fill('ENG-42');
    await box.getByText('Retrouver le ticket').click();
    await box.getByText('Autoriser la prise en charge Linear').click();
    await box.getByRole('button', { name: 'Abandonner' }).click();
  },
  'Partager les captures dans atelier/portail ?': async (page) => {
    const { dialog } = await result(page);
    await dialog.getByText('Voir les captures').click();
    await dialog.getByText('Préparer le partage des captures').click();
    await dialog.getByText('Partager ces deux captures').click();
  },
  'Envoyer la demande à Léa Martin ?': async (page) => {
    const { send } = await invitation(page);
    await send.click();
  },
  'Arrêter le suivi de la demande à Léa Martin ?': async (page) => {
    const { dialog, peer } = await result(page);
    peer.request('delivered');
    await dialog.getByText('Demander une review').click();
    await dialog.getByText('Retirer le suivi').click();
  },
  'Retirer cette question sans y répondre ?': async (page) => {
    const { dialog, peer } = await result(page);
    peer.request('delivered');
    peer.follow('obsolete');
    await dialog.getByText('Demander une review').click();
    await dialog.getByText('Examiner la question précédente').click();
    await dialog.getByText('Retirer cette question', { exact: true }).click();
  },
};
for (const [name, ask] of Object.entries(asking))
  test(`AC-3 · « ${name} » fits at 150 % and 200 %`, { tag: '@flow' }, async ({ page }) => {
    await ask(page);
    await expect(page.getByRole('alertdialog', { name })).toBeVisible();
    expect(await misfits(page)).toEqual([]);
  });

test('T2 · the read button keeps its word on one line', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const button = page.getByRole('button', { name: 'Lu', exact: true });
  await expect(button).toBeVisible();
  for (const [width, height, root] of [[360, 640, 16], ...enlarged]) {
    await page.setViewportSize({ width, height });
    await page.evaluate((px) => (document.documentElement.style.fontSize = px + 'px'), root);
    expect.soft(await lines(button), `${width} px · ${root} px`).toBe(1);
  }
});

test('T3 · one filled action at most, always the expected one', { tag: '@flow' }, async ({ page }) => {
  test.setTimeout(60000);
  await tour(page, async (name, main) => {
    expect.soft(await filled(page), name).toEqual(main ? [main] : []);
  });
});

test('T3 · talking or retrying leads when there is nothing to answer', { tag: '@flow' }, async ({ page }) => {
  const { state, refresh } = await open(page, undefined, true);
  expect(await filled(page)).toEqual(['En parler']);
  state.offline = true;
  await refresh();
  expect(await filled(page)).toEqual(['En parler']);
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();
  expect(await filled(page)).toEqual(['Réessayer']);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T4 · fields and secondary actions show a 3:1 outline, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => expect.soft(await faint(page), name).toEqual([]));
    },
  );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T9 · focus is neutral and orange marks a pending choice, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        // A first key press puts the page in keyboard mode, so scripted focus shows its outline.
        await page.keyboard.press('Tab');
        expect.soft(await unmarked(page), name).toEqual([]);
        const orange = await attention(page);
        expect
          .soft(
            orange.filter((text) => !text.startsWith('À décider') && text !== 'pastille'),
            name,
          )
          .toEqual([]);
        if (name === 'Fil') expect(orange.length).toBeGreaterThan(0);
      });
    },
  );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `G2 · the pending decision alone takes the warm surface, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        const cards = await page.locator('[data-part=priority]:visible').count();
        expect.soft(await warm(page), name).toEqual({ priority: cards, others: [] });
        if (name === 'Fil') expect(cards).toBe(1);
      });
    },
  );

test.describe('T5 · three forms submit on purpose', { tag: '@flow' }, () => {
  test('watch activation', async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    const calls = journal(chat);
    const sent = () => calls.filter((q) => q.watch).length;
    await page.keyboard.press('2');
    await talk(page).getByRole('button', { name: 'MCP', exact: true }).click();
    await page.getByText('Suivre cette mission').click();
    await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).check();
    await page.getByRole('button', { name: 'Activer le suivi' }).click();
    expect(sent()).toBe(0);
    await page.getByLabel('Échéance locale').fill('2036-08-26T14:10');
    await page.getByLabel('Source de l’échéance').fill('Ticket MCP-75');
    await page.getByLabel('Action utile en cas de blocage').fill('Choisir le grisé');
    await page.keyboard.press('Enter');
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    expect(sent()).toBe(1);
    await page.getByRole('button', { name: 'Arrêter le suivi' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Arrêter le suivi' }).click();
    await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).uncheck();
    await page.getByRole('button', { name: 'Activer le suivi' }).click();
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    expect(calls.filter((q) => q.watch?.change.kind === 'start')).toHaveLength(2);
  });

  test('message', async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    await page.keyboard.press('2');
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    const turns = page.locator('[data-part=message]');
    await composer.fill('Premier');
    await page.keyboard.press('Enter');
    await expect(composer).toHaveValue('Premier\n');
    await composer.evaluate((el) =>
      el.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, isComposing: true, bubbles: true }),
      ),
    );
    expect(chat.state.dispatches).toBe(0);
    await page.keyboard.press('Control+Enter');
    await expect(turns).toHaveCount(1);
    await composer.fill('Deuxième');
    await page.keyboard.press('Meta+Enter');
    await expect(turns).toHaveCount(2);
    await composer.fill('Troisième');
    await page.getByRole('button', { name: 'Envoyer' }).dblclick();
    await expect(turns).toHaveCount(3);
    expect(chat.state.dispatches).toBe(3);
  });

  test('Linear import', async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    const calls = journal(chat);
    const imports = () => calls.filter((q) => q.ticket?.action === 'import').length;
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    const field = box.getByLabel('Lien ou identifiant Linear');
    await box.getByText('Confier ou retrouver une mission').click();
    await expect(box.getByText('Lecture en cours…')).toHaveCount(0);
    await field.press('Enter');
    await box.getByText('Partir d’une idée').click();
    await expect(box.getByLabel('Équipe et projet')).toBeVisible();
    expect(imports()).toBe(0);
    await box.getByText('Toutes les missions').click();
    await field.fill('ENG-42');
    await box.getByRole('button', { name: 'Retrouver le ticket' }).click();
    await expect(box.getByRole('heading', { name: /ENG-42/ })).toBeVisible();
    expect(imports()).toBe(1);
    await box.getByText('Toutes les missions').click();
    await expect(box.getByRole('button', { name: 'Retrouver le ticket' })).toBeEnabled();
    await field.press('Enter');
    await expect(box.getByRole('heading', { name: /ENG-42/ })).toBeVisible();
    expect(imports()).toBe(2);
  });
});

test('T7 · drafts keep their storage keys', { tag: '@flow' }, async ({ page }) => {
  const { dialog } = await result(page);
  const keys = () =>
    page.evaluate(() =>
      Object.keys(localStorage)
        .filter((key) => key.endsWith(':draft'))
        .sort(),
    );
  await dialog.getByText('Compléter', { exact: true }).click();
  await dialog.getByLabel('Comportement observé').fill('Test mobile');
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Demander une correction').click();
  await dialog.getByLabel('Ce qui doit changer').fill('Revoir la couleur');
  await dialog.getByText('Plus tard').click();
  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Message de review').fill('Merci de relire.');
  await page.keyboard.press('Escape');
  await page.keyboard.press('2');
  await page.getByRole('textbox', { name: 'Message à Fleet' }).fill('À finir');
  await page.getByText('Confier ou retrouver une mission').click();
  await page.getByText('Partir d’une idée').click();
  await page.getByLabel('Titre').fill('Exporter');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Fil', exact: true }).click();
  await page.locator('[data-action=decide]').click();
  await expect(page.getByRole('dialog').getByText(/1\/3/)).toBeVisible();
  const prefix = 'fleet:dialogue:local:demo:';
  const head = prefix + 'proof:atelier/portail#42:1eea25e893388db5b4cb999009c2860dbabca7f9:';
  expect(await keys()).toEqual([
    prefix + 'decision:group:draft',
    prefix + 'global:draft',
    prefix + 'mission:idea:draft',
    head + 'correct:draft',
    head + 'scenario:mobile:draft',
    prefix + 'review:atelier/portail#42:draft',
  ]);
});

test('T7 · an unconfirmed request keeps its receipt key', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, peer } = await invitation(page);
  peer.sending.lost = true;
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.getByRole('status')).toContainText('Réponse perdue');
  expect(
    await page.evaluate(() => Object.keys(localStorage).filter((key) => key.endsWith(':pending'))),
  ).toEqual(['fleet:dialogue:local:demo:review:atelier/portail#42:pending']);
});

test('T6 · two clicks in one frame confirm a review once', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, peer, chat } = await invitation(page);
  const calls = journal(chat);
  await send.click();
  const yes = page.getByRole('alertdialog').getByRole('button', { name: 'Envoyer la demande' });
  await yes.evaluate((button: HTMLElement) => {
    button.click();
    button.click();
  });
  await expect(panel).toContainText('Message livré dans Slack');
  expect(calls.filter((q) => q.review?.action === 'confirm')).toHaveLength(1);
  expect(peer.sending.posts).toBe(1);
});

test('T6 · a settled review leaves the receipt of another view', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, holdRequest } = await invitation(page);
  const held = holdRequest('review');
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect.poll(held.waiting).toBe(true);
  const key = 'fleet:dialogue:local:demo:review:atelier/portail#42:pending';
  const newer = JSON.stringify({ operation: 'newer', edit: 'next' });
  await page.evaluate(([k, v]) => localStorage.setItem(k, v), [key, newer]);
  held.release({ state: 'refused' });
  await expect(panel.getByRole('status')).toContainText('refusé');
  expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe(newer);
});
