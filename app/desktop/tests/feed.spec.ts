import { test, expect, type Page } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { dialogue, scenario, type Query } from './scenario';
import type { Reading } from '../src/desktop';

type Rpc = (name: string, query: Query) => unknown;

const talk = (page: Page) => page.getByRole('region', { name: 'Avec Fleet' });

function seedMessages(chat: ReturnType<typeof dialogue>, count: number) {
  for (let i = 0; i < count; i++)
    chat.handle({
      message: {
        message: 'Tour ' + i,
        conversation: 'global',
        epoch: 'test',
        operation: 'op' + i,
        previous: i,
      },
    });
}

async function open(page: Page, adjust?: (board: Reading) => void, privateApi = false, decisions = false) {
  const chat = dialogue();
  const demo = scenario();
  const options = { failPage: false, legacy: false, refuse: false };
  const delayed = new Map<string, () => Promise<unknown>>();
  function holdRequest(method: string) {
    let resolve!: (reason: unknown) => void;
    const promise = new Promise<unknown>((done) => {
      resolve = done;
    });
    let calls = 0;
    delayed.set(method, () => {
      calls++;
      return promise;
    });
    return {
      waiting: () => calls > 0,
      calls: () => calls,
      release: (reason: unknown = 'refused') => {
        delayed.delete(method);
        resolve(reason);
      },
    };
  }
  const rpc: Rpc = (method, query) => {
    const key = method === 'exchange' ? Object.keys((query as { request: object }).request)[0] : method;
    const hold = delayed.get(key);
    if (hold) return hold();
    if (demo.state.offline) return 'offline';
    if (method === 'exchange' && privateApi && options.refuse) return 'refused';
    if (method === 'exchange' && privateApi)
      return chat.handle((query as { request: Parameters<typeof chat.handle>[0] }).request);
    if (method === 'reviews') return demo.reviews();
    if (method === 'feed' && options.legacy) return 'incompatible';
    if (method === 'feed')
      return options.refuse ? 'refused' : options.failPage ? 'timeout' : demo.page(query);
    if (method !== 'snapshot') throw new Error(method);
    const board = demo.snapshot(query);
    board.desktop.dialogue = privateApi;
    if (decisions) chat.decisions.adapt(board);
    adjust?.(board);
    return options.legacy ? { ...board, desktop: null } : board;
  };
  // Use a secure origin for the same Web Crypto image checks as the native client.
  await page.route('https://fleet.test/**', async (route) => {
    const path = new URL(route.request().url()).pathname;
    const asset = path === '/' ? '/index.html' : path;
    const contentType = asset.endsWith('.js')
      ? 'text/javascript'
      : asset.endsWith('.css')
        ? 'text/css'
        : 'text/html';
    await route.fulfill({ contentType, body: await readFile('dist' + asset) });
  });
  await page.exposeFunction('rpc', rpc);
  await page.addInitScript(() => {
    const native = window as Window & typeof globalThis & { rpc: Rpc; __TAURI_INTERNALS__: { invoke: Rpc } };
    native.__TAURI_INTERNALS__ = {
      async invoke(name, query) {
        const result = await native.rpc(name, query);
        if (typeof result === 'string') throw result;
        return result;
      },
    };
  });
  await page.goto('https://fleet.test');
  await expect(page.getByRole('navigation')).toBeVisible();
  const refresh = async () => {
    const button = page.getByRole('button', { name: 'Actualiser' });
    await button.click();
    await expect(button).toHaveAttribute('aria-disabled', 'false');
  };
  return { ...demo, refresh, options, chat, holdRequest };
}

test(
  'R02 · retained windows are contiguous and stable during new activity and navigation',
  { tag: '@flow' },
  async ({ page }) => {
    const { state, refresh, options } = await open(page);
    const rows = page.locator('[data-seq]');
    const main = page.getByRole('main');
    const more = page.getByRole('button', { name: 'Afficher la suite' });
    await expect(rows).toHaveCount(25);
    await expect(page.locator('[data-event]')).toHaveCount(50);
    options.failPage = true;
    await main.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.getByText('Délai de connexion dépassé')).toBeVisible();
    options.failPage = false;
    await more.click();
    await expect(rows).toHaveCount(50);
    await expect(page.locator('[data-event]')).toHaveCount(100);
    await rows.nth(32).locator('summary').focus();
    const anchor = page.locator('[data-seq="1138"] summary');
    const offset = (await anchor.boundingBox())!.y;
    await page.keyboard.press('3');
    state.latest += 47;
    await refresh();
    await page.keyboard.press('1');
    await expect(anchor).toBeFocused();
    expect(Math.abs((await anchor.boundingBox())!.y - offset)).toBeLessThan(2);
    await expect(page.getByRole('button', { name: /47 événements/ })).toBeAttached();
    const seen = new Set<number>();
    for (let n = 0; n < 24; n++) {
      const seqs = await page
        .locator('[data-event]')
        .evaluateAll((els) => els.map((el) => Number(el.getAttribute('data-event'))).sort((a, b) => b - a));
      expect(new Set(seqs).size).toEqual(seqs.length);
      expect(seqs.length).toBeLessThanOrEqual(200);
      seqs.forEach((seq) => seen.add(seq));
      const last = seqs.at(-1)!;
      if (last === 1) break;
      await main.evaluate((el) => (el.scrollTop = el.scrollHeight));
      await expect
        .poll(async () => Number(await page.locator('[data-event]').last().getAttribute('data-event')))
        .toBeLessThan(last);
    }
    expect([...seen].sort((a, b) => a - b)).toEqual(Array.from({ length: 1200 }, (_, i) => i + 1));
    await expect(page.getByText('Début du journal')).toBeVisible();
    state.epoch = 'replacement';
    state.latest = 15;
    state.floor = 4;
    await refresh();
    await expect(page.getByText(/Journal réinitialisé/)).toBeVisible();
    await expect(page.locator('[data-event]')).toHaveCount(12);
    await expect(page.getByText(/historique incomplet/)).toBeVisible();
  },
);

test(
  'R02 · multiple newer pages only move on request, fallback clears stale pages',
  { tag: '@flow' },
  async ({ page }) => {
    const { state, refresh, options } = await open(page);
    state.latest += 87;
    await refresh();
    await expect(page.locator('[data-seq]').first()).toHaveAttribute('data-seq', '1200');
    await page.getByRole('button', { name: /87 événements/ }).click();
    await page.getByRole('button', { name: /37 événements/ }).click();
    await expect(page.locator('[data-seq]').first()).toHaveAttribute('data-seq', '1287');
    options.legacy = true;
    await page.getByRole('main').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.getByText('Aperçu limité')).toBeVisible();
    await expect(page.locator('[data-seq]')).toHaveCount(0);
  },
);

test(
  'R03 · one stable decision, rotation after external answer, estimates need evidence',
  { tag: '@component' },
  async ({ page }) => {
    let inserted = false;
    const { state, refresh } = await open(page, (b) => {
      if (inserted)
        b.needsYou.questions.items.push({
          id: 'older',
          asker: 'Z',
          text: 'Question antérieure',
          createdAt: '2025-01-01',
        });
    });
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(/d’export/);
    await page.getByRole('button', { name: '7 autres décisions' }).click();
    await expect(page.locator('[data-part=priority] [data-item]')).toHaveCount(7);
    inserted = true;
    await refresh();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(/d’export/);
    state.done = 1;
    await refresh();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Question antérieure');
    await page.keyboard.press('3');
    const fleet = page.getByRole('region', { name: 'Flotte' });
    await expect(fleet.getByText('30 agents dans le relevé')).toBeVisible();
    await expect(fleet.locator('summary')).toHaveCount(35);
    await expect(fleet.locator('summary').filter({ hasText: '%' })).toHaveCount(1);
    await expect(fleet.getByText(/64 %/)).toBeVisible();
  },
);

test('R04 · same number, different repositories and evidence by head', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  await page.keyboard.press('p');
  const own = page.getByRole('region', { name: 'Mes PR' });
  await expect(own.getByText('atelier/portail #42')).toBeVisible();
  await expect(own.getByText('atelier/docs #42')).toHaveCount(0);
  await page.getByRole('checkbox').check();
  await expect(own.getByText('Navigation mobile')).toHaveCount(0);
  await expect(own.getByText('Date inconnue')).toBeVisible();
  await expect(own.getByText('Affiner les droits')).toBeVisible();
  await page.getByRole('button', { name: 'Reviews', exact: true }).click();
  const reviews = page.getByRole('region', { name: 'Reviews' });
  await reviews.getByText('atelier/docs #42').click();
  await expect(reviews.getByText(/Historique partiel/)).toBeVisible();
  await expect(reviews.getByText(/Révision observée · ccccc/)).toBeVisible();
  await expect(reviews.getByText(/Réactions indisponibles/)).toBeVisible();
  await expect(reviews.getByText(/Avis rapporté/)).toBeVisible();
  await expect(reviews.getByText(/Approbation GitHub/)).toBeHidden();
  await reviews.getByText('Essais précédents').click();
  await expect(reviews.getByText(/Approbation GitHub/)).toHaveCount(1);
  await expect(
    reviews.locator('[data-part=outcome]').filter({ hasText: 'Approbation GitHub' }),
  ).toContainText('aaaaaa1 · Ancienne révision');
  await expect(reviews.getByText(/Avis local/)).toBeVisible();
  await expect(reviews.getByText(/2 tentatives/)).toBeVisible();
});

test('keyboard, return focus, narrow type and unavailable facts', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 350, height: 640 });
  await page.emulateMedia({ colorScheme: 'dark', reducedMotion: 'reduce' });
  const { state, refresh } = await open(page, (b) => {
    b.desktop.moreLive = 2;
    b.desktop.moreWork = 4;
    b.desktop.requestsMore = 3;
    b.prs = null;
  });
  await page.addStyleTag({ content: ':root {font-size:19px}' });
  await page.keyboard.press('j');
  const row = page.locator('[data-seq] summary').first();
  await expect(row).toBeFocused();
  await page.keyboard.press('Enter');
  await page.keyboard.press('/');
  await expect(page.getByText(/Les messages ne sont pas encore/)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(row).toBeFocused();
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('searchbox')).toBeFocused();
  await page.keyboard.type('pjk1/?');
  await expect(page.getByRole('searchbox')).toHaveValue('pjk1/?');
  await page.keyboard.press('Escape');
  await page.keyboard.press('?');
  await expect(page.getByRole('dialog', { name: 'Raccourcis' })).toBeVisible();

  await page.keyboard.press('Escape');
  for (const [key, text] of [
    ['3', '2 sujets actifs'],
    ['4', '3 demandes hors'],
    ['p', 'Lecture GitHub indisponible'],
    ['1', '4 sujets hors'],
  ]) {
    await page.keyboard.press(key);
    await expect(page.getByText(text)).toBeVisible();
    expect(
      await page.evaluate(
        () =>
          document.documentElement.scrollWidth <= innerWidth &&
          document.querySelector('main')!.scrollWidth <= innerWidth,
      ),
    ).toBeTruthy();
  }
  state.offline = true;
  await refresh();
  await expect(page.getByText('Connexion interrompue')).toBeVisible();
  await expect(row).toBeVisible();
});

test(
  'a refused page clears the entire snapshot and stops automatic calls',
  { tag: '@flow' },
  async ({ page }) => {
    await page.clock.install();
    const { options } = await open(page);
    options.refuse = true;
    await page.getByRole('main').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.getByRole('status')).toHaveText('Accès refusé par Fleet');
    await page.clock.fastForward(60000);
    await expect(page.locator('[data-seq]')).toHaveCount(0);
    await expect(page.getByRole('status')).toHaveText('Accès refusé par Fleet');
  },
);

test(
  'R02 · paused paging, interleaved missions, link refresh and dialog return',
  { tag: '@flow' },
  async ({ page }) => {
    let missing = false;
    const { refresh } = await open(page, (b) => {
      b.paused = true;
      if (missing) b.desktop.feed.links.t1 = { id: 'thread:t1', incomplete: true };
    });
    const first = page.locator('[data-seq]').first();
    await expect(first.locator('[data-event]')).toHaveCount(2);
    await expect(first.locator('summary')).toContainText('2 événements');
    missing = true;
    await refresh();
    await expect(first.locator('summary')).toContainText('Contexte de mission incomplet');
    await first.locator('summary').focus();
    await page.keyboard.press('Control+k');
    await page.getByRole('dialog').getByText('Reviews').click();
    await page.keyboard.press('/');
    await expect(page.getByRole('heading', { name: 'Avec Fleet', exact: true })).toBeVisible();
    await page.getByText('Retour aux Reviews').click();
    await page.keyboard.press('1');
    await expect(first.locator('summary')).toBeFocused();
    await page.getByRole('main').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.locator('[data-event]')).toHaveCount(100);
  },
);

test(
  'R04 · current proof survives later local run and stale watcher, archive follows refresh',
  { tag: '@flow' },
  async ({ page }) => {
    const sha = 'c'.repeat(40);
    const { refresh, state } = await open(page, (b) => {
      b.paused = true;
      const d = b.desktop;
      d.history.items[0].head = sha;
      d.history.items[2].approved = false;
      d.history.items.unshift(
        { ...d.history.items[0], id: 'native:new', attempts: 1, at: '2030-01-02', delivery: null },
        {
          ...d.history.items[0],
          id: 'request:approved',
          approved: true,
          verdict: 'approved',
          delivery: 'done',
          at: '2030-01-01',
        },
      );
      d.watch.push({
        repo: 'atelier/docs',
        number: 42,
        sha: 'aaaaaa1',
        updatedAt: '2030-02-01',
        seenSha: null,
        seenAt: null,
        state: 'done',
      });
    });
    await page.keyboard.press('4');
    const reviews = page.getByRole('region', { name: 'Reviews' });
    await reviews.getByText('atelier/docs #42').click();
    await expect(reviews.locator('summary').first()).toContainText(
      'Ordre inconnu · ccccccccc · Approuvée sur GitHub / aaaaaa1',
    );
    await expect(reviews.locator('summary').first()).not.toContainText('aaaaaa1 · Approuvée');
    await expect(reviews.getByText(sha, { exact: true })).toHaveCount(3);
    await expect(reviews.getByText(/Approbation GitHub/).first()).toBeVisible();
    await reviews.getByText('Essais précédents').click();
    await reviews.getByRole('button', { name: 'Anciens essais' }).click();
    const old = reviews.locator('[data-part=outcome]').filter({ hasText: 'a'.repeat(40) });
    await expect(old).toHaveCount(1);
    await expect(reviews.getByText(/Historique partiel/)).toHaveCount(0);
    await expect(old).toContainText('Réactions en attente');
    state.settled = true;
    await refresh();
    await expect(old).toContainText('Réactions livrées');
    state.batch++;
    await refresh();
    await expect(old).toHaveCount(0);
    await reviews.getByRole('button', { name: 'Anciens essais' }).click();
    await expect(old).toHaveCount(1);
  },
);

test('R02 · pruned interval and late ticket changes stay explicit', { tag: '@flow' }, async ({ page }) => {
  let linked = false;
  const { state, refresh } = await open(page, (b) => {
    if (linked) b.desktop.missions[0].id = 'ticket:42';
    b.prs!.groups![0].items[0].updatedAt = '2099-01-01';
  });
  await page.getByText('En parler', { exact: true }).first().click();
  linked = true;
  await refresh();
  await expect(page.getByText('Mission hors du relevé actuel.')).toHaveCount(0);
  await page.keyboard.press('p');
  await page.getByRole('checkbox').check();
  await expect(page.getByText('Affiner les droits')).toBeVisible();
  await page.getByRole('button', { name: 'Fil', exact: true }).click();
  state.floor = 1220;
  state.latest = 1240;
  await refresh();
  await page.getByText('Afficher les événements plus récents').click();
  await expect(page.locator('[data-event]')).toHaveCount(21);
  await expect(page.getByText(/historique incomplet/)).toBeVisible();
});

test('R04 · undated watcher and J across collapsed histories', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    for (const number of [42, 43])
      b.desktop.watch.push({
        repo: 'atelier/docs',
        number,
        sha: 'new-sha',
        updatedAt: null,
        seenAt: null,
        seenSha: null,
        state: 'running',
      });
    b.desktop.history.items[0].approved = true;
  });
  await page.keyboard.press('4');
  await page.keyboard.press('j');
  const current = page.locator('summary:focus');
  await expect(current).toContainText('Ordre inconnu · cccccc3 · Approuvée sur GitHub / new-sha');
  await page.keyboard.press('j');
  await expect(current).toContainText('atelier/docs #43');
  await expect(current).toContainText('Révision observée · new-sha');
});

test('R02 · a departed child still opens its live coordinator', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.desktop.feed.links['resolved-child'] = { id: 'ticket:closed', root: 't0', incomplete: false };
    for (const e of b.desktop.feed.events) {
      e.thread = 'resolved-child';
      e.root = 't0';
      e.mission = 'ticket:closed';
    }
  });
  const first = page.locator('[data-seq]').first();
  await first.locator('summary').click();
  await first.getByText('En parler').click();
  await expect(page.getByRole('heading', { name: 'MCP', exact: true })).toBeVisible();
  await expect(page.getByText('Mission hors du relevé actuel.')).toHaveCount(0);
});

test('R05 · pinned returns, explicit read and independent archive', { tag: '@flow' }, async ({ page }) => {
  const { chat, state, refresh } = await open(page, undefined, true);
  const welcome = page.locator('[data-part=return]');
  await expect(welcome).toContainText('47 nouvelles de mission');
  state.latest += 3;
  await refresh();
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(welcome).toContainText('47 nouvelles de mission');
  expect(chat.reads.get('feed')).toBe(1153);
  await page.getByRole('button', { name: 'Lu', exact: true }).click();
  await expect(welcome).toHaveCount(0);
  expect(chat.reads.get('feed')).toBe(1200);
  await page.reload();
  await expect(welcome).toContainText('3 nouvelles');
  await page.keyboard.press('j');
  await expect(welcome).toHaveCount(0);
  await page.reload();
  await page.getByText('Reprises précédentes').click();
  await expect(welcome).toHaveCount(0);
  await expect(page.locator('[data-part=recaps]')).toContainText('47 nouvelles de mission');
  expect(chat.archive).toHaveLength(2);
});

test(
  'R05 · draft and history survive session rotation, an outage and restart on an older page',
  { tag: '@flow' },
  async ({ page }) => {
    let changed = false;
    const { chat, state, refresh } = await open(
      page,
      (b) => {
        if (changed) {
          for (const member of b.desktop.missions[0].members) member.session = 'rotated';
          b.desktop.feed.links.t0 = { id: 'thread:t0', incomplete: true };
        }
      },
      true,
    );
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    await page.keyboard.press('2');
    await composer.fill('Zendesk · toujours en attente');
    await page.keyboard.press('Control+Enter');
    await expect(page.getByText('Zendesk · toujours en attente', { exact: true })).toBeVisible();
    await composer.fill('Zendesk · mon brouillon');
    await page.getByRole('button', { name: 'Retour au Fil' }).click();
    const main = page.getByRole('main');
    await main.evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.locator('[data-event]')).toHaveCount(100);
    const row = page.locator('[data-seq]').filter({ hasText: 'MCP' }).nth(6);
    await row.locator('summary').click();
    const trigger = row.getByText('En parler');
    await trigger.focus();
    const y = (await trigger.boundingBox())!.y;
    await trigger.press('Enter');
    await expect(composer).toHaveValue('');
    await composer.fill('MCP · ton avis ?');
    chat.state.failAck = true;
    await page.getByRole('button', { name: 'Envoyer' }).click();
    await expect(page.locator('[data-part=transcript]')).toContainText('Je griserais');
    await expect(composer).toHaveValue('');
    await composer.fill('MCP · mon brouillon');
    state.offline = true;
    await refresh();
    await expect(page.getByRole('button', { name: 'Envoyer' })).toBeDisabled();
    changed = true;
    state.offline = false;
    await refresh();
    await page.getByRole('button', { name: 'Retour au Fil' }).click();
    await expect(trigger).toBeFocused();
    expect(Math.abs((await trigger.boundingBox())!.y - y)).toBeLessThan(2);
    await page.reload();
    await expect(page.getByRole('navigation')).toBeVisible();
    await page.keyboard.press('2');
    await expect(composer).toHaveValue('Zendesk · mon brouillon');
    await page.getByText('Historique des missions').click();
    await page
      .getByRole('group')
      .filter({ hasText: 'Historique des missions' })
      .getByRole('button', { name: 'MCP', exact: true })
      .click();
    await expect(composer).toHaveValue('MCP · mon brouillon');
    await expect(page.locator('[data-part=transcript]')).toContainText('Je griserais');
    expect(chat.state.dispatches).toBe(2);
  },
);

test(
  'R05 · no silent resend, drafts are instance-specific and unavailable means no send',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, state, refresh } = await open(page, undefined, true);
    await page.keyboard.press('2');
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    await composer.fill('MCP');
    chat.state.drop = true;
    await page.getByText('Envoyer', { exact: true }).click();
    await expect(page.getByText(/Envoi à vérifier/)).toBeVisible();
    await page.reload();
    await expect(page.getByRole('navigation')).toBeVisible();
    await page.keyboard.press('2');
    await expect(composer).toHaveValue('MCP');
    await expect(page.getByText(/Envoi à vérifier/)).toBeVisible();
    expect(chat.state.dispatches).toBe(1);
    chat.state.available = false;
    state.epoch = 'different';
    await refresh();
    await page.keyboard.press('2');
    await expect(composer).toHaveValue('');
    await composer.fill('New');
    await expect(page.getByText('Envoyer', { exact: true })).toBeDisabled();
  },
);

test(
  'R06 · a promise in text never activates a watch, a lost source keeps the last success',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 710 });
    await page.emulateMedia({ colorScheme: 'light', reducedMotion: 'reduce' });
    const { chat } = await open(page, undefined, true);
    await page.keyboard.press('2');
    await page.getByRole('textbox').fill('surveille Zendesk');
    await page.getByText('Envoyer', { exact: true }).click();
    await expect(page.getByText('Je surveille le feu vert produit.')).toBeVisible();
    await page.getByText('Ce que je suis pour toi').click();
    await expect(page.getByText('Aucun suivi en cours.')).toBeVisible();
    const policy = page.getByRole('checkbox', { name: /Silence coordonné/ });
    await policy.click();
    await expect(policy).toBeChecked();
    await talk(page).getByRole('button', { name: 'Zendesk', exact: true }).click();
    await page.getByText('Suivre cette mission').click();
    await page.getByText('Activer le suivi').click();
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    const w = chat.watches[0];
    w.state = 'missing';
    w.checked += 3600000;
    await page.getByText('Conversation générale', { exact: true }).click();
    await page.locator('[data-part=tracking] summary').click();
    await expect(page.locator('[data-part=tracking]')).toContainText('Suivi à vérifier');
    await expect(page.locator('[data-part=tracking]')).toContainText('Dernier succès');
    await expect(page.locator('[data-part=tracking] time')).toHaveCount(2);
    expect(
      await page.evaluate(
        () => document.querySelector('main')!.scrollWidth <= document.querySelector('main')!.clientWidth,
      ),
    ).toBe(true);
    await page.getByText('Arrêter le suivi').click();
    await expect(page.getByText('Aucun suivi en cours.')).toBeVisible();
  },
);

test(
  'R05 · refreshed membership survives pruning without swapping a saved dialogue',
  { tag: '@flow' },
  async ({ page }) => {
    let step = 0;
    const { refresh } = await open(page, (b) => {
      for (const e of b.desktop.feed.events) {
        e.root = 't2';
        e.mission = 'ticket:former';
        e.thread = 'child';
      }
      b.desktop.missions[3].id = 'ticket:former';
      if (step === 1) {
        b.desktop.missions[0].members[0].id = 'child';
        b.desktop.feed.links.child = { id: 'thread:t0', incomplete: false };
      }
      if (step === 2) b.desktop.feed.links.child = { id: 'thread:child', incomplete: true };
    });
    const first = page.locator('[data-seq]').first();
    await first.locator('summary').click();
    await first.getByText('En parler').click();
    await expect(page.getByRole('heading', { name: 'Comptes', exact: true })).toBeVisible();
    step = 1;
    await refresh();
    await expect(page.getByRole('heading', { name: 'MCP', exact: true })).toBeVisible();
    step = 2;
    await refresh();
    await expect(page.getByRole('heading', { name: 'Comptes', exact: true })).toBeVisible();
  },
);

test(
  'R05 · a private refusal keeps only the authorized board and preserves the local draft',
  { tag: '@flow' },
  async ({ page }) => {
    const { options, chat } = await open(page, undefined, true);
    await page.keyboard.press('2');
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    await composer.fill('question privée');
    options.refuse = true;
    await composer.press('Control+Enter');
    await expect(page.getByRole('status')).toHaveText('Lecture seule');
    await expect(composer).toHaveCount(0);
    expect(chat.state.dispatches).toBe(0);
    options.refuse = false;
    await page.reload();
    await expect(page.getByRole('navigation')).toBeVisible();
    await page.keyboard.press('2');
    await expect(composer).toHaveValue('question privée');
  },
);

test(
  'R06 · a deadline needs a source and an action before activation',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    await page.keyboard.press('2');
    await talk(page).getByRole('button', { name: 'MCP', exact: true }).click();
    await page.getByText('Suivre cette mission').click();
    await page.getByRole('checkbox', { name: 'Ajouter une échéance' }).check();
    await page.getByLabel('Échéance locale').fill('2036-08-26T14:10');
    const activate = page.getByText('Activer le suivi');
    await activate.click();
    expect(chat.watches).toHaveLength(0);
    await page.getByLabel('Source de l’échéance').fill('Ticket MCP-75');
    await page.getByLabel('Action utile en cas de blocage').fill('Choisir le grisé');
    await activate.click();
    await expect(page.getByText('Arrêter le suivi')).toBeVisible();
    expect(chat.watches[0]).toMatchObject({ source: 'Ticket MCP-75', action: 'Choisir le grisé' });
    const inactive = page.getByText('Alerte inactive', { exact: false });
    await expect(inactive).toBeVisible();
    await page.getByText('Conversation générale', { exact: true }).click();
    await page.locator('[data-part=tracking] summary').click();
    const policy = page.getByRole('checkbox', { name: /Silence coordonné/ });
    await policy.click();
    await expect(policy).toBeChecked();
    await expect(inactive).toHaveCount(0);
    await policy.click();
    await expect(inactive).toBeVisible();
  },
);

test('R05 · a board tick cannot discard a pending operation check', { tag: '@flow' }, async ({ page }) => {
  let stamp = 0;
  const { chat, refresh } = await open(
    page,
    (b) => {
      b.at = new Date(++stamp * 1000).toISOString();
    },
    true,
  );
  chat.state.drop = true;
  const original = chat.handle;
  const checks: Array<() => void> = [];
  const intercept = (q: Parameters<typeof original>[0]) => {
    if (!q.operation) return original(q);
    return new Promise((resolve) => checks.push(() => resolve(original(q))));
  };
  Object.assign(chat, { handle: intercept });
  await page.keyboard.press('2');
  await page.getByRole('textbox').fill('état de MCP');
  await page.getByText('Envoyer', { exact: true }).click();
  await expect.poll(() => checks.length).toBe(1);
  await refresh();
  await refresh();
  checks[0]();
  await expect(page.getByText('Reprendre le brouillon')).toBeEnabled();
  expect(chat.state.dispatches).toBe(1);
});

test('R05 · an unrelated read failure leaves the Fil summary unread', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, undefined, true);
  const original = chat.handle;
  const attempts: string[] = [];
  Object.assign(chat, {
    handle: (q: Parameters<typeof original>[0]) => {
      if (q.read) {
        attempts.push(q.read.space + ':' + q.read.mark);
        if (q.read.mark && q.read.space === 'fleet') return 'timeout';
      }
      return original(q);
    },
  });
  await expect(page.locator('[data-part=return]')).toBeVisible();
  await page.keyboard.press('3');
  await expect.poll(() => attempts).toContain('fleet:false');
  // The IPC request can be observed before the renderer receives its position.
  await expect
    .poll(async () => {
      await page.keyboard.press('j');
      return attempts;
    })
    .toContain('fleet:true');
  await page.keyboard.press('1');
  await expect(page.locator('[data-part=return]')).toBeVisible();
  expect(chat.reads.get('feed')).toBe(1153);
});

test('R05 · a PR update identifies the subject in the Fil', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    for (const entry of b.desktop.feed.events) {
      entry.kind = 'event';
      entry.subject = 'atelier/api#73';
      entry.text = 'approved';
      entry.thread = null;
      entry.mission = null;
    }
  });
  const first = page.locator('[data-seq]').first();
  await expect(first.locator('summary')).toContainText('PR approuvée · atelier/api#73');
  await first.locator('summary').click();
  await expect(first.locator('[data-event]').first()).toContainText('PR approuvée · atelier/api#73');
});

test(
  'R05 · reloading after a failed mark never acknowledges unread news',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true);
    let attempts = 0;
    const original = chat.handle;
    Object.assign(chat, {
      handle: (q: Parameters<typeof original>[0]) => {
        if (q.read?.mark && ++attempts === 1) return 'timeout';
        return original(q);
      },
    });
    await page.getByText('Lu', { exact: true }).click();
    await page.getByText('Recharger', { exact: true }).click();
    await expect(page.locator('[data-part=return]')).toBeVisible();
    expect(attempts).toBe(1);
    expect(chat.reads.get('feed')).toBe(1153);
  },
);

test('R05 · automatic private refusal leaves the feed usable', { tag: '@flow' }, async ({ page }) => {
  const { chat, refresh, state } = await open(page, undefined, true);
  await expect(page.locator('[data-part=return]')).toBeVisible();
  const original = chat.handle;
  let privateCalls = 0;
  chat.handle = (q) => {
    privateCalls++;
    return original(q);
  };
  chat.state.refuse = true;
  await page.reload();
  await expect(page.getByRole('status')).toHaveText('Lecture seule');
  chat.state.refuse = false;
  state.latest++;
  await refresh();
  await expect(page.getByText('1 événement plus récent', { exact: true })).toBeVisible();
  await page.keyboard.press('2');
  await expect(page.getByText(/Lecture seule · Les messages/)).toBeVisible();
  expect(privateCalls).toBe(1);
  await expect(page.getByRole('textbox')).toHaveCount(0);
});

test(
  'R05 · failed return to the newest messages keeps sending unavailable',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, holdRequest } = await open(page, undefined, true);
    seedMessages(chat, 21);
    await page.keyboard.press('2');
    await page.getByText('Messages précédents').click();
    await expect(page.getByText('Tour 0', { exact: true })).toBeVisible();
    const held = holdRequest('conversation');
    await page.getByText('Messages suivants').click();
    await expect.poll(held.waiting).toBe(true);
    await expect(page.getByRole('textbox')).toHaveCount(0);
    held.release('timeout');
    await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
    await expect(page.getByRole('textbox')).toHaveCount(0);
    await page.getByText('Recharger').click();
    await expect(page.getByText('Tour 20', { exact: true })).toBeVisible();
    await expect(page.getByRole('textbox')).toBeEditable();
  },
);

test('R05 · a thread failure names the problem without a raw id', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    for (const entry of b.desktop.feed.events) {
      entry.kind = 'event';
      entry.text = 'thread';
      entry.subject = 'opaque-id';
    }
  });
  const first = page.locator('[data-seq]').first();
  await expect(first.locator('summary')).toContainText('Mission en échec');
  await first.locator('summary').click();
  await expect(first).not.toContainText('opaque-id');
});

test('R05 · a late private refusal clears the recap after navigation', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await open(page, undefined, true);
  await expect(page.locator('[data-part=return]')).toBeVisible();
  const late = holdRequest('message');
  await page.keyboard.press('2');
  await page.getByRole('textbox').fill('keep this draft');
  await page.getByText('Envoyer', { exact: true }).click();
  await expect.poll(late.waiting).toBe(true);
  await page.getByText('Retour au Fil', { exact: false }).click();
  await expect(page.locator('[data-part=return]')).toBeVisible();
  late.release();
  await expect(page.getByRole('status')).toHaveText('Lecture seule');
  await expect(page.locator('[data-part=return]')).toHaveCount(0);
  expect(await page.evaluate(() => Object.keys(localStorage).some((k) => k.endsWith(':pending')))).toBe(
    false,
  );
  await page.reload();
  await page.getByRole('navigation').waitFor();
  await page.keyboard.press('2');
  await expect(page.getByRole('textbox')).toHaveValue('keep this draft');
});
test(
  'R05 · a late board denial still ends polling after private access is lost',
  { tag: '@flow' },
  async ({ page }) => {
    const { holdRequest } = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const board = holdRequest('feed');
    const mark = holdRequest('read');
    await page.getByRole('main').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect.poll(board.waiting).toBe(true);
    await page.keyboard.press('j');
    await expect.poll(mark.waiting).toBe(true);
    mark.release();
    await expect(page.getByRole('status')).toHaveText('Lecture seule');
    board.release();
    await expect(page.getByRole('status')).toHaveText('Accès refusé par Fleet');
    await expect(page.getByRole('navigation')).toHaveCount(0);
  },
);
for (const target of ['local', 'macbook-work']) {
  test(`R05 · a refusal on the old connection leaves ${target} alone`, { tag: '@flow' }, async ({ page }) => {
    const { holdRequest, refresh } = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const late = holdRequest('conversation');
    await page.keyboard.press('2');
    await expect.poll(late.waiting).toBe(true);
    await page.getByRole('combobox').selectOption('macbook-work');
    await expect(page.locator('[data-part=return]')).toBeVisible();
    if (target === 'local') {
      await page.getByRole('combobox').selectOption('local');
      await expect(page.locator('[data-part=return]')).toBeVisible();
    }
    late.release();
    await refresh();
    await page.keyboard.press('2');
    await expect(page.getByRole('textbox')).toBeEditable();
  });
}
test('R05 · paging back twice keeps keyboard focus', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await open(page, undefined, true);
  seedMessages(chat, 41);
  await page.keyboard.press('2');
  const older = page.getByText('Messages précédents');
  await older.focus();
  const failed = holdRequest('conversation');
  await page.keyboard.press('Enter');
  await expect.poll(failed.waiting).toBe(true);
  await page.keyboard.press('Enter');
  await expect(older).toHaveAttribute('aria-disabled', 'true');
  await expect(page.getByRole('textbox')).toHaveCount(0);
  failed.release('timeout');
  await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
  await expect(page.getByRole('textbox')).toHaveCount(0);
  expect(failed.calls()).toBe(1);
  await page.getByText('Messages suivants').click();
  await expect(page.getByRole('textbox')).toBeEditable();
  await older.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Tour 1', { exact: true })).toBeVisible();
  await expect(older).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByText('Tour 0', { exact: true })).toBeVisible();
});

test(
  'R05 · late read refusal preserves the current space and older events',
  { tag: '@flow' },
  async ({ page }) => {
    const { holdRequest } = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const late = holdRequest('read');
    await page.reload();
    await expect.poll(late.waiting).toBe(true);
    await page.getByRole('main').evaluate((el) => (el.scrollTop = el.scrollHeight));
    await expect(page.locator('[data-event]')).toHaveCount(100);
    await page.keyboard.press('3');
    await expect(page.locator('[aria-label="Flotte"]')).toBeVisible();
    late.release();
    await expect(page.getByRole('status')).toHaveText('Lecture seule');
    await expect(page.locator('[aria-label="Flotte"]')).toBeVisible();
    await page.keyboard.press('1');
    await expect(page.locator('[data-event]')).toHaveCount(100);
  },
);
test(
  'R05 · returning to Fil before both private refusals hides the summary',
  { tag: '@flow' },
  async ({ page }) => {
    const { holdRequest } = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const conversation = holdRequest('conversation');
    const read = holdRequest('read');
    await page.keyboard.press('2');
    await expect.poll(conversation.waiting).toBe(true);
    await expect.poll(read.waiting).toBe(true);
    await page.keyboard.press('1');
    await expect(page.locator('[data-part=return]')).toBeVisible();
    conversation.release();
    read.release();
    await expect(page.getByRole('status')).toHaveText('Lecture seule');
    await expect(page.locator('[data-part=return], [data-part=recaps]')).toHaveCount(0);
  },
);

test(
  'R05 · verification unlocks a returned draft after a late rejection and failed lookup',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, holdRequest } = await open(page, undefined, true);
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const late = holdRequest('message');
    const lookup = holdRequest('operation');
    const input = page.getByRole('textbox');
    await page.keyboard.press('2');
    await input.fill('draft MCP');
    await page.getByText('Envoyer', { exact: true }).click();
    await expect.poll(late.waiting).toBe(true);
    await page.getByText('Retour au Fil', { exact: false }).click();
    await page.keyboard.press('2');
    await expect.poll(lookup.waiting).toBe(true);
    lookup.release('timeout');
    await expect(page.getByText(/Lecture à vérifier/)).toBeVisible();
    late.release('rejected');
    await expect
      .poll(() => page.evaluate(() => Object.keys(localStorage).some((k) => k.endsWith(':pending'))))
      .toBe(false);
    await page.getByText('Vérifier l’envoi').click();
    await expect(page.getByText(/Lecture à vérifier/)).toHaveCount(0);
    await expect(page.getByText('Vérifier l’envoi')).toHaveCount(0);
    await expect(input).toHaveValue('draft MCP');
    await expect(input).toBeEditable();
    expect(chat.state.dispatches).toBe(0);
  },
);

for (const reason of ['rejected', 'refused']) {
  test(
    `R05 · a late ${reason} response preserves a newer receipt and draft`,
    { tag: '@flow' },
    async ({ page }) => {
      const { holdRequest } = await open(page, undefined, true);
      const late = holdRequest('message');
      await page.keyboard.press('2');
      await page.getByRole('textbox').fill('first');
      await page.getByText('Envoyer', { exact: true }).click();
      await expect.poll(late.waiting).toBe(true);
      await page.getByText('Retour au Fil', { exact: false }).click();
      const key = await page.evaluate(() => {
        const key = Object.keys(localStorage).find((k) => k.endsWith(':pending'))!;
        const newer = { ...JSON.parse(localStorage.getItem(key)!), operation: 'another', message: 'second' };
        localStorage.setItem(key, JSON.stringify(newer));
        localStorage.setItem(key.replace(/:pending$/, ':draft'), 'second');
        return key;
      });
      late.release(reason);
      if (reason === 'refused') await expect(page.getByRole('status')).toHaveText('Lecture seule');
      else {
        await page.keyboard.press('2');
        await expect(page.getByText('Reprendre le brouillon')).toBeEnabled();
        await expect(page.getByRole('textbox')).toHaveValue('second');
      }
      expect(await page.evaluate((k) => JSON.parse(localStorage.getItem(k)!).operation, key)).toBe('another');
    },
  );
}

for (const clock of ['snapshot', 'watch']) {
  test(
    `R06 · an elapsed deadline on the ${clock} preserves delivery evidence`,
    { tag: '@flow' },
    async ({ page }) => {
      const due = Date.parse('2030-01-01T10:00:00Z');
      let now = due;
      const { chat, refresh } = await open(
        page,
        (board) => {
          board.at = new Date(now).toISOString();
        },
        true,
      );
      chat.watches.push({
        conversation: 'thread:t1',
        thread: 't1',
        label: 'MCP',
        deadline: due,
        source: 'Ticket',
        action: 'Choisir',
        checked: due - 1,
        success: due - 1,
        state: 'active',
        alert: null,
      });
      await page.keyboard.press('2');
      await page.getByText('Ce que je suis pour toi').click();
      const inactive = page.getByText(/Alerte inactive/);
      await expect(inactive).toBeVisible();
      if (clock === 'snapshot') now++;
      else {
        chat.watches[0].checked = due + 1;
        now--;
      }
      await refresh();
      await expect(inactive).toHaveCount(0);
      await expect(page.getByText('Échéance dépassée')).toBeVisible();
      const quiet = page.getByRole('checkbox', { name: /Silence coordonné/ });
      await quiet.click();
      await expect(quiet).toBeChecked();
      await expect(page.getByText('Échéance dépassée')).toBeVisible();
      chat.watches[0].alert = 'sent';
      now++;
      await refresh();
      await expect(page.getByText('Alerte transmise')).toBeVisible();
      await expect(page.getByText('Échéance dépassée')).toHaveCount(0);
    },
  );
}

async function draftChoices(page: Page) {
  const dialog = page.getByRole('dialog', { name: 'Décision' });
  await page
    .locator('[data-part=priority]')
    .getByRole('button', { name: /Répondre/ })
    .click();
  await expect(dialog.getByText('Exporter sans permission · 1/3')).toBeVisible();
  await expect(dialog.getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: 'Continuer' })).toBeDisabled();
  await dialog.getByText('Comparer les options').click();
  await expect(dialog.getByText(/reste visible/)).toBeVisible();
  await dialog.getByRole('radio', { name: /Griser/ }).check();
  await dialog.getByRole('textbox').fill('Même présentation');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  await dialog.getByRole('textbox').fill('Infobulle');
  await dialog.getByRole('button', { name: 'Continuer' }).click();
  return dialog;
}

async function reviewChoices(page: Page) {
  const d = await draftChoices(page);
  await d.getByRole('checkbox', { name: 'Contacts' }).check();
  await d.getByRole('checkbox', { name: 'Dossiers' }).check();
  await d.getByText('Relire', { exact: true }).click();
  await expect(d.getByText('Relis tes réponses')).toBeVisible();
  return d;
}

test(
  'R07 · shared decision survives restart, edit and one confirmed delivery',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 640 });
    const { chat } = await open(page, undefined, true, true);
    const d = await draftChoices(page);
    await d.getByText('Plus tard').click();
    await expect(page.locator('[data-part=priority] [data-action=decide]')).toBeFocused();
    expect(chat.decisions.calls).toHaveLength(0);
    await page.reload();
    await page.locator('[data-part=priority] [data-action=discuss]').click();
    await page.getByRole('button', { name: /Répondre · Exporter/ }).click();
    await expect(d.getByText(/3\/3/)).toBeVisible();
    await expect(d.getByRole('button', { name: 'Relire' })).toBeDisabled();
    await d.getByRole('checkbox', { name: 'Contacts' }).check();
    await d.getByRole('checkbox', { name: 'Dossiers' }).check();
    await d.getByText('Relire', { exact: true }).click();
    await expect(d.getByText(/Même présentation/)).toBeVisible();
    await expect(d.getByText('Infobulle', { exact: true })).toBeVisible();
    await d.getByRole('button', { name: 'Modifier la réponse 1' }).click();
    await d.getByRole('radio', { name: /Masquer/ }).check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await d.getByRole('button', { name: 'Relire' }).click();
    expect(await d.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    expect(chat.decisions.calls).toHaveLength(0);
    await d.getByText('Envoyer les 3 réponses').evaluate((el: HTMLButtonElement) => {
      el.click();
      el.click();
    });
    await expect(d.getByText('Réponses enregistrées')).toBeVisible();
    expect(chat.decisions.calls).toHaveLength(1);
    expect(chat.decisions.calls[0].answers).toEqual([
      { id: 'q0', keys: ['hide'], text: 'Même présentation' },
      { id: 'hint', keys: [], text: 'Infobulle' },
      { id: 'screens', keys: ['contacts', 'files'], text: null },
    ]);
    await expect(d.getByText(/Réponses transmises/)).toHaveCount(2);
    await d.getByText('Décision suivante').click();
    await expect(d.getByRole('heading', { name: /raccourcis/ })).toBeVisible();
  },
);

test(
  'R07 · after a lost response check the operation without submitting again',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    chat.decisions.flags.lost = true;
    const d = await reviewChoices(page);
    await d.getByText('Envoyer les 3 réponses').click();
    await expect(d.getByText(/Réception à vérifier/)).toBeVisible();
    await page.reload();
    await page.getByRole('button', { name: 'Vérifier l’envoi des réponses' }).click();
    await expect(d.getByText('Réponses enregistrées')).toBeVisible();
    expect(chat.decisions.calls).toHaveLength(1);
  },
);

for (const change of ['replace', 'outside', 'withdraw'] as const) {
  test('R08 · preserve only compatible input after ' + change, { tag: '@flow' }, async ({ page }) => {
    const { chat, refresh } = await open(page, undefined, true, true);
    const d = await reviewChoices(page);
    chat.decisions.flags.change = change;
    await d.getByText('Envoyer les 3 réponses').click();
    await expect(d.getByText('Envoi suspendu', { exact: true })).toBeVisible();
    await expect(d.getByRole('button', { name: /Envoyer/ })).toHaveCount(0);
    expect(chat.decisions.receipts.size).toBe(0);
    if (change === 'replace') {
      await d.getByText('Ouvrir la version actuelle').click();
      await expect(d.getByRole('radio')).not.toBeChecked();
      await d.getByText('Voir les changements').click();
      await expect(d.getByText(/Ancienne saisie · Griser/)).toBeVisible();
      await d.getByRole('radio').check();
      await d.getByRole('button', { name: 'Continuer' }).click();
      await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
      await d.getByRole('button', { name: 'Continuer' }).click();
      await expect(d.getByRole('checkbox', { checked: true })).toHaveCount(2);
      await d.getByText('Relire', { exact: true }).click();
      await d.getByText('Envoyer les 3 réponses').click();
      await expect(d.getByText('Réponses enregistrées')).toBeVisible();
      expect(chat.decisions.receipts.size).toBe(1);
    } else {
      await expect(
        d.getByText(change === 'outside' ? /Réponse enregistrée.*Masquer/ : /Retirée/),
      ).toBeVisible();
      await d.getByText('Fermer').click();
      await refresh();
      await page.locator('[data-part=priority] [data-action=decide]').click();
      await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
      await d.getByText('Plus tard').click();
      await page.getByRole('button', { name: /autres décisions/ }).click();
      await page.locator('[data-part=priority] [data-item]').filter({ hasText: 'écrans' }).click();
      await page.locator('[data-part=priority] [data-action=decide]').click();
      await expect(d.getByRole('radio', { checked: true })).toHaveCount(0);
      await d.getByText('Voir les changements').click();
      await expect(d.getByText(/Ancienne saisie · Contacts/)).toBeVisible();
    }
  });
}

test(
  'R07 · pause and capability loss suspend submission without discarding the draft',
  { tag: '@flow' },
  async ({ page }) => {
    let paused = true;
    let decisions = true;
    const { chat } = await open(
      page,
      (board) => {
        board.paused = paused;
        board.desktop.decisions = decisions;
      },
      true,
      true,
    );
    const d = await reviewChoices(page);
    const send = d.getByRole('button', { name: 'Envoyer les 3 réponses' });
    await expect(send).toBeDisabled();
    await send.evaluate((button: HTMLButtonElement) => button.click());
    expect(chat.decisions.calls).toHaveLength(0);
    paused = false;
    decisions = false;
    await expect(d).toHaveCount(0, { timeout: 9000 });
    await expect(page.getByText('Répondre · 3 questions')).toHaveCount(0);
    decisions = true;
    await page.getByText('Répondre · 3 questions').click({ timeout: 9000 });
    await expect(send).toBeEnabled();
    await expect(d.getByText('Infobulle')).toBeVisible();
    expect(chat.decisions.calls).toHaveLength(0);
  },
);

test(
  'R08 · polling finds an outside answer and offers the surviving question',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    const d = await reviewChoices(page);
    chat.decisions.flags.change = 'outside';
    await expect(d.getByText(/Réponse enregistrée.*Masquer/)).toBeVisible({ timeout: 9000 });
    await d.getByRole('button', { name: /Revoir · Comment expliquer/ }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
    expect(chat.decisions.calls).toHaveLength(0);
  },
);

test('R07 · a refused decision read leaves the activity available', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await open(page, undefined, true, true);
  const held = holdRequest('decision');
  await page.getByText('Répondre · 3 questions').click();
  await expect.poll(held.waiting).toBe(true);
  held.release('refused');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByText('Répondre · 3 questions')).toHaveCount(0);
  await expect(page.locator('[data-event]')).toHaveCount(50);
  expect(chat.decisions.calls).toHaveLength(0);
});

test(
  'R08 · a newer compatible grouped draft wins over an earlier single draft',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, refresh } = await open(page, undefined, true, true);
    chat.decisions.flags.change = 'outside';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    const d = page.getByRole('dialog', { name: 'Décision' });
    await d.getByRole('textbox').fill('Version initiale');
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'none';
    await refresh();
    await reviewChoices(page);
    chat.decisions.flags.change = 'outside';
    await d.getByText('Envoyer les 3 réponses').click();
    await d.getByRole('button', { name: /Revoir · Comment expliquer/ }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
    await d.getByRole('textbox').fill('Complément');
    await d.getByText('Plus tard').click();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByRole('textbox')).toHaveValue('Complément');
  },
);

test(
  'R08 · an unopened intermediate replacement preserves compatible answers',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    const d = await reviewChoices(page);
    chat.decisions.flags.skipped = true;
    chat.decisions.flags.change = 'replace';
    await d.getByText('Envoyer les 3 réponses').click();
    await d.getByText('Ouvrir la version actuelle').click();
    await expect(d.getByRole('radio')).not.toBeChecked();
    await d.getByRole('radio').check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
    expect(chat.decisions.receipts.size).toBe(0);
  },
);

test(
  'R08 · editing another grouped question keeps the surviving single text',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, refresh } = await open(page, undefined, true, true);
    chat.decisions.flags.change = 'outside';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    const d = page.getByRole('dialog', { name: 'Décision' });
    await d.getByRole('textbox').fill('Texte à garder');
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'none';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await d.getByRole('radio', { name: /Griser/ }).check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Texte à garder');
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'outside';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByRole('textbox')).toHaveValue('Texte à garder');
    await d.getByRole('textbox').fill('Complément');
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'replace';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await d.getByRole('radio').check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Complément');
    await expect(d.getByRole('button', { name: /Envoyer/ })).toHaveCount(0);
    await d.getByRole('textbox').clear();
    await d.getByText('Plus tard').click();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByRole('textbox')).toHaveValue('');
  },
);

test('R08 · clearing an answer survives transfer back to a single', { tag: '@flow' }, async ({ page }) => {
  const { chat, refresh } = await open(page, undefined, true, true);
  chat.decisions.flags.change = 'outside';
  await refresh();
  await page.locator('[data-part=priority] [data-action=decide]').click();
  const d = page.getByRole('dialog', { name: 'Décision' });
  await d.getByRole('textbox').fill('À oublier');
  await d.getByText('Plus tard').click();
  chat.decisions.flags.change = 'none';
  await refresh();
  await page.locator('[data-part=priority] [data-action=decide]').click();
  await d.getByRole('radio', { name: /Griser/ }).check();
  await d.getByRole('button', { name: 'Continuer' }).click();
  await expect(d.getByRole('textbox')).toHaveValue('À oublier');
  await d.getByRole('textbox').clear();
  await d.getByText('Plus tard').click();
  chat.decisions.flags.change = 'outside';
  await refresh();
  await page.locator('[data-part=priority] [data-action=decide]').click();
  await expect(d.getByRole('textbox')).toHaveValue('');
  await expect(d.getByRole('button', { name: 'Relire' })).toBeDisabled();
  await expect(d.getByRole('button', { name: /Envoyer/ })).toHaveCount(0);
  expect(chat.decisions.calls).toHaveLength(0);
});

test('legacy empty member list keeps the priority mission', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    for (const q of b.needsYou.questions.items) q.members = [];
  });
  await expect(page.locator('[data-part=priority] [data-action=discuss]')).toBeVisible();
  await page.keyboard.press('/');
  await expect(page.locator('h1:visible').first()).toContainText('MCP');
});

test(
  'R07 · full draft storage keeps edits and requires a durable receipt key',
  { tag: '@flow' },
  async ({ page }) => {
    let allowed = true;
    let reset = false;
    const { chat, refresh } = await open(
      page,
      (board) => {
        board.desktop.decisions = allowed;
        board.desktop.feed.reset = reset;
      },
      true,
      true,
    );
    await page.evaluate(() => {
      const write = Storage.prototype.setItem;
      Storage.prototype.setItem = function (key, value) {
        if (key.includes('decision:') && !sessionStorage.getItem('restored'))
          throw new DOMException('Full', 'QuotaExceededError');
        write.call(this, key, value);
      };
    });
    const d = await reviewChoices(page);
    await expect(d.getByText(/Brouillon non enregistré/)).toBeVisible();
    await d.getByText('Plus tard').click();
    reset = true;
    await refresh();
    reset = false;
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByText('Infobulle')).toBeVisible();
    allowed = false;
    await expect(d).toHaveCount(0, { timeout: 9000 });
    allowed = true;
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByText('Infobulle')).toBeVisible();
    await d.getByText('Envoyer les 3 réponses').click();
    await expect(d.getByText(/Envoi impossible/)).toBeVisible();
    expect(chat.decisions.calls).toHaveLength(0);
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'replace';
    await page.getByRole('button', { name: 'Actualiser' }).click();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await d.getByRole('radio').check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
    await d.getByText('Plus tard').click();
    await page.keyboard.press('2');
    await page.getByText('Historique des missions').click();
    await page.getByRole('button', { name: /Effacer les brouillons/ }).click();
    await page.evaluate(() => sessionStorage.setItem('restored', 'yes'));
    await page.keyboard.press('1');
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await expect(d.getByRole('radio')).not.toBeChecked();
    await d.getByRole('radio').check();
    await d.getByRole('button', { name: 'Continuer' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('');
  },
);

test('R07 · the selected question stays first when grouped', { tag: '@flow' }, async ({ page }) => {
  const { chat, refresh } = await open(
    page,
    (b) => {
      const other = b.needsYou.questions.items.find((q) => q.id === 'q1');
      if (other) other.priority = 0;
    },
    true,
    true,
  );
  await page.getByRole('button', { name: /autres décisions/ }).click();
  await page
    .locator('[data-part=priority] [data-item]')
    .filter({ hasText: 'Exporter sans permission' })
    .click();
  chat.decisions.flags.change = 'outside';
  await refresh();
  await expect(page.locator('[data-part=priority] h1')).toContainText('Comment expliquer');
  chat.decisions.flags.change = 'replace';
  await refresh();
  await expect(page.locator('[data-part=priority] [data-action=decide]')).toHaveText(
    'Répondre · 3 questions',
  );
});

test(
  'R08 · a sibling edit keeps a filled answer from a draft without edit dates',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat, refresh } = await open(page, undefined, true, true);
    chat.decisions.flags.change = 'outside';
    await refresh();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    const d = page.getByRole('dialog', { name: 'Décision' });
    await d.getByRole('textbox').fill('v1');
    await d.getByText('Plus tard').click();
    chat.decisions.flags.change = 'none';
    await refresh();
    await draftChoices(page);
    await d.getByText('Plus tard').click();
    await page.evaluate(() => {
      for (const key of Object.keys(localStorage).filter(
        (k) => k.includes('decision:') && k.endsWith(':draft'),
      )) {
        const value = JSON.parse(localStorage.getItem(key)!);
        delete value.edits;
        localStorage.setItem(key, JSON.stringify(value));
      }
    });
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await d.getByRole('checkbox', { name: 'Contacts' }).check();
    await d.getByText('Plus tard').click();
    await page.locator('[data-part=priority] [data-action=decide]').click();
    await d.getByRole('button', { name: 'Retour' }).click();
    await expect(d.getByRole('textbox')).toHaveValue('Infobulle');
  },
);

test(
  'R09 · cancel a draft and recover a lost creation before checking Linear',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByText('Partir d’une idée').click();
    await box.getByLabel('Équipe et projet').selectOption('eng');
    for (const name of ['Titre', 'Problème', 'Critères de réussite', 'Périmètre'])
      await box.getByLabel(name).fill(name + ' conservé');
    await box.getByText('Relire le ticket').click();
    await box.getByText('Annuler').click();
    expect(chat.planning.flags.creates).toBe(0);
    await page.reload();
    await expect(page.getByRole('navigation')).toBeVisible();
    await page.keyboard.press('2');
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByText('Partir d’une idée').click();
    await expect(box.getByLabel('Titre')).toHaveValue('Titre conservé');
    await box.getByText('Relire le ticket').click();
    chat.planning.flags.drop = true;
    await box.getByText('Créer le ticket').click();
    await expect(box.getByText('Opération à vérifier')).toBeVisible();
    await page.reload();
    await expect(page.getByRole('navigation')).toBeVisible();
    await page.keyboard.press('2');
    await box.getByText('Vérifier le résultat').click();
    await expect(box.getByText('Création incertaine')).toBeVisible();
    await box.getByText('Vérifier dans Linear').click();
    await expect(box.getByRole('heading', { name: /ENG-42/ })).toBeVisible();
    expect(chat.planning.flags.creates).toBe(1);
  },
);

test(
  'R10 · approve only the plan read, then keep a verification running during arbitration',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 430, height: 680 });
    const { chat } = await open(page, undefined, true, true);
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByLabel('Lien ou identifiant Linear').fill('https://linear.app/demo/issue/ENG-42');
    await page.keyboard.press('Enter');
    await expect(box.getByText('Empreinte de la demande · go-1')).toBeVisible();
    await box.getByText('Autoriser la prise en charge Linear').click();
    await box.getByText('Préparer le plan').click();
    await box.getByText('Modifier').click();
    await box.getByLabel('Changements demandés').fill('Exclure Dossiers');
    await box.getByText('Demander une nouvelle version').click();
    await expect(box.getByText('Exclure Dossiers', { exact: true })).toBeVisible();
    chat.planning.flags.changed = true;
    await box.getByText('Valider le plan · version 2').click();
    await expect(box.getByRole('alert')).toContainText('a changé');
    expect(chat.planning.flags.starts).toBe(0);
    await box.getByText('Recharger la mission').click();
    await box.getByText('Valider le plan · version 3').click();
    await expect(box.getByText(/Permissions API · En activité/)).toBeVisible();
    await expect(box.getByText(/Contacts · Attend une réponse/)).toBeVisible();
    expect(chat.planning.flags.starts).toBe(1);
    await box.getByText('Mettre la mission en pause').click();
    await expect(box.getByText('Vérification · Retenu par la pause')).toBeVisible();
    await box.getByText('Reprendre la mission').click();
    await box.getByRole('button', { name: 'Abandonner' }).click();
    await box.getByText('Confirmer l’abandon').click();
    await expect(box.getByText('Mission abandonnée.')).toBeVisible();
    expect(await box.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
  },
);

test(
  'R09 · an owner can abandon an unobserved creation and keep its identity',
  { tag: '@flow' },
  async ({ page }) => {
    const { chat } = await open(page, undefined, true, true);
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    await box.getByText('Confier ou retrouver une mission').click();
    await box.getByText('Partir d’une idée').click();
    await expect(box.getByLabel('Équipe et projet')).toHaveValue('eng');
    await box.getByLabel('Problème').fill('Exporter les contacts. Sans modifier les dossiers.');
    await page.keyboard.press('Tab');
    await expect(box.getByLabel('Titre')).toHaveValue('Exporter les contacts');
    await box.getByLabel('Critères de réussite').fill('Tester les deux permissions');
    await box.getByLabel('Périmètre').fill('Contacts');
    await box.getByText('Relire le ticket').click();
    await box.getByText('Créer le ticket').click();
    await box.getByRole('button', { name: 'Abandonner' }).click();
    await box.getByText('Confirmer l’abandon').click();
    await expect(box.getByText('Mission abandonnée.')).toBeVisible();
    expect(chat.planning.flags.creates).toBe(1);
    expect(chat.planning.flags.starts).toBe(0);
  },
);

test('R10 · older revisions stay open over a refresh', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, undefined, true, true);
  for (let i = 0; i < 12; i++)
    chat.planning.handle({ action: 'propose', operation: 'mock' + i, epoch: 'test' });
  await page.keyboard.press('2');
  const box = page.getByRole('region', { name: 'Missions Linear' });
  await box.getByText('Confier ou retrouver une mission').click();
  await box.getByLabel('Lien ou identifiant Linear').fill('ENG-42');
  await page.keyboard.press('Enter');
  await box.getByText('Autoriser la prise en charge Linear').click();
  await box.getByText('Versions précédentes').click();
  await box.getByText('Versions plus anciennes').click();
  const first = box.getByRole('heading', { name: /Plan · version 1 / });
  await expect(first).toBeVisible();
  await box.getByText('Recharger la mission').click();
  await expect(box.getByText('Lecture en cours…')).toHaveCount(0);
  await expect(first).toBeVisible();
});

test('R09 · a late mission list never reopens a closed panel', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await open(page, undefined, true, true);
  await page.keyboard.press('2');
  const box = page.getByRole('region', { name: 'Missions Linear' });
  const held = holdRequest('ticket');
  await box.getByText('Confier ou retrouver une mission').click();
  await expect.poll(held.waiting).toBe(true);
  await box.getByText('Fermer les missions').click();
  await expect(box.getByText('Confier ou retrouver une mission')).toBeDisabled();
  held.release({ state: 'ok', version: 1, missions: [] });
  await expect(box.getByText('Confier ou retrouver une mission')).toBeEnabled();
  await expect(box.getByText('Confier ou retrouver une mission')).toBeVisible();
});

test(
  'R09 · close during a refusal, settle it and keep the editable idea',
  { tag: '@flow' },
  async ({ page }) => {
    const { holdRequest } = await open(page, undefined, true, true);
    await page.keyboard.press('2');
    const box = page.getByRole('region', { name: 'Missions Linear' });
    const openMissions = box.getByText('Confier ou retrouver une mission');
    await openMissions.click();
    await box.getByText('Partir d’une idée').click();
    for (const name of ['Titre', 'Problème', 'Critères de réussite', 'Périmètre'])
      await box.getByLabel(name).fill(name + ' conservé');
    await box.getByText('Relire le ticket').click();
    const response = holdRequest('ticket');
    await box.getByText('Créer le ticket').click();
    await expect.poll(response.waiting).toBe(true);
    await box.getByText('Fermer les missions').click();
    response.release({ state: 'ok', version: 1, mission: { id: 'rejected', delivery: 'rejected' } });
    await expect(openMissions).toBeEnabled();
    await openMissions.click();
    await expect(box.getByText('Opération à vérifier')).toHaveCount(0);
    await box.getByText('Partir d’une idée').click();
    await expect(box.getByLabel('Titre')).toHaveValue('Titre conservé');
    await box.getByLabel('Titre').fill('Corrigé');
  },
);

async function result(page: Page) {
  const rig = await open(page, undefined, true, true);
  await page.keyboard.press('p');
  await page.getByText('Affiner les droits').click();
  const entry = page.getByRole('button', { name: 'Voir le résultat' });
  await entry.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog', { name: 'Résultat de la PR' });
  await expect(dialog.getByText('Exporter un contact sans permission')).toBeVisible();
  return { ...rig, dialog, entry, peer: rig.chat.proofs };
}
test(
  'R11 · the owner can inspect a pair, complete a blocked check and retain history after a push',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 720 });
    const { dialog, entry, peer } = await result(page);
    await dialog.getByText('Voir les captures').click();
    const photos = dialog.getByRole('img');
    await expect(photos).toHaveCount(2);
    await expect.poll(() => photos.first().evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(520);
    await expect(dialog.getByText(/"visible": true/)).toBeVisible();
    await expect(dialog.getByText('Aucun appareil tactile disponible.')).toBeVisible();
    expect(await dialog.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
    await dialog.getByText('Compléter', { exact: true }).click();
    await dialog.getByLabel('Comportement observé').fill('Le bouton est désactivé sur mobile.');
    await dialog.getByText('Plus tard').click();
    await page.keyboard.press('Escape');
    await expect(entry).toBeFocused();
    await entry.click();
    await dialog.getByText('Compléter', { exact: true }).click();
    await expect(dialog.getByLabel('Comportement observé')).toHaveValue(
      'Le bouton est désactivé sur mobile.',
    );
    await dialog.getByText('Enregistrer mon observation').click();
    await expect(dialog.getByText(/Vérification manuelle ·/)).toBeVisible();
    await dialog.getByText('Préparer la section Vérifications').click();
    await expect(dialog.locator('pre').filter({ hasText: '## Vérifications' })).toContainText(
      'Le bouton est désactivé',
    );
    peer.push();
    await dialog.getByText('Publier sur la PR').click();
    await expect(dialog.getByRole('status')).toContainText('ont changé');
    expect(peer.flags.posts).toBe(0);
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog.getByText(/Aucun scénario vérifié/)).toBeVisible();
    await expect(dialog.getByText('À rejouer sur cette révision')).toBeVisible();
    await dialog.getByText('Vérifications précédentes').click();
    await expect(dialog.getByText('Le bouton est désactivé sur mobile.')).toBeVisible();
  },
);

test(
  'R11 · sharing the pair is a separate choice and a lost publish reply only checks the receipt',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer, entry } = await result(page);
    await dialog.getByText('Voir les captures').click();
    await dialog.getByText('Préparer le partage des captures').click();
    await expect(dialog.getByText(/historique Git/)).toBeVisible();
    await expect(dialog.getByText(/refs\/heads\/fleet-evidence/)).toBeVisible();
    expect(peer.flags.shared).toBe(0);
    await dialog.getByText('Partager ces deux captures').click();
    await expect(dialog.getByText(/Captures partagées/)).toBeVisible();
    expect(peer.flags.posts).toBe(0);
    await dialog.getByText('Préparer la section Vérifications').click();
    peer.flags.lost = true;
    await dialog.getByText('Publier sur la PR').dblclick();
    await expect(dialog.getByText('Consulter l’opération')).toBeVisible();
    await page.keyboard.press('Escape');
    await entry.click();
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText('Publication confirmée sur GitHub.')).toBeVisible();
    expect(peer.flags.posts).toBe(1);
    expect(peer.flags.shared).toBe(1);
  },
);

test(
  'R11 · a corrupted capture cannot be shared and a correction is checked once',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    peer.flags.corrupt = true;
    await dialog.getByText('Voir les captures').click();
    await expect(dialog.getByText(/Captures incomplètes/)).toBeVisible();
    await expect(dialog.getByRole('img')).toHaveCount(0);
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Préciser le droit requis');
    peer.flags.lost = true;
    await dialog.getByText('Envoyer à l’agent').click();
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText(/Correction enregistrée/)).toBeVisible();
    expect(peer.flags.correct).toBe(1);
  },
);

test(
  'R11 · an uncertain upload leaves text publication available without a second transfer',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    peer.flags.partial = true;
    await dialog.getByText('Voir les captures').click();
    await dialog.getByText('Préparer le partage des captures').click();
    await dialog.getByText('Partager ces deux captures').click();
    await dialog.getByText('Vérifier le partage').click();
    await dialog.getByText('Texte seul').click();
    await expect(dialog.locator('pre').filter({ hasText: '## Vérifications' })).toContainText(
      'Captures indisponibles',
    );
    await dialog.getByText('Publier sur la PR').click();
    await expect(dialog.getByText('Publication confirmée sur GitHub.')).toBeVisible();
    expect(peer.flags.posts).toBe(1);
    expect(peer.flags.shared).toBe(1);
  },
);

test(
  'R11 · a correction with no receipt can be resumed only by hand and with its original key',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer, holdRequest } = await result(page);
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Corriger la saisie');
    const stalled = holdRequest('proof');
    await dialog.getByText('Envoyer à l’agent').click();
    await expect.poll(stalled.waiting).toBe(true);
    const key = () =>
      page.evaluate(() =>
        Object.keys(localStorage).find((k) => k.includes(':proof:') && k.endsWith(':pending')),
      );
    const stored = await key();
    const operation = () => page.evaluate((k) => JSON.parse(localStorage.getItem(k!)!).operation, stored);
    const first = await operation();
    stalled.release('timeout');
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText(/Aucune trace/)).toBeVisible();
    expect(peer.flags.correct).toBe(0);
    for (const state of ['unavailable', 'paused', 'closed', 'unlinked', 'ambiguous']) {
      const retry = holdRequest('proof');
      await dialog.getByText('Envoyer à l’agent').click();
      await expect.poll(retry.waiting).toBe(true);
      retry.release({ state });
      await expect(dialog.getByText('Revérifier cette demande')).toBeVisible({ timeout: 2000 });
      expect(await operation()).toBe(first);
    }
    const timeout = holdRequest('proof');
    const send = dialog.getByText('Envoyer à l’agent');
    await send.click();
    await expect.poll(timeout.waiting).toBe(true);
    timeout.release({ state: 'uncertain' });
    await expect(dialog.getByText(/Délai dépassé/)).toBeVisible();
    await expect(send).toBeDisabled({ timeout: 2000 });
    await expect(dialog.getByText('Consulter l’opération')).toBeVisible();
    await expect(dialog.getByText('Revérifier cette demande')).toHaveCount(0);
    expect(await operation()).toBe(first);
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText(/Aucune trace/)).toBeVisible();
    await expect(send).toBeEnabled();
    peer.flags.lost = true;
    await dialog.getByText('Envoyer à l’agent').click();
    await expect(dialog.getByText('Consulter l’opération')).toBeVisible();
    expect(await operation()).toBe(first);
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText(/Correction enregistrée/)).toBeVisible();
    expect(peer.flags.correct).toBe(1);
  },
);

test(
  'R11 · observations on two scenarios and an unrelated correction have separate drafts',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog } = await result(page);
    await dialog.getByText('Compléter', { exact: true }).click();
    await dialog.getByLabel('Comportement observé').fill('Visible sur mobile');
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Revoir la couleur');
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Tester à nouveau').first().click();
    await dialog.getByLabel('Comportement observé').fill('Visible sur ordinateur');
    await dialog.getByText('Enregistrer mon observation').click();
    await dialog.getByText('Compléter', { exact: true }).click();
    await expect(dialog.getByLabel('Comportement observé')).toHaveValue('Visible sur mobile');
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Demander une correction').click();
    await expect(dialog.getByLabel('Ce qui doit changer')).toHaveValue('Revoir la couleur');
  },
);

test(
  'R11 · the older daemon keeps the board and private dialogue without results',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (board) => {
        board.desktop.proofs = false;
      },
      true,
      true,
    );
    await page.keyboard.press('p');
    await page.getByText('Affiner les droits').click();
    await expect(page.getByText('Voir le résultat')).toHaveCount(0);
    await expect(page.getByText(/Révision ddd/).first()).toBeVisible();
    await page.keyboard.press('2');
    await expect(page.getByRole('textbox').first()).toBeVisible();
  },
);

test(
  'R11 · a failed PR read keeps the private connection and permits an explicit retry',
  { tag: '@flow' },
  async ({ page }) => {
    const { holdRequest } = await open(page, undefined, true, true);
    const hold = holdRequest('proof');
    await page.keyboard.press('p');
    await page.getByText('Affiner les droits').click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    await expect.poll(hold.waiting).toBe(true);
    hold.release({ state: 'unavailable', version: 1 });
    await expect(page.getByText(/Impossible de vérifier cette PR/)).toBeVisible();
    await expect(page.getByText('Demander une correction')).toHaveCount(0);
    await page.getByText('Recharger le résultat').click();
    await expect(page.getByText('Exporter un contact sans permission')).toBeVisible();
  },
);
test(
  'R11 · a new observation never adopts a blocked draft and old scenarios can be replayed after a push',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    await dialog.getByText('Compléter', { exact: true }).click();
    await dialog.getByLabel('Comportement observé').fill('Test mobile');
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Ajouter une vérification').click();
    await expect(dialog.getByLabel('Scénario', { exact: true })).toHaveValue('');
    await dialog.getByText('Plus tard').click();
    peer.push();
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog.getByText('Rejouer ce scénario')).toHaveCount(3);
    await dialog.getByText('Rejouer ce scénario').first().click();
    await expect(dialog.getByLabel('Comportement observé')).toHaveValue('');
    await dialog.getByLabel('Comportement observé').fill('Action affichée');
    await dialog.getByText('Enregistrer mon observation').click();
    await expect(dialog.getByText('Rejouer ce scénario')).toHaveCount(2);
    await expect(dialog.getByText('Action affichée')).toBeVisible();
  },
);
test(
  'R11 · lifting an unconfirmed publication only permits a new owner preview',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    const preview = dialog.getByText('Préparer la section Vérifications');
    peer.flags.rejectedPatch = true;
    await preview.click();
    await dialog.getByText('Publier sur la PR').click();
    await expect(preview).toBeDisabled();
    await dialog.getByText('Vérifier la publication').click();
    await dialog.getByText('Attendre', { exact: true }).click();
    await expect(preview).toBeDisabled();
    await dialog.getByText('Vérifier la publication').click();
    await dialog.getByText('Relire la PR et lever le blocage').click();
    await expect(preview).toBeEnabled();
    expect(peer.flags.posts).toBe(1);
    peer.flags.rejectedPatch = false;
    await preview.click();
    await dialog.getByText('Publier sur la PR').click();
    await expect(dialog.getByText('Publication confirmée sur GitHub.')).toBeVisible();
    expect(peer.flags.posts).toBe(2);
  },
);
test(
  'R11 · the receipt stays visible when GitHub is unreachable after publication',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer, entry } = await result(page);
    await dialog.getByText('Préparer la section Vérifications').click();
    peer.flags.rejectedPatch = true;
    peer.flags.offline = true;
    await dialog.getByText('Publier sur la PR').click();
    await expect(dialog.getByText(/Impossible de vérifier cette PR/)).toBeVisible();
    await expect(dialog.getByText('Consulter l’opération')).toBeVisible();
    await page.keyboard.press('Escape');
    await entry.click();
    await expect(dialog.getByText(/Impossible de vérifier cette PR/)).toBeVisible();
    peer.flags.offline = false;
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText('Publication non retrouvée')).toBeVisible();
    await expect(dialog.getByText('Relire la PR et lever le blocage')).toBeEnabled();
    await dialog.getByText('Attendre', { exact: true }).click();
    await expect(dialog.getByText('Vérifier la publication')).toBeVisible();
    expect(peer.flags.posts).toBe(1);
  },
);

test(
  'R11 · an absent correction key is never spent on a separate observation',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer, holdRequest } = await result(page);
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Corriger la saisie');
    const stalled = holdRequest('proof');
    await dialog.getByText('Envoyer à l’agent').click();
    await expect.poll(stalled.waiting).toBe(true);
    const receipts = () =>
      page.evaluate(() =>
        Object.keys(localStorage)
          .filter((k) => k.includes(':proof:') && k.endsWith(':pending'))
          .map((k) => JSON.parse(localStorage.getItem(k)!).operation),
      );
    const [first] = await receipts();
    stalled.release('timeout');
    await dialog.getByText('Consulter l’opération').click();
    await expect(dialog.getByText(/Aucune trace/)).toBeVisible();
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Compléter', { exact: true }).click();
    await dialog.getByLabel('Comportement observé').fill('Vérification faite');
    peer.flags.lost = true;
    await dialog.getByText('Enregistrer mon observation').click();
    await expect.poll(receipts, { timeout: 3500 }).toHaveLength(2);
    await dialog.getByText('Consulter l’opération', { exact: true }).click();
    await expect(dialog.getByText('Observation enregistrée.')).toBeVisible();
    expect(await receipts()).toEqual([first]);
  },
);

test(
  'R11 · a late original correction never deletes a newer edit when a retry is rejected',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, holdRequest } = await result(page);
    await dialog.getByText('Demander une correction').click();
    const field = dialog.getByLabel('Ce qui doit changer');
    const send = dialog.getByText('Envoyer à l’agent');
    const lookup = dialog.getByText('Consulter l’opération');
    await field.fill('Première correction');
    const lost = holdRequest('proof');
    await send.click();
    await expect.poll(lost.waiting).toBe(true);
    const operation = await page.evaluate(
      () =>
        JSON.parse(
          localStorage.getItem(
            Object.keys(localStorage).find((k) => k.includes(':proof:') && k.endsWith(':pending'))!,
          )!,
        ).operation,
    );
    lost.release('timeout');
    await lookup.click();
    await expect(dialog.getByText(/Aucune trace/)).toBeVisible();
    await field.fill('Correction modifiée');
    const rejected = holdRequest('proof');
    await send.click();
    await expect.poll(rejected.waiting).toBe(true);
    rejected.release('rejected');
    await expect(lookup).toBeEnabled();
    const late = holdRequest('proof');
    await lookup.click();
    await expect.poll(late.waiting).toBe(true);
    late.release({ state: 'waiting', operation, action: 'correct' });
    await expect(dialog.getByText(/Correction enregistrée/)).toBeVisible();
    await expect(field).toHaveValue('Correction modifiée', { timeout: 1500 });
    await dialog.getByText('Plus tard').click();
    await dialog.getByText('Demander une correction').click();
    await expect(field).toHaveValue('Correction modifiée', { timeout: 1500 });
  },
);
test(
  'R11 · a refresh timeout does not retract a confirmed correction',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, peer } = await result(page);
    await dialog.getByText('Demander une correction').click();
    await dialog.getByLabel('Ce qui doit changer').fill('Revoir la mise en page');
    peer.flags.failRefresh = true;
    await dialog.getByText('Envoyer à l’agent').click();
    await expect(dialog.getByText(/Correction enregistrée/)).toBeVisible();
    await expect(dialog.getByText(/Envoi à vérifier/)).toHaveCount(0);
    expect(peer.flags.correct).toBe(1);
  },
);

async function invitation(page: Page) {
  const rig = await result(page);
  const { dialog } = rig;
  const panel = dialog.getByRole('region', { name: 'Première demande de review' });
  await dialog.getByText('Demander une review').click();
  await panel.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await panel.getByLabel('Message de review').fill('Peux-tu vérifier les droits ?');
  await panel.getByText('Relire la demande').click();
  await expect(panel.getByText('Message privé à Léa Martin')).toBeVisible();
  return { ...rig, panel, send: panel.getByText('Confirmer l’envoi dans Slack') };
}

test(
  'R12 · edit the Slack audience and draft, refuse stale consent, then confirm a fresh revision once',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, panel, send, peer, entry } = await invitation(page);
    await panel.getByText('Modifier la demande').click();
    await panel.getByLabel('Destinataire Slack').selectOption('channel');
    await expect(panel).toContainText('sans barre oblique ni barre inversée');
    await expect(panel).toContainText('avant et après');
    await panel.getByLabel('Message de review').fill('Merci de relire la fiche.');
    await page.keyboard.press('Escape');
    await entry.click();
    await dialog.getByText('Demander une review').click();
    await expect(panel.getByLabel('Message de review')).toHaveValue('Merci de relire la fiche.');
    await panel.getByText('Relire la demande').click();
    await expect(panel.getByText('#équipe-contacts · privé')).toBeVisible();
    await expect(panel).toContainText(/[0-9a-f]{40}/);
    await expect(panel.locator('pre')).toContainText('Merci de relire la fiche.');
    await expect(panel.locator('pre')).toContainText('/pull/42#v%C3%A9rifications');
    expect(peer.sending.posts).toBe(0);
    peer.push();
    await send.click();
    await expect(panel.getByRole('status')).toContainText('ont changé');
    expect(peer.sending.posts).toBe(0);
    await dialog.getByText('Recharger le résultat').click();
    await expect(dialog.getByText(/Aucun scénario vérifié/)).toBeVisible();
    await panel.getByText('Relire la demande').click();
    await expect(panel.getByRole('status')).toContainText('Publie');
    await dialog.getByText('Rejouer ce scénario').first().click();
    await dialog.getByLabel('Comportement observé').fill('Lecture seule vérifiée.');
    await dialog.getByText('Enregistrer mon observation').click();
    await dialog.getByText('Préparer la section Vérifications').click();
    await dialog.getByText('Publier sur la PR').click();
    await dialog.getByText('Demander une review').click();
    await panel.getByText('Relire la demande').click();
    peer.sending.lost = true;
    await send.dblclick();
    await expect(panel.getByRole('status')).toContainText('Réponse perdue');
    await page.keyboard.press('Escape');
    await entry.click();
    await dialog.getByText('Retrouver ma demande de review').click();
    await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R12 · delivery stays uncertain through withdrawal and GitHub outage',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, panel, send, peer, entry } = await invitation(page);
    peer.sending.unknown = true;
    await send.click();
    await expect(panel.locator('strong')).toContainText('Envoi à vérifier');
    await panel.getByText('Vérifier dans Slack').click();
    await expect(send).toHaveCount(0);
    await page.keyboard.press('Escape');
    peer.flags.offline = true;
    await entry.click();
    await dialog.getByText('Demander une review').click();
    await panel.getByText('Retirer le suivi').click();
    await panel.getByText('Confirmer le retrait').click();
    await expect(panel.getByRole('status')).toContainText('Suivi retiré');
    peer.sending.unknown = false;
    await panel.getByText('Vérifier dans Slack').click();
    await expect(panel.getByRole('status')).toContainText('Suivi retiré. Message livré');
    await expect(panel.getByText('Relire la demande')).toBeDisabled();
    expect(peer.sending.posts).toBe(1);
  },
);

test('R12 · refused message needs another preview and confirmation', { tag: '@flow' }, async ({ page }) => {
  const { panel, send, peer } = await invitation(page);
  peer.sending.refused = true;
  await send.click();
  await expect(panel.getByRole('status')).toContainText('refusé');
  await expect(send).toHaveCount(0);
  peer.sending.refused = false;
  await panel.getByText('Relire la demande').click();
  expect(peer.sending.posts).toBe(1);
  await send.click();
  await expect(panel.locator('strong')).toContainText('Message livré');
  expect(peer.sending.posts).toBe(2);
});

test(
  'R12 · L5 daemon keeps results and corrections without Slack request controls',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (board) => {
        board.desktop.reviewRequest = false;
      },
      true,
      true,
    );
    await page.keyboard.press('p');
    await page.getByText('Affiner les droits').click();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    await expect(page.getByText('Demander une correction')).toBeVisible();
    await expect(page.getByText('Demander une review')).toHaveCount(0);
  },
);
test(
  'R12 · a detached confirmation preserves a newer pending receipt',
  { tag: '@flow' },
  async ({ page }) => {
    const { send, holdRequest, dialog, entry } = await invitation(page);
    const old = holdRequest('review');
    await send.click();
    await expect.poll(old.waiting).toBe(true);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    const key = await page.evaluate(() => {
      const key = Object.keys(localStorage).find((k) => k.includes(':review:') && k.endsWith(':pending'))!;
      localStorage.setItem(key, JSON.stringify({ operation: 'newer', edit: 'next' }));
      return key;
    });
    old.release({ state: 'changed' });
    await entry.click();
    await expect(dialog.getByText('Retrouver ma demande de review')).toBeVisible();
    expect(await page.evaluate((k) => JSON.parse(localStorage.getItem(k)!).operation, key)).toBe('newer');
  },
);

test(
  'R12 · an invalid Slack timestamp leaves the pending delivery available',
  { tag: '@flow' },
  async ({ page }) => {
    const { send, panel, peer } = await invitation(page);
    peer.sending.unknown = true;
    await send.click();
    await panel.getByLabel(/Horodatage Slack/).fill('123.4');
    await panel.getByText('Vérifier dans Slack').click();
    await expect(panel.getByRole('status')).toContainText('six décimales');
    await expect(panel.locator('strong')).toContainText('Envoi à vérifier');
    await panel.getByLabel(/Horodatage Slack/).fill('123.456789');
    peer.sending.unknown = false;
    await panel.getByText('Vérifier dans Slack').click();
    await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R12 · without space for the receipt the review never leaves Desktop',
  { tag: '@flow' },
  async ({ page }) => {
    const { panel, send, peer } = await invitation(page);
    await page.evaluate(() => {
      const original = Storage.prototype.setItem;
      Storage.prototype.setItem = function (key, value) {
        if (key.includes(':review:') && key.endsWith(':pending'))
          throw new DOMException('Full', 'QuotaExceededError');
        original.call(this, key, value);
      };
    });
    await send.focus();
    await page.keyboard.press('Enter');
    await expect(panel.getByRole('status')).toContainText('Aucun envoi');
    expect(peer.sending.posts).toBe(0);
  },
);

test(
  'R12 · a new observation invalidates a prepared message on the same commit',
  { tag: '@flow' },
  async ({ page }) => {
    const { send, dialog, panel, peer } = await invitation(page);
    peer.flags.shared++;
    await dialog.getByText('Recharger le résultat').click();
    await expect(send).toBeDisabled();
    await expect(panel.getByText(/ont changé/)).toBeVisible();
    expect(peer.sending.posts).toBe(0);
  },
);

test(
  'R12 · the durable request takes over after a timeout and withdrawal needs no extra lookup',
  { tag: '@flow' },
  async ({ page }) => {
    const { send, panel, peer } = await invitation(page);
    peer.sending.unknown = true;
    peer.sending.uncertain = true;
    await send.click();
    await expect(panel.locator('strong')).toContainText('Envoi à vérifier');
    await expect(panel.getByText('Consulter le reçu')).toHaveCount(0);
    peer.sending.unknown = false;
    await panel.getByText('Vérifier dans Slack').click();
    await panel.getByText('Retirer le suivi').click();
    await panel.getByText('Confirmer le retrait').click();
    await expect(panel.getByText('Relire la demande')).toBeEnabled();
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R12 · a receipt read failure keeps the key and describes the failed read',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, panel, send, peer, entry } = await invitation(page);
    peer.sending.lost = true;
    await send.click();
    const status = panel.getByRole('status');
    await expect(status).toContainText('Réponse perdue');
    peer.sending.readError = true;
    const receipt = panel.getByText('Consulter le reçu');
    await receipt.click();
    await expect(status).toContainText('Lecture du reçu impossible');
    await expect(send).toHaveCount(0);
    await page.keyboard.press('Escape');
    await entry.click();
    await dialog.getByText('Retrouver ma demande de review').click();
    await expect(status).toContainText('Lecture du reçu impossible');
    peer.sending.readError = false;
    await receipt.click();
    await expect(receipt).toHaveCount(0);
    await expect(panel.locator('strong')).toContainText('Message livré dans Slack');
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R12 · a restored multiline draft previews the same single line in the original conversation',
  { tag: '@flow' },
  async ({ page }) => {
    const { dialog, panel, entry, peer } = await invitation(page);
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await page.evaluate(() => {
      const key = Object.keys(localStorage).find((k) => k.includes(':review:') && k.endsWith(':draft'))!;
      const draft = JSON.parse(localStorage.getItem(key)!);
      localStorage.setItem(key, JSON.stringify({ ...draft, text: 'Avant\r\net\naprès' }));
    });
    await entry.click();
    await dialog.getByText('Demander une review').click();
    await expect(panel.getByLabel('Message de review')).toHaveValue('Avant et après');
    await expect(panel.getByLabel('Destinataire Slack')).toHaveValue('dm:lea');
    await panel.getByText('Relire la demande').click();
    await expect(panel.locator('pre')).toHaveText(/^Avant et après\nhttps:/);
    expect(peer.sending.posts).toBe(0);
  },
);

test(
  'R13 R14 · track the real check date, reopen the result and withdraw without another send',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 710 });
    const { panel, dialog, peer, send } = await invitation(page);
    await send.click();
    await expect(panel).toContainText('Message livré dans Slack');
    peer.follow('decision');
    await panel.getByText('Actualiser la demande').click();
    await expect(panel).toContainText('Une décision produit');
    await page.keyboard.press('Escape');
    peer.follow('unavailable');
    await page.keyboard.press('2');
    await page.getByText('Ce que je suis pour toi').click();
    const watch = page.locator('[data-part=tracking] [data-part=followup]');
    await expect(watch).toContainText('Suivi à vérifier');
    await expect(watch).toContainText('atelier/portail #42');
    await expect(watch).toContainText('Mission issue-1');
    await expect(watch).toContainText('Dernière lecture réussie');
    await expect(watch).toContainText('Prochaine lecture prévue');
    peer.follow('updated');
    await watch.getByRole('button').focus();
    await page.keyboard.press('Enter');
    await dialog.getByText('Demander une review').click();
    await expect(panel).toContainText('Nouvelle lecture demandée');
    await panel.getByText('Activité du suivi').click();
    await expect(panel).toContainText('Relance Slack · confirmé · Léa Martin');
    await panel.getByText('Retirer le suivi').click();
    await panel.getByText('Confirmer le retrait').click();
    await expect(panel.getByRole('status')).toContainText('Suivi retiré');
    await panel.getByText('Historique des demandes').click();
    await expect(panel).toContainText('Réponse GitHub · confirmé');
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R13 · a disconnected watch reopens with its original receipt and no extra post',
  { tag: '@flow' },
  async ({ page }) => {
    const { peer, panel, send, state, refresh, entry, dialog } = await invitation(page);
    await send.click();
    await expect(panel).toContainText('Message livré dans Slack');
    await page.keyboard.press('Escape');
    state.offline = true;
    await refresh();
    peer.follow('approved');
    state.offline = false;
    await refresh();
    await entry.click();
    await dialog.getByText('Demander une review').click();
    await expect(panel).toContainText('PR approuvée');
    await expect(panel.getByText('Retirer le suivi')).toBeEnabled();
    expect(peer.sending.posts).toBe(1);
  },
);

test(
  'R13 · manual inspection requires an explicit acknowledgement of the linked version',
  { tag: '@flow' },
  async ({ page }) => {
    const { peer, panel, send } = await invitation(page);
    await send.click();
    await expect(panel).toContainText('Message livré dans Slack');
    // An L6 delivery has no watch, activity or inspection reference.
    await expect(panel.locator('[data-part=followup]')).toHaveCount(0);
    await expect(panel.getByText('Examiner le retour')).toHaveCount(0);
    peer.follow('malformed');
    await panel.getByText('Actualiser la demande').click();
    await expect(panel).toContainText('Référence à vérifier sur GitHub');
    await expect(panel.getByText('Examiner le retour')).toHaveCount(0);
    peer.follow('inspect');
    await panel.getByText('Actualiser la demande').click();
    await panel.getByText('Examiner le retour').click();
    await expect(panel).toContainText('#issuecomment-7');
    await panel.getByText('Plus tard', { exact: true }).click();
    await panel.getByText('Examiner le retour').click();
    await panel.getByText('J’ai traité ce retour').click();
    await expect(panel.getByRole('status')).toContainText('Retour traité manuellement');
    await expect(panel.locator('[data-part=followup]')).toContainText('Lecture de la PR prévue.');
    await expect(panel.locator('[data-part=followup]')).not.toContainText('#issuecomment-7');
    await expect(panel.getByText('Examiner le retour')).toHaveCount(0);
    expect(peer.sending.posts).toBe(1);
  },
);
test(
  'R15 · a workday across narrow screens, sleep and reconnect keeps a bounded Fil and one draft',
  { tag: '@flow' },
  async ({ page }) => {
    await page.clock.install();
    await page.setViewportSize({ width: 350, height: 640 });
    const { state, refresh, chat } = await open(page, undefined, true);
    await page.addStyleTag({ content: ':root {font-size:20px}' });
    const draft = 'Zendesk · garde ce brouillon pendant la journée';
    const composer = page.getByRole('textbox', { name: 'Message à Fleet' });
    await page.keyboard.press('2');
    await composer.fill(draft);
    const themes = new Set<string>();
    for (let hour = 0; hour < 10; hour++) {
      await page.emulateMedia({ colorScheme: hour % 2 ? 'dark' : 'light', reducedMotion: 'reduce' });
      await page.getByRole('button', { name: 'Retour au Fil' }).click();
      await expect(page.locator('[data-event]').first()).toBeAttached();
      const main = page.getByRole('main');
      themes.add(await main.evaluate((el) => getComputedStyle(el).color));
      expect(
        await main.evaluate((el) => {
          el.scrollTop = el.scrollHeight;
          return el.scrollTop;
        }),
      ).toBeGreaterThan(0);
      await page.keyboard.press('3');
      state.offline = hour === 4;
      state.latest += 47;
      await page.clock.fastForward(3600000);
      if (state.offline) {
        await expect(page.getByText('Connexion interrompue')).toBeVisible();
        state.offline = false;
      }
      await refresh();
      for (const key of ['4', 'p', '1', '2']) {
        await page.keyboard.press(key);
        expect(
          await page.evaluate(
            () =>
              document.documentElement.scrollWidth <= innerWidth &&
              document.querySelector('main')!.scrollWidth <= innerWidth,
          ),
          key,
        ).toBe(true);
        if (key === '1') {
          const ids = await page
            .locator('[data-event]')
            .evaluateAll((nodes) => nodes.map((el) => el.getAttribute('data-event')));
          expect(ids.length).toBeGreaterThan(0);
          expect(new Set(ids).size).toBe(ids.length);
          expect(ids.length).toBeLessThanOrEqual(200);
        }
      }
      await expect(composer).toHaveValue(draft);
      expect(chat.state.dispatches).toBe(0);
    }
    expect(themes.size).toBe(2);
  },
);

for (const lost of [false, true]) {
  test(
    `R16 · retire one obsolete choice, ${lost ? 'lost reply' : 'immediate readback'}`,
    { tag: '@flow' },
    async ({ page }) => {
      const { peer, panel, send } = await invitation(page);
      await send.click();
      await expect(panel).toContainText('Message livré dans Slack');
      const refresh = panel.getByText('Actualiser la demande');
      const inspect = panel.getByText('Examiner la question précédente');
      peer.follow('decision');
      await refresh.click();
      await expect(panel).toContainText('Une décision produit');
      await expect(inspect).toHaveCount(0);
      peer.follow('obsolete');
      await refresh.click();
      await inspect.click();
      await expect(panel).toContainText('Faut-il inclure les comptes suspendus ?');
      await panel.getByText('Annuler le retrait').click();
      expect(peer.sending.retireCalls).toBe(0);
      await inspect.click();
      peer.sending.retireLost = lost;
      await panel.getByText('Retirer cette question').click();
      await expect(panel.getByRole('status')).toContainText(
        lost ? 'Retrait à vérifier' : 'Question retirée sans réponse',
      );
      if (lost) await refresh.click();
      await expect(inspect).toHaveCount(0);
      await expect(panel.locator('[data-part=followup]')).toContainText('Lecture de la PR prévue.');
      await panel.getByText('Activité du suivi').click();
      await expect(panel).toContainText('Question retirée par le propriétaire');
      await expect(panel).toContainText('q-export');
      await expect(panel).not.toContainText('Faut-il inclure les comptes suspendus ?');
      expect(peer.sending.retireCalls).toBe(1);
      expect(peer.sending.posts).toBe(1);
    },
  );
}
