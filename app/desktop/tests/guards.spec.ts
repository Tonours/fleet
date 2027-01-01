import { test, expect, type Locator, type Page } from '@playwright/test';
import { beside } from '../src/media';
import {
  afterWorkspaceResize,
  confirm,
  attention,
  call,
  choose,
  faint,
  filled,
  invitation,
  journal,
  open,
  result,
  talk,
  tinted,
  tour,
} from './rig';

// Rules that hold on every surface.

const sizes = [
  [360, 640],
  [420, 640],
  [900, 720],
  [1440, 900],
];

/** The search hangs from one place: its results change its height, and its field stays still. */
async function centred(page: Page, hangs = false) {
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width, height });
    const box = (await page.getByRole('dialog').boundingBox())!;
    expect(Math.abs(box.x + box.width / 2 - width / 2), width + ' px').toBeLessThan(1.5);
    if (hangs) expect(Math.abs(box.y - Math.min(0.14 * height, 128)), width + ' px').toBeLessThan(1.5);
    else expect(Math.abs(box.y + box.height / 2 - height / 2), width + ' px').toBeLessThan(1.5);
  }
  await page.setViewportSize({ width: 900, height: 720 });
}

test('T1 · every dialog stays centred, and the search hangs from one place', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  for (const key of ['?', 'Control+k']) {
    await page.getByRole('main').focus();
    await page.keyboard.press(key);
    await centred(page, key === 'Control+k');
    await page.keyboard.press('Escape');
  }
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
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
    const read = () => page.evaluate(async () => {
      // Text zoom can switch the scroll owner once the header and footer have reflowed.
      await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
      const layers = document.querySelectorAll('[role=dialog], [role=alertdialog]');
      const layer = layers[layers.length - 1];
      if (!layer) return ['aucun dialogue'];
      const faults: string[] = [];
      const box = layer.getBoundingClientRect();
      const inside = (r: DOMRect) =>
        r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5;
      if (Math.abs(box.x + box.width / 2 - innerWidth / 2) > 1.5) faults.push('décentré');
      // The search hangs from one place, whatever its results make of its height.
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
      const off = layer.querySelector('[type=search]')
        ? box.y - Math.min(0.14 * innerHeight, 8 * rem)
        : box.y + box.height / 2 - innerHeight / 2;
      if (Math.abs(off) > 1.5) faults.push('mal placé en hauteur');
      if (!inside(box)) faults.push('hors de la fenêtre');
      // Under 14rem of width the fixed parts may leave no room: the whole dialog then scrolls to its footer.
      const narrow = innerWidth / rem < 14;
      if (layer.scrollHeight > layer.clientHeight + 1 && !narrow) faults.push('pied hors de vue');
      for (const el of [document.documentElement, layer, ...layer.querySelectorAll('*')])
        // The text of a one-line field scrolls inside it, a hidden label has no size.
        if (
          !el.matches('input, label.sr-only, [cmdk-label]') &&
          el.scrollWidth > el.clientWidth + 1 &&
          getComputedStyle(el).overflowX !== 'visible'
        )
          faults.push('déborde · ' + (el.className || el.tagName));
      const body = layer.querySelector(':scope > [data-part=dialog-body]');
      if (!body) return [...faults, 'corps introuvable'];
      const owners = [layer, body].filter((el) => /auto|scroll/.test(getComputedStyle(el).overflowY));
      if (owners.length !== 1) faults.push(owners.length + ' zones de défilement');
      for (const el of [layer, body]) {
        if (el.scrollHeight > el.clientHeight + 1 && !owners.includes(el)) faults.push('contenu hors de portée');
      }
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
    let faults = await read();
    // A busy machine draws the new scroll owner some frames later: only a fault that lasts counts.
    for (let tries = 0; faults.length && tries < 10; tries++) {
      await page.waitForTimeout(100);
      faults = await read();
    }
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
  expect([...seen]).toEqual(['Aide', 'Recherche', 'Résultat', 'Review']);
});

const asking: Record<string, (page: Page) => Promise<void>> = {
  'Arrêter le suivi de « Simplifier les menus » ?': async (page) => {
    let tick = 0;
    const { chat, refresh } = await open(
      page,
      (b) => {
        b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
      },
      true,
      true,
    );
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
    await refresh();
    await page.getByText('Ce que je suis pour toi').click();
    await page.getByRole('button', { name: 'Arrêter le suivi' }).click();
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
    await afterWorkspaceResize(page);
    const exchange = page.locator('[data-part=open-exchange]');
    const sideBySide = await page.evaluate((query) => matchMedia(query).matches, beside);
    if (sideBySide) {
      await expect(exchange).toBeHidden();
    } else {
      await exchange.click();
    }
    expect.soft(await lines(button), `${width} px · ${root} px`).toBe(1);
    if (!sideBySide) {
      await page.locator('[data-part=close-exchange]').click();
      await expect(exchange).toBeVisible();
    }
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
  const input = page.getByRole('textbox', { name: 'Message au Chief' });
  const send = page.getByRole('button', { name: 'Envoyer', exact: true });
  await expect(send).toBeVisible();
  expect(await filled(page)).toEqual(['M’en parler']);
  await input.fill('Point rapide');
  expect(await filled(page)).toEqual(['Envoyer']);
  // Read in the frame that takes the last letter away, where motion is allowed: no moment has two of them.
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const fades = await input.evaluate(async (field: HTMLTextAreaElement) => {
    field.select();
    document.execCommand('delete');
    await new Promise(requestAnimationFrame);
    return [...document.querySelectorAll('[data-variant]')].flatMap((one) => one.getAnimations()).length;
  });
  await expect(input).toHaveValue('');
  expect(fades).toBe(0);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  expect(await filled(page)).toEqual(['M’en parler']);
  await input.fill('Point rapide');
  state.offline = true;
  await refresh();
  await expect(send).toBeDisabled();
  expect(await filled(page)).toEqual([]);
  await choose(page, 'macbook-work');
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();
  expect(await filled(page)).toEqual(['Réessayer']);
});

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T4 · fields show a 3:1 outline, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => expect.soft(await faint(page), name).toEqual([]));
    },
  );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `T9 · only pending choices use orange during keyboard navigation, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        await page.keyboard.press('Tab');
        const orange = await attention(
          page,
          '[data-part=call], [data-part=works] .work, [data-tab="pr:personal:atelier/portail#42"], [data-part=sheet] .order-who span, [data-part=sheet] .order-foot span, [data-part=sheet] .order-steps button',
        );
        const waiting = await page
          .getByRole('dialog', { name: 'Rechercher' })
          .getByRole('group', { name: 'À toi' })
          .getByRole('option')
          .allTextContents();
        expect
          .soft(
            orange.filter((text) => !text.startsWith('À décider') && text !== 'pastille' && !waiting.includes(text)),
            name,
          )
          .toEqual([]);
        if (name === 'Fleet · décision') expect(orange.length).toBeGreaterThan(0);
      });
    },
  );

for (const colorScheme of ['light', 'dark'] as const)
  test(
    `G2 · the decision surface and selection stay neutral, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        const cards = await page.locator('[data-part=ask-decision]:visible').count();
        expect.soft(await tinted(page), name).toEqual([]);
        if (name === 'Fleet · décision') expect(cards).toBe(1);
      });
    },
  );

test.describe('T5 · forms submit on purpose', { tag: '@flow' }, () => {
  test('message', async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    const composer = page.getByRole('textbox', { name: 'Message au Chief' });
    const turns = page.locator('[data-part=message]');
    await composer.fill('Premier');
    await page.keyboard.press('Shift+Enter');
    await expect(composer).toHaveValue('Premier\n');
    await composer.evaluate((el) =>
      el.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Enter', isComposing: true, bubbles: true }),
      ),
    );
    expect(chat.state.dispatches).toBe(0);
    await page.keyboard.press('Enter');
    await expect(turns).toHaveCount(1);
    await composer.fill('Deuxième');
    await page.keyboard.press('Meta+Enter');
    await expect(turns).toHaveCount(2);
    await composer.fill('Troisième');
    await page.getByRole('button', { name: 'Envoyer' }).dblclick();
    await expect(turns).toHaveCount(3);
    expect(chat.state.dispatches).toBe(3);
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
  await page.keyboard.press('0');
  await page.getByRole('textbox', { name: 'Message au Chief' }).fill('À finir');
  await page.locator('[data-part=ask-decision]').getByRole('radio').first().check();
  const prefix = 'fleet:dialogue:local:demo:';
  const head = prefix + 'proof:atelier/portail#42:1eea25e893388db5b4cb999009c2860dbabca7f9:';
  expect(await keys()).toEqual([
    prefix + 'decision:group:draft',
    // What the window proposes to send, beside the text of the owner.
    prefix + 'global:about:draft',
    prefix + 'global:draft',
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
