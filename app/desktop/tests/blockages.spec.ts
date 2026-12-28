import { expect, test, type Page } from '@playwright/test';
import { repositories } from './access';
import { every } from './beside';
import { sessions, type Session } from './blockages';
import { entries } from './queue';
import {
  choose,
  faint,
  filled,
  find,
  headline,
  journal,
  menu,
  open,
  openCheck,
  request,
  source,
  stopped,
  tool,
  unmarked,
} from './rig';
import type { BlockageGap } from '../src/blockages';
import type { Reading } from '../src/desktop';

const now = Date.parse('2026-12-15T10:00:00Z');
const secret = '/Users/owner/clients/secret-path';
const name = 'Agents bloqués';
const main = (page: Page) => page.getByRole('main');
/** What waits, and what the reading leaves out. */
const opening = (page: Page) => page.locator('[data-part=opening]');
const view = (page: Page) => page.getByRole('dialog', { name });
const access = (page: Page) => page.getByRole('dialog', { name: 'Accès par dépôt' });
const queue = (page: Page) => page.getByRole('dialog', { name: 'Toutes les demandes' });
const rows = (page: Page) => view(page).locator('[data-reference]');
const more = (page: Page) => view(page).getByRole('button', { name: 'Afficher la suite' });
const reload = (page: Page) => view(page).getByRole('button', { name: 'Relever à nouveau' });
const editor = (page: Page) => page.locator('[data-part=ask-decision]');

test.use({ timezoneId: 'Europe/Paris' });

const opened = now - 3_600_000;
/** Two open sessions named `iris` are blocked, a third is not, then one `nils` is. */
const pair = () => [...sessions('iris', opened, 'blocked', 'clear', 'blocked'), ...sessions('nils', opened, 'blocked')];
/** 130 blocked sessions: past the board's cut and past one page. */
const crowd = () => Array.from({ length: 65 }, (_, i) => sessions('a' + i, opened, 'blocked', 'blocked')).flat();

function empty(b: Reading) {
  for (const list of Object.values(b.needsYou)) {
    list.items = [];
    list.more = 0;
  }
}

async function start(
  page: Page,
  { items = pair(), adjust, attention = false, checks = false, eligible = false }: {
    items?: Session[];
    adjust?: (b: Reading) => void;
    attention?: boolean;
    checks?: boolean;
    eligible?: boolean;
  } = {},
) {
  const rig = await open(page, adjust, true, true, {
    now,
    eligible,
    prepare: (chat) => {
      chat.blockages.enabled = true;
      chat.blockages.sessions = items;
      chat.queue.enabled = attention;
      chat.access.enabled = checks;
      chat.access.items = repositories('api', false);
    },
  });
  return { ...rig, blockages: rig.chat.blockages };
}

/** The observations that the menu of the bar offers, in its order. */
async function offered(page: Page) {
  const items = (await menu(page)).getByRole('menuitem').filter({ hasText: /^(Agents bloqués|Accès par dépôt)$/ });
  const names = await items.allTextContents();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  return names;
}

async function consult(page: Page, count: number) {
  await tool(page, name);
  await expect(rows(page)).toHaveCount(count);
}

test('G5c · homonyms read apart, dated, and no row leads anywhere', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page);
  const calls = journal(chat);
  await consult(page, 3);
  await expect(view(page).getByText('3 sessions bloquées · 1 non bloquée · 0 sans état établi')).toBeInViewport();
  await expect(view(page).getByText('Relevé de 11:00 · 4 sessions ouvertes sur ce poste')).toBeInViewport();
  await expect(rows(page).nth(0)).toContainText('Iris · session 1 sur 3');
  await expect(rows(page).nth(1)).toContainText('Iris · session 3 sur 3');
  await expect(rows(page).nth(2)).toContainText('Nils');
  await expect(rows(page).nth(2)).not.toContainText('session 1 sur 1');
  for (const [at, item, hour] of [[0, 0, '10:00'], [1, 2, '10:02'], [2, 3, '10:00']] as const) {
    await expect(rows(page).nth(at)).toContainText('Réf. ' + blockages.reference(blockages.sessions[item]).slice(0, 8));
    await expect(rows(page).nth(at)).toContainText('Vu à 11:00');
    await expect(rows(page).nth(at)).toContainText('Session ouverte à ' + hour);
  }
  await expect(view(page).getByText('3 sessions bloquées affichées · fin de la liste')).toBeVisible();
  // What was seen at one time says neither since when, nor what the agent needs.
  await expect(view(page)).not.toContainText(/depuis \d|attend ton aide|attend ta réponse/i);
  await expect(view(page)).toContainText('Ce relevé ne dit ni depuis quand, ni ce que l’agent attend.');
  // Inspection only: the whole view has no way to act on an agent.
  await expect(rows(page).locator('button, a, [role=button], code')).toHaveCount(0);
  await expect(view(page).getByRole('button')).toHaveText(['Fermer', 'Relever à nouveau']);
  await expect(view(page).getByRole('link')).toHaveCount(0);
  await rows(page).nth(1).click();
  await expect(rows(page)).toHaveCount(3);
  // Each reading of the board brings its decision and its conversation with it.
  expect(calls.filter((q) => !('decision' in q || 'conversation' in q))).toEqual([{ blockages: { epoch: 'demo' } }]);
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
});

test('G5c · a host with one word for both says blocked or in error', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page);
  blockages.state = 'blockedOrError';
  await consult(page, 3);
  await expect(view(page).getByText('3 sessions bloquées ou en erreur · 1 non bloquée · 0 sans état établi')).toBeVisible();
  await expect(view(page)).toContainText('3 sessions bloquées ou en erreur affichées');
  for (let i = 0; i < 3; i++) await expect(rows(page).nth(i)).toContainText('Bloqué ou en erreur');
});

test('G5c · an unsafe name or date is said missing, never replaced', { tag: '@flow' }, async ({ page }) => {
  await start(page, { items: [{ id: 'x', agent: null, openedAt: null, state: 'blocked' }] });
  await consult(page, 1);
  await expect(rows(page).first()).toContainText('Agent sans nom lisible');
  await expect(rows(page).first()).toContainText('Ouverture de la session inconnue');
});

test('G5c · the 101st session is reached, and each page keeps its own date', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page, { items: crowd() });
  await consult(page, 100);
  await expect(view(page).getByText('100 sessions bloquées affichées sur 130')).toBeVisible();
  blockages.now = now + 60_000;
  await more(page).click();
  await expect(rows(page)).toHaveCount(130);
  await expect(rows(page).nth(100)).toBeFocused();
  await expect(rows(page).nth(100)).not.toHaveCSS('background-color', 'rgba(0, 0, 0, 0)');
  await expect(rows(page).nth(100)).toHaveAttribute('data-reference', blockages.reference(blockages.sessions[100]));
  await expect(rows(page).nth(99)).toContainText('Vu à 11:00');
  await expect(rows(page).nth(100)).toContainText('Vu à 11:01');
  await expect(view(page).getByText(/Relevé de 11:00 à 11:01 ·/)).toBeInViewport();
  await expect(more(page)).toHaveCount(0);
  const references = await rows(page).evaluateAll((all) => all.map((el) => el.getAttribute('data-reference')));
  expect(new Set(references).size).toBe(130);
  expect(blockages.calls).toEqual([
    { epoch: 'demo' },
    { epoch: 'demo', instance: blockages.instance, cursor: expect.any(String) },
  ]);
});

test('G5c · a reading that lasts gives its end the day only when it is another one', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page, { items: crowd() });
  await consult(page, 100);
  for (const [first, last, said] of [
    ['2026-12-14T20:00:00Z', '2026-12-14T20:01:00Z', 'd’hier, 21:00 à 21:01'],
    ['2026-12-12T20:00:00Z', '2026-12-12T20:01:00Z', 'de samedi, 21:00 à 21:01'],
    ['2026-12-14T22:59:30Z', '2026-12-14T23:00:30Z', 'd’hier, 23:59 jusqu’à 00:00'],
    ['2026-12-13T22:59:30Z', '2026-12-13T23:00:30Z', 'de dimanche, 23:59 jusqu’à hier, 00:00'],
  ]) {
    blockages.now = Date.parse(first);
    await reload(page).click();
    await expect(rows(page)).toHaveCount(100);
    blockages.now = Date.parse(last);
    await more(page).click();
    await expect(view(page).getByText(`Relevé ${said} · 130 sessions ouvertes`)).toBeVisible();
  }
});

// Only a whole population without any block may say that nobody is blocked.
const free = /Aucun agent bloqué/;
for (const [title, items, says, never] of [
  ['nobody blocked', sessions('iris', opened, 'clear', 'clear'), /^Aucun agent bloqué vu au relevé de 11:00\.$/, /sans état établi :|Aucune session/],
  ['no session', [], /^Aucune session ouverte\.$/, free],
  ['a partial observation', sessions('iris', opened, 'clear', 'timeout'), /1 session sans état établi/, free],
  ['nothing settled', sessions('iris', opened, 'foreign', 'unreadable'), /2 sessions sans état établi/, free],
] as [string, Session[], RegExp, RegExp][])
  test(`G5c · ${title} reads as exactly that`, { tag: '@flow' }, async ({ page }) => {
    await start(page, { items });
    await tool(page, name);
    await expect(view(page).getByText(says)).toBeVisible();
    await expect(view(page)).not.toContainText(never);
    await expect(rows(page)).toHaveCount(0);
    await expect(reload(page)).toBeVisible();
  });

test('G5c · every gap shows its own count, trust dialogs first', { tag: '@flow' }, async ({ page }) => {
  const gaps: [BlockageGap, RegExp][] = [
    ['dialog', /^2 sur une demande de confiance de Claude Code$/],
    ['foreign', /^1 hors du terminal géré par Fleet$/],
    ['transition', /^1 en ouverture ou en fermeture$/],
    ['identity', /^1 sans processus identifié$/],
    ['background', /^1 avec un autre programme au premier plan$/],
    ['pane', /^1 au terminal introuvable ou en double$/],
    ['unknown', /^1 dans un état inconnu de Fleet$/],
    ['unreadable', /^1 illisible$/],
    ['timeout', /^1 sans réponse à temps$/],
    ['skipped', /^1 non lue, faute de temps$/],
  ];
  await start(page, { items: sessions('iris', opened, 'blocked', 'dialog', ...gaps.map(([gap]) => gap)) });
  await consult(page, 1);
  await expect(view(page).getByText('1 session bloquée · 0 non bloquée · 11 sans état établi')).toBeInViewport();
  const list = view(page).getByRole('list', { name: 'Sessions sans état établi' });
  await expect(list.getByRole('listitem')).toHaveText(gaps.map(([, says]) => says));
  await expect(view(page)).toContainText('11 sessions sans état établi. Un blocage reste possible.');
  await expect(list).toHaveCSS('font-size', '14px');
  await expect(view(page).getByText(/Ce relevé ne dit ni depuis quand/)).toHaveCSS('font-size', '14px');
});

test('G5c · a cut observation says what it leaves out and offers no next page', { tag: '@flow' }, async ({ page }) => {
  await start(page, { items: [...crowd(), ...sessions('late', opened, 'skipped')] });
  await consult(page, 100);
  await expect(view(page).getByText('100 sessions bloquées affichées sur 130')).toBeVisible();
  await expect(view(page).getByText(/Relevé interrompu faute de temps : les 30 autres sessions ne peuvent pas être affichées/)).toBeInViewport();
  await expect(more(page)).toHaveCount(0);
});

test('G5c · busy on the first page shows no list and waits', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page);
  blockages.absent = 'busy';
  await tool(page, name);
  await expect(view(page).getByText(/Un autre relevé est en cours/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await expect(view(page)).not.toContainText(/Aucun agent|Aucune session/);
  await expect(reload(page)).toBeFocused();
  expect(blockages.calls).toHaveLength(1);
  blockages.absent = undefined;
  await reload(page).click();
  await expect(rows(page)).toHaveCount(3);
  expect(blockages.calls[1]).toEqual({ epoch: 'demo' });
});

test('G5c · busy later keeps the dated list, without a retry', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page, { items: crowd() });
  await consult(page, 100);
  blockages.absent = 'busy';
  await more(page).click();
  await expect(view(page).getByText(/Un autre relevé est en cours/)).toBeInViewport();
  await expect(rows(page)).toHaveCount(100);
  expect(blockages.calls).toHaveLength(2);
  blockages.absent = undefined;
  await more(page).click();
  await expect(rows(page)).toHaveCount(130);
  await expect(view(page).getByText(/Un autre relevé est en cours/)).toHaveCount(0);
});

test('G5c · without the capability nothing new is offered or asked', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(
    page,
    (b) => {
      empty(b);
      b.needsYou.blocked = { items: [{ name: 'iris' }], more: 1 };
    },
    true,
    true,
    {
      now,
      eligible: false,
      prepare: (chat) => {
        chat.queue.enabled = true;
        chat.access.enabled = true;
      },
    },
  );
  expect(await offered(page)).toEqual(['Accès par dépôt']);
  // Older peers keep their terminal guidance, on the board and in the queue.
  await openCheck(page);
  await expect(request(page)).toContainText('Iris, à vérifier\u00a0:');
  await expect(request(page)).toContainText('fleet control');
  await expect(request(page).getByRole('button', { name: /agents bloqués/ })).toHaveCount(0);
  await expect(opening(page)).toContainText('Une demande n’est pas dans ce relevé. Consulte le détail sur ce poste avec fleet control');
  await find(page, 'Toutes les demandes');
  await expect(queue(page).getByRole('note')).toContainText(/Agents bloqués · Consulte le détail sur ce poste avec fleet control/);
  await expect(queue(page).getByRole('button', { name: /agents bloqués/ })).toHaveCount(0);
  expect(rig.chat.blockages.calls).toEqual([]);
});

test('G5c · alone, it is reached with an empty board and reads nothing else', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { adjust: empty });
  await expect(page.getByRole('button', { name: 'Toutes les demandes' })).toHaveCount(0);
  expect(await offered(page)).toEqual([name]);
  await expect(request(page)).toHaveCount(0);
  await expect(headline(page)).toContainText('Rien ne t’attend.');
  await consult(page, 3);
  await expect(view(page).getByRole('button', { name: 'Retour aux demandes' })).toHaveCount(0);
  expect(chat.queue.calls).toEqual([]);
  expect(chat.access.calls).toEqual([]);
});

test('G5c · a blocked-only summary leads straight to the agents', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page, {
    attention: true,
    checks: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.blocked = { items: [{ name: 'iris' }, { name: 'iris' }], more: 1 };
    },
  });
  await expect(opening(page)).not.toContainText(/attend ton aide|attend ta réponse/i);
  await expect(headline(page)).toContainText('Deux vérifications t’attendent.');
  await openCheck(page);
  await expect(request(page).locator('h2')).toHaveText('Cet agent est bloqué.');
  await expect(opening(page)).not.toContainText('fleet control');
  await expect(opening(page).getByRole('button', { name: /^(Voir|Consulter|Toutes)/ })).toHaveText(['Voir les agents bloqués', 'Voir les agents bloqués']);
  const link = request(page).getByRole('button', { name: 'Voir les agents bloqués' });
  expect(blockages.calls).toHaveLength(0);
  await link.press('Enter');
  await expect(rows(page)).toHaveCount(3);
  // The board's count and this one answer two questions: neither corrects the other.
  await expect(view(page)).toContainText('Un relevé daté, distinct du résumé de l’accueil.');
  await page.keyboard.press('Escape');
  await expect(link).toBeFocused();
  expect(chat.queue.calls).toEqual([]);
  expect(chat.access.calls).toEqual([]);
});

test('G5c · the summary offers each route its needs call for', { tag: '@flow' }, async ({ page }) => {
  let blocked = 2;
  let trust = 1;
  const rig = await start(page, {
    attention: true,
    checks: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.blocked.more = blocked;
      b.needsYou.trust.more = trust;
      b.needsYou.unknown.more = 1;
    },
  });
  const routes = opening(page).getByRole('button');
  await expect(opening(page)).toContainText('Quatre demandes ne sont pas dans ce relevé.');
  await expect(routes).toHaveText(['Toutes les demandes', 'Voir les agents bloqués', 'Voir les accès']);
  await expect(opening(page)).not.toContainText('fleet control');
  blocked = 0;
  await rig.refresh();
  await expect(routes).toHaveText(['Toutes les demandes', 'Voir les accès']);
  [blocked, trust] = [1, 1];
  rig.chat.access.enabled = false;
  await rig.refresh();
  // What no route reaches keeps its own guidance.
  await expect(routes).toHaveText(['Toutes les demandes', 'Voir les agents bloqués']);
  await expect(opening(page)).toContainText(/Consulte le détail sur ce poste avec fleet control/);
});

test('G5c · the queue leads to the agents and back, one private list at a time', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page, {
    attention: true,
    checks: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.blocked.more = 3;
      b.needsYou.unknown.more = 2;
    },
  });
  chat.queue.items = entries('unknown', 2, now, 'u');
  const all = page.getByRole('button', { name: 'Toutes les demandes' });
  await all.click();
  const apart = queue(page).getByRole('note', { name: 'Hors de cette liste' });
  await expect(apart).toContainText('Un résumé partiel du relevé.');
  await expect(apart).not.toContainText('fleet control');
  await expect(apart.getByRole('button')).toHaveText(['Voir les agents bloqués', 'Voir les accès par dépôt']);
  await apart.getByRole('button', { name: 'Voir les agents bloqués' }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(queue(page)).toHaveCount(0);
  await view(page).getByRole('button', { name: 'Retour aux demandes' }).click();
  await expect(view(page)).toHaveCount(0);
  await expect(queue(page).locator('[data-reference]')).toHaveCount(2);
  expect(chat.queue.calls).toHaveLength(2);
  expect(blockages.calls).toHaveLength(1);
  expect(chat.access.calls).toEqual([]);
  await apart.getByRole('button', { name: 'Voir les agents bloqués' }).click();
  await expect(rows(page)).toHaveCount(3);
  await page.keyboard.press('Escape');
  await expect(all).toBeFocused();
});

test('G5c · the menu reads the chosen observation only, by keyboard', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page, { checks: true, adjust: empty });
  // The menu of the bar is the only way to them.
  await expect(main(page).getByRole('button', { name: /Agents bloqués|Accès par dépôt|Vérif/ })).toHaveCount(0);
  const items = page.getByRole('menuitem');
  const blocked = items.filter({ hasText: name });
  await source(page).focus();
  await page.keyboard.press('Enter');
  await expect(items).toHaveText([
    'Tous les sujets',
    /^Actualiser/,
    'Diagnostic',
    'Agents bloqués',
    'Accès par dépôt',
    /^Raccourcis/,
  ]);
  await expect(items.nth(0)).toBeFocused();
  // Opening it or leaving it reads nothing, and no letter leaves the space.
  await page.keyboard.press('p');
  await page.keyboard.press('Escape');
  await expect(items).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  expect([blockages.calls, chat.access.calls]).toEqual([[], []]);

  await page.keyboard.press('Enter');
  await expect(items.nth(0)).toBeFocused();
  // Past the two sources, « Actualiser » and « Diagnostic ».
  for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowDown');
  await expect(blocked).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(rows(page)).toHaveCount(3);
  await expect(view(page).getByRole('button', { name: 'Fermer' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([1, 0]);

  await page.keyboard.press('Enter');
  await expect(items.nth(0)).toBeFocused();
  for (let i = 0; i < 6; i++) await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await expect(access(page).locator('[data-reference]')).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([1, 1]);

  // The pointer takes the same way and gets the same focus back.
  await source(page).click();
  await blocked.click();
  await expect(rows(page)).toHaveCount(3);
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
});

test('G5c · a tool that leaves an open menu keeps its line, does nothing and opens no neighbour', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust: empty });
  const item = (await menu(page)).getByRole('menuitem', { name });
  await item.focus();
  const place = await item.boundingBox();
  rig.blockages.enabled = false;
  await page.clock.runFor(6_000);
  await expect(item).toBeDisabled();
  await expect(item).toBeFocused();
  expect(await item.boundingBox()).toEqual(place);
  await page.keyboard.press('Enter');
  await page.clock.runFor(1_000);
  expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
  await expect(access(page)).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.clock.runFor(1_000);
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  // Opened again, the menu holds what Fleet offers now.
  await menu(page);
  await expect(item).toHaveCount(0);
  await expect(page.getByRole('menuitem', { name: 'Accès par dépôt' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.clock.runFor(1_000);
  const draft = page.getByRole('textbox', { name: 'Message à Fleet' });
  await draft.fill('Toujours ici');
  rig.blockages.enabled = true;
  await page.clock.runFor(6_000);
  rig.chat.access.enabled = false;
  await page.clock.runFor(6_000);
  await expect(draft).toBeFocused();
  await expect(draft).toHaveValue('Toujours ici');
});

test('G5c · a choice made after the link dropped reads nothing', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust: empty });
  const item = (await menu(page)).getByRole('menuitem', { name });
  await expect(item).toBeEnabled();
  const held = rig.holdRequest('snapshot');
  await page.clock.runFor(6_000);
  await expect.poll(held.waiting).toBe(true);
  held.release('unavailable');
  await expect(item).toBeDisabled();
  await item.click({ force: true });
  await page.clock.runFor(1_000);
  await expect(view(page)).toHaveCount(0);
  expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
});

test('G5c · access needs alone come first in the queue, the menu keeps its order', { tag: '@flow' }, async ({ page }) => {
  await start(page, {
    checks: true,
    attention: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.trust.more = 1;
    },
  });
  expect(await offered(page)).toEqual(['Agents bloqués', 'Accès par dépôt']);
  await find(page, 'Toutes les demandes');
  await expect(queue(page).getByRole('note').getByRole('button')).toHaveText([
    'Voir les accès par dépôt',
    'Voir les agents bloqués',
  ]);
});

test('G5c · an error says nothing of the host and reads nothing by itself', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const held = rig.holdRequest('blockages');
  await tool(page, name);
  await expect.poll(held.waiting).toBe(true);
  held.release(secret);
  await expect(view(page).getByText(/Hors connexion/)).toBeVisible();
  await expect(reload(page)).toBeFocused();
  await page.waitForTimeout(150);
  expect(rig.blockages.calls).toHaveLength(0);
  expect(held.calls()).toBe(1);
  await expect(page.locator('body')).not.toContainText(secret);
});

test('G5c · only a gesture observes the agents, never the polling', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let reads = 0;
  const { blockages } = await start(page, {
    adjust: (b) => {
      b.at = new Date(now + 1000 * ++reads).toISOString();
      b.needsYou.blocked.more = reads;
    },
  });
  const poll = async () => {
    for (let i = 0; i < 3; i++) {
      const before = reads;
      await page.clock.runFor(6_000);
      await expect.poll(() => reads).toBeGreaterThan(before);
    }
  };
  await poll();
  expect(blockages.calls).toHaveLength(0);
  await consult(page, 3);
  await poll();
  expect(blockages.calls).toHaveLength(1);
  await expect(rows(page)).toHaveCount(3);
});

test('G5c · a change between pages ends the list, never page one', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page, { items: crowd() });
  await consult(page, 100);
  blockages.sessions[120].state = 'clear';
  await more(page).click();
  await expect(view(page).getByText(/Les sessions ont changé ou le relevé a expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await expect(reload(page)).toBeFocused();
  expect(blockages.calls).toHaveLength(2);
  await reload(page).click();
  await expect(rows(page)).toHaveCount(100);
  expect(blockages.calls[2]).toEqual({ epoch: 'demo' });
});

test('G5c · a traversal past its term ends without another page', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page, { items: crowd() });
  await consult(page, 100);
  blockages.now = now + 120_000;
  await more(page).click();
  await expect(view(page).getByText(/Les sessions ont changé ou le relevé a expiré/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
});

for (const cause of ['a restart', 'another journal', 'a failed board read', 'a lost capability'] as const)
  test(`G5c · ${cause} erases the list`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let epoch = 'demo';
    const rig = await start(page, { adjust: (b) => void (b.desktop.feed.cursor.epoch = epoch) });
    const { blockages, chat } = rig;
    await consult(page, 3);
    if (cause === 'a restart') chat.queue.restart();
    if (cause === 'another journal') epoch = 'another';
    if (cause === 'a lost capability') blockages.enabled = false;
    if (cause === 'a failed board read') {
      const held = rig.holdRequest('snapshot');
      await page.clock.runFor(6_000);
      await expect.poll(held.waiting).toBe(true);
      held.release('unavailable');
    } else await page.clock.runFor(6_000);
    if (cause === 'a lost capability' || cause === 'another journal') {
      await expect(view(page)).toHaveCount(0);
      expect(await offered(page)).toEqual(cause === 'another journal' ? [name] : []);
    } else {
      await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
      await expect(view(page)).not.toContainText(/iris|sessions ouvertes/);
    }
    expect(blockages.calls).toHaveLength(1);
  });

test('G5c · a page read before closing or a restart never lands after it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page);
  const old = rig.blockages.handle({ epoch: 'demo' });
  const held = rig.holdRequest('blockages');
  await tool(page, name);
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  const next = rig.holdRequest('blockages');
  await tool(page, name);
  await expect.poll(next.waiting).toBe(true);
  held.release(old);
  await page.clock.runFor(150);
  await expect(rows(page)).toHaveCount(0);
  rig.chat.queue.restart();
  await page.clock.runFor(6_000);
  await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
  next.release(old);
  await page.clock.runFor(150);
  await expect(rows(page)).toHaveCount(0);
});

test('G5c · a refusal removes the list and every entry to it', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page, {
    items: crowd(),
    checks: true,
    adjust: (b) => void (b.needsYou.blocked.more = 2),
  });
  await opening(page).getByRole('button', { name: 'Voir les agents bloqués' }).click();
  await expect(rows(page)).toHaveCount(100);
  rig.options.refuse = true;
  await more(page).click();
  await expect(view(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: /agents bloqués/i })).toHaveCount(0);
  expect(await offered(page)).toEqual([]);
  await expect(page.getByRole('navigation', { name: 'Espaces' })).toBeVisible();
});

test('G5c · another source starts empty and names its own host', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page, 3);
  await page.keyboard.press('Escape');
  await choose(page, 'macbook-work');
  await expect(source(page)).toHaveAccessibleName(/macbook-work, tout est à jour/);
  await expect(view(page)).toHaveCount(0);
  rig.blockages.calls.length = 0;
  await consult(page, 3);
  expect(rig.blockages.calls).toEqual([{ epoch: 'demo' }]);
  await expect(view(page).getByText(/sessions ouvertes sur macbook-work/)).toBeVisible();
  await expect(view(page)).not.toContainText('ce poste');
});

test('G5c · a later page cannot predate the preceding observation', { tag: '@flow' }, async ({ page }) => {
  const items = Array.from({ length: 201 }, (_, i) => sessions('agent' + i, opened, 'blocked')).flat();
  const { blockages } = await start(page, { items });
  await consult(page, 100);
  blockages.now += 60_000;
  await more(page).click();
  await expect(rows(page)).toHaveCount(200);
  blockages.now -= 30_000;
  await more(page).click();
  await expect(view(page).getByText(/Réponse de Fleet illisible/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  expect(blockages.calls).toHaveLength(3);
});

for (const changed of ['a repeated row', 'other counts', 'other reasons', 'another traversal', 'a different runtime state'])
  test(`G5c · a continuation with ${changed} is not spliced in`, { tag: '@flow' }, async ({ page }) => {
    const { blockages } = await start(page, { items: [...crowd(), ...sessions('late', opened, 'clear', 'timeout')] });
    const handle = blockages.handle;
    let first: ReturnType<typeof handle>;
    blockages.handle = (q) => {
      const result = handle(q);
      if (typeof result !== 'object' || result.state !== 'page') return result;
      if (!('cursor' in q)) return (first = result);
      if (typeof first !== 'object' || first.state !== 'page') return result;
      if (changed === 'a repeated row') result.rows[0] = first.rows[10];
      if (changed === 'other counts') {
        result.counts.clear += 1;
        result.counts.open += 1;
      }
      if (changed === 'other reasons') Object.assign(result.counts.reasons, { timeout: 0, unreadable: 1 });
      if (changed === 'another traversal') result.evaluatedAt += 1;
      if (changed === 'a different runtime state') {
        for (const row of result.rows) row.state = 'blockedOrError';
      }
      return result;
    };
    await consult(page, 100);
    await more(page).click();
    await expect(view(page).getByText(/Réponse de Fleet illisible/)).toBeVisible();
    await expect(rows(page)).toHaveCount(0);
  });

test('G5c · the view leaves drafts alone, stores nothing and shows no path', { tag: '@flow' }, async ({ page }) => {
  const traces: string[] = [];
  page.on('console', (m) => traces.push(m.text()));
  page.on('pageerror', (e) => traces.push(String(e)));
  const { chat } = await start(page, { checks: true });
  await editor(page).getByRole('radio', { name: /Griser/ }).check();
  await editor(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await editor(page).getByRole('textbox').fill('Même présentation');
  const stored = () => page.evaluate(() => JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage }));
  const before = await stored();
  const top = await main(page).evaluate((el) => el.scrollTop);
  await tool(page, name);
  await expect(rows(page)).toHaveCount(3);
  expect(await view(page).innerHTML()).not.toMatch(/\/(Users|home|tmp)\//);
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
  expect(await main(page).evaluate((el) => el.scrollTop)).toBe(top);
  await expect(editor(page).getByRole('textbox')).toHaveValue('Même présentation');
  expect(await stored()).toBe(before);
  expect(chat.decisions.calls).toEqual([]);
  expect(traces).toEqual([]);
});

// The compact decision must not pay for the second observation.
for (const eligible of [false, true])
  test(`G5c · both observations cost the decision no height, ${eligible ? 'with' : 'without'} a line above the field`, { tag: '@component' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 650 });
    const eight = (b: Reading) => {
      const [first] = b.needsYou.questions.items;
      b.needsYou.questions.items = Array.from({ length: 8 }, (_, i) => (i ? { ...first, id: 'q' + i } : first));
    };
    const rig = await start(page, { attention: true, checks: true, eligible, adjust: eight });
    const top = async () => Math.round((await editor(page).boundingBox())!.y);
    await expect(source(page)).toBeInViewport();
    await expect(headline(page)).toHaveText(/Huit décisions t’attendent\./);
    const both = await top();
    rig.blockages.enabled = false;
    await rig.refresh();
    expect(await offered(page)).toEqual(['Accès par dépôt']);
    expect(both).toBeLessThanOrEqual(await top());
  });

for (const [width, height] of [[900, 650], [1280, 800], [1680, 910]] as const)
  for (const colorScheme of ['light', 'dark'] as const)
    test(`G5c · the agents read at ${width}×${height} ${colorScheme}`, { tag: '@component' }, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ colorScheme });
      const { blockages } = await start(page, {
        items: [...crowd(), ...sessions('iris', opened, 'clear', 'dialog', 'timeout')],
        attention: true,
        checks: true,
      });
      blockages.state = 'blockedOrError';
      await source(page).press('Enter');
      await expect(page.getByRole('menu')).toBeInViewport({ ratio: 1 });
      await page.getByRole('menuitem', { name }).press('Enter');
      await expect(rows(page)).toHaveCount(100);
      expect(await filled(page)).toEqual([]);
      expect(await faint(page)).toEqual([]);
      expect(await faint(page, 'texts')).toEqual([]);
      expect(await unmarked(page)).toEqual([]);
      // The dialog scrolls once, downwards only.
      const scrolls = await view(page).evaluate((el) =>
        [el, ...el.querySelectorAll('*')]
          .filter((x) => /auto|scroll/.test(getComputedStyle(x).overflowY) && x.scrollHeight > x.clientHeight + 1)
          .map((x) => x.scrollWidth <= x.clientWidth),
      );
      expect(scrolls).toEqual([true]);
      // Without a button on the rows, the keyboard still reaches the end of the list.
      await view(page).getByRole('list', { name: 'Sessions bloquées ou en erreur' }).focus();
      await page.keyboard.press('End');
      await expect(rows(page).nth(99)).toBeInViewport();
    });

test('I2 review · empty roster reaches a dated check only by gesture, returning to the field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const { chat } = await start(page, { checks: true, adjust(b) {
    empty(b);
    b.desktop.agents = [];
    b.desktop.missions = [];
    b.desktop.others = [];
  } });
  const check = (await every(page)).getByRole('button', { name: 'Voir les agents bloqués' });
  await expect(check).toBeVisible();
  await page.keyboard.press('Escape');
  await page.setViewportSize({ width: 900, height: 650 });
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill('Mon brouillon');
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Tous les sujets');
  await page.keyboard.press('Enter');
  await expect(check).toBeVisible();
  expect(chat.blockages.calls).toEqual([]);
  await check.click();
  await expect(rows(page)).toHaveCount(3);
  expect(chat.blockages.calls).toHaveLength(1);
  await page.keyboard.press('Escape');
  await expect(check).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(input).toBeFocused();
  await expect(input).toHaveValue('Mon brouillon');
  expect(chat.access.calls).toEqual([]);
});

test('I2 review · duplicate access summaries lead to one explicit list, never a guessed repository', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { checks: true, adjust(b) {
    empty(b);
    b.needsYou.trust.items = [{ project: 'api' }, { project: 'api' }];
  } });
  chat.access.items = repositories('api', false, false);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('api');
  const group = page.getByRole('group', { name: 'À vérifier' });
  await expect(group.getByRole('option')).toHaveCount(1);
  await expect(group.getByRole('option')).toContainText('Accès par dépôt');
  expect(chat.access.calls).toHaveLength(0);
  await group.getByRole('option').click();
  await expect(access(page)).toContainText('dépôt 1 sur 2');
  await expect(access(page)).toContainText('dépôt 2 sur 2');
  expect(chat.access.calls).toHaveLength(1);
  expect(chat.blockages.calls).toHaveLength(0);
});

test('I2 review · dropping the link while searching for duplicate repositories makes no private read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust(b) {
    empty(b);
    b.needsYou.trust.items = [{ project: 'api' }, { project: 'api' }];
  } });
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('api');
  const item = page.getByRole('group', { name: 'À vérifier' }).getByRole('option');
  await expect(item).toContainText('Accès par dépôt');
  const held = rig.holdRequest('snapshot');
  await page.clock.runFor(6_000);
  await expect.poll(held.waiting).toBe(true);
  held.release('unavailable');
  await expect(stopped(page)).toContainText('Relevé indisponible depuis');
  await item.click();
  await expect(access(page)).toHaveCount(0);
  await expect(page.getByText('Absent du dernier relevé')).toBeVisible();
  expect(rig.chat.access.calls).toEqual([]);
});

for (const [change, drop] of [
  ['the link fell', false],
  ['Fleet stopped offering it', true],
] as const)
  test(`A tool found before ${change} opens nothing and says so`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let gone = false;
    const rig = await start(page, {
      checks: true,
      adjust: (board) => {
        empty(board);
        board.sources[0].stale = gone;
      },
    });
    await page.keyboard.press('p');
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox').fill('bloqués');
    const item = page.getByRole('group', { name: 'Menu' }).getByRole('option');
    await expect(item).toHaveText(name);
    if (drop) {
      gone = true;
      rig.blockages.enabled = false;
      await page.clock.runFor(6_000);
      // The reading without the tool also has a late source. Once its line shows, the page has that reading.
      await expect(page.locator('[data-part=late]')).toContainText('GitHub ne répond plus');
    } else {
      const held = rig.holdRequest('snapshot');
      await page.clock.runFor(6_000);
      await expect.poll(held.waiting).toBe(true);
      held.release('unavailable');
      await expect(stopped(page)).toContainText('Relevé indisponible depuis');
    }
    await item.click();
    await expect(page.locator('#notices')).toHaveText(name + ' · Absent du dernier relevé');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    // A tool opens over the page and moves nothing. One that is gone does not either.
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Mes PR');
    expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
  });
