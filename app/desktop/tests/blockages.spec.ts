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
  machine,
  menu,
  offers,
  open,
  openCheck,
  places,
  poll,
  request,
  source,
  stopped,
  today,
  unmarked,
  visit,
} from './rig';
import type { BlockageGap } from '../src/blockages';
import type { Reading } from '../src/desktop';

const now = Date.parse('2026-12-15T10:00:00Z');
const secret = '/Users/owner/clients/secret-path';
const name = 'Agents bloqués';
const main = (page: Page) => page.getByRole('main');
/** What waits, and what the reading leaves out. */
const opening = (page: Page) => page.locator('[data-part=top]');
/** Each list is a part of the page of its machine. */
const view = (page: Page) => page.getByRole('region', { name: 'Terminaux', exact: true });
const access = (page: Page) => page.getByRole('region', { name: 'Accès', exact: true });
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
  b.desktop.missions = [];
  if (b.prs) {
    b.prs.groups = [];
    b.prs.requests = [];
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

async function consult(page: Page, count: number) {
  await find(page, name);
  await expect(rows(page)).toHaveCount(count);
}

test('G5c · homonyms read apart, dated, and no row leads anywhere', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page);
  const calls = journal(chat);
  await consult(page, 3);
  await expect(view(page).getByText('3 sessions bloquées.', { exact: true })).toBeInViewport();
  await expect(view(page).getByText('4 sessions ouvertes · relevé de 11:00')).toBeInViewport();
  await expect(rows(page).nth(0)).toContainText('Iris · session 1 sur 3');
  await expect(rows(page).nth(1)).toContainText('Iris · session 3 sur 3');
  await expect(rows(page).nth(2)).toContainText('Nils');
  await expect(rows(page).nth(2)).not.toContainText('session 1 sur 1');
  for (const [at, item, hour] of [[0, 0, '10:00'], [1, 2, '10:02'], [2, 3, '10:00']] as const) {
    await expect(rows(page).nth(at)).toContainText('Réf. ' + blockages.reference(blockages.sessions[item]).slice(0, 8));
    await expect(rows(page).nth(at)).toContainText('Vu bloqué à 11:00');
    await expect(rows(page).nth(at)).toContainText('Session ouverte à ' + hour);
  }
  await expect(more(page)).toHaveCount(0);
  // What was seen at one time says neither since when, nor what the agent needs.
  await expect(view(page)).not.toContainText(/depuis \d|attend ton aide|attend ta réponse/i);
  await expect(view(page)).toContainText('Ce relevé ne dit ni depuis quand, ni ce que l’agent attend.');
  await expect(view(page)).toContainText('Ouvre son terminal sur cette machine, puis relève à nouveau les sessions.');
  await expect(rows(page).locator('[data-tone=attention]')).toHaveCount(3);
  // Inspection only: the whole list has no way to act on an agent.
  await expect(rows(page).locator('button, a, [role=button], code')).toHaveCount(0);
  await expect(view(page).getByRole('button')).toHaveText(['Relever à nouveau']);
  await expect(view(page).getByRole('link')).toHaveCount(0);
  await rows(page).nth(1).click();
  await expect(rows(page)).toHaveCount(3);
  // Each reading of the board brings its decision and its conversation with it.
  expect(calls.filter((q) => !('decision' in q || 'conversation' in q))).toEqual([{ blockages: { epoch: 'demo' } }]);
  await page.keyboard.press('Escape');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
});

test('G5c · a host with one word for both says blocked or in error', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page);
  blockages.state = 'blockedOrError';
  await consult(page, 3);
  await expect(view(page).getByText('3 sessions bloquées ou en erreur.', { exact: true })).toBeVisible();
  for (let i = 0; i < 3; i++) await expect(rows(page).nth(i)).toContainText('Vu bloqué ou en erreur à 11:00');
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
  await expect(view(page).getByText('100 affichées sur 130')).toBeVisible();
  blockages.now = now + 60_000;
  await more(page).press('Enter');
  await expect(rows(page)).toHaveCount(130);
  await expect(rows(page).nth(100)).toBeFocused();
  await expect(rows(page).nth(100)).toHaveCSS('outline-style', 'solid');
  await expect(rows(page).nth(100)).toHaveAttribute('data-reference', blockages.reference(blockages.sessions[100]));
  await expect(rows(page).nth(99)).toContainText('Vu bloqué à 11:00');
  await expect(rows(page).nth(100)).toContainText('Vu bloqué à 11:01');
  await expect(view(page).getByText('130 sessions ouvertes · relevé de 11:00 à 11:01')).toBeVisible();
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
    await expect(view(page).getByText(`130 sessions ouvertes · relevé ${said}`, { exact: true })).toBeVisible();
  }
});

// Only a whole population without any block may say that nobody is blocked.
const free = /Aucun agent/;
for (const [title, items, says, never] of [
  ['nobody blocked', sessions('iris', opened, 'clear', 'clear'), /^Aucun agent n’attend dans un terminal\. Toutes les sessions ont été lues\.$/, /sans état établi|Aucune session/],
  ['no session', [], /^Aucune session ouverte\.$/, free],
  ['a partial observation', sessions('iris', opened, 'clear', 'timeout'), /1 session sans état établi/, free],
  ['nothing settled', sessions('iris', opened, 'foreign', 'unreadable'), /2 sessions sans état établi/, free],
] as [string, Session[], RegExp, RegExp][])
  test(`G5c · ${title} reads as exactly that`, { tag: '@flow' }, async ({ page }) => {
    await start(page, { items });
    await find(page, name);
    await expect(view(page).getByText(says)).toBeVisible();
    await expect(view(page).getByText(/relevé de 11:00$/i)).toBeVisible();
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
  await expect(view(page).getByText('1 session bloquée.', { exact: true })).toBeInViewport();
  const list = view(page).getByRole('list', { name: 'Sessions sans état établi' });
  await expect(list.getByRole('listitem')).toHaveText(gaps.map(([, says]) => says));
  await expect(view(page).getByText('11 sessions sans état établi. Un blocage reste possible.')).toBeInViewport();
  await expect(list).toHaveCSS('font-size', '14px');
  await expect(view(page).getByText(/Ce relevé ne dit ni depuis quand/)).toHaveCSS('font-size', '14px');
});

test('G5c · a cut observation says what it leaves out and offers no next page', { tag: '@flow' }, async ({ page }) => {
  await start(page, { items: [...crowd(), ...sessions('late', opened, 'skipped')] });
  await consult(page, 100);
  await expect(view(page).getByText('130 sessions bloquées.', { exact: true })).toBeInViewport();
  await expect(view(page).getByText(/Relevé interrompu faute de temps : les 30 autres sessions ne peuvent pas être affichées/)).toBeInViewport();
  await expect(more(page)).toHaveCount(0);
});

test('G5c · busy on the first page shows no list and waits', { tag: '@flow' }, async ({ page }) => {
  const { blockages } = await start(page);
  blockages.absent = 'busy';
  await find(page, name);
  await expect(view(page).getByText(/Un autre relevé est en cours/)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  await expect(view(page)).not.toContainText(/Aucun agent|Aucune session/);
  await expect(view(page).getByRole('heading')).toBeFocused();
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
  await reload(page).click();
  await expect.poll(() => blockages.calls.length).toBe(3);
  await expect(view(page).getByText(/Un autre relevé est en cours/)).toBeInViewport();
  await expect(rows(page)).toHaveCount(100);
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
  expect(await offers(page)).toEqual(['Accès par dépôt']);
  // Older peers keep their terminal guidance, on the board and in the queue.
  await openCheck(page);
  await expect(request(page)).toContainText('Iris, à vérifier\u00a0:');
  await expect(request(page)).toContainText('fleet control');
  await expect(request(page).getByRole('button', { name: /agents bloqués/ })).toHaveCount(0);
  await expect(opening(page)).toContainText('Une demande n’est pas dans ce relevé. Consulte le détail sur ce poste avec fleet control');
  await find(page, 'Toutes les demandes');
  await expect(queue(page).getByRole('note')).toContainText(/Agents bloqués · Consulte le détail sur ce poste avec fleet control/);
  await expect(queue(page).getByRole('button', { name: /agents bloqués/ })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await machine(page);
  await expect(access(page)).toBeVisible();
  await expect(view(page)).toHaveCount(0);
  expect(rig.chat.blockages.calls).toEqual([]);
});

test('G5c · alone, it is reached with an empty board and reads nothing else', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await start(page, { adjust: empty });
  await expect(page.getByRole('button', { name: 'Toutes les demandes' })).toHaveCount(0);
  expect(await offers(page)).toEqual([name]);
  await expect(page.locator('[data-part=ask-decision], [data-part=request-from]')).toHaveCount(0);
  await expect(headline(page)).toContainText('Rien ne t’attend');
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
  await expect(headline(page)).toContainText('Deux travaux t’attendent');
  await openCheck(page);
  await expect(request(page).locator('h2')).toHaveText('Cet agent est bloqué.');
  await expect(opening(page)).not.toContainText('fleet control');
  await expect(opening(page).getByRole('button', { name: /^(Voir|Consulter|Toutes)/ })).toHaveText(['Voir les agents bloqués', 'Voir les agents bloqués']);
  const link = request(page).getByRole('button', { name: 'Voir les agents bloqués' });
  expect(blockages.calls).toHaveLength(0);
  await link.press('Enter');
  await expect(rows(page)).toHaveCount(3);
  // The board's count and this one answer two questions: neither corrects the other.
  await expect(view(page).getByText('3 sessions bloquées.', { exact: true })).toBeVisible();
  expect(chat.queue.calls).toEqual([]);
  // The page shows both lists: the gesture that leads to it reads each one, once.
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([1, 1]);
  await page.keyboard.press('Escape');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  await visit(page, 'Aujourd’hui');
  await expect(link).toBeVisible();
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([1, 1]);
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
  const routes = opening(page).locator('> p').getByRole('button');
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

test('G5c · the queue leads to the agents and back, and only a new gesture reads them again', { tag: '@flow' }, async ({ page }) => {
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
  await expect(access(page).getByRole('button', { name: 'Retour aux demandes' }), 'the way back is beside the list that was asked for').toHaveCount(0);
  await expect(access(page).getByText(/relevé de 11:00$/)).toBeVisible();
  const back = view(page).getByRole('button', { name: 'Retour aux demandes' });
  await back.click();
  await expect(queue(page).locator('[data-reference]')).toHaveCount(2);
  expect(chat.queue.calls).toHaveLength(2);
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([1, 1]);
  await page.keyboard.press('Escape');
  await expect(back).toBeFocused();
  await expect(rows(page)).toHaveCount(3);
  await back.click();
  blockages.sessions = pair().slice(0, 1);
  await apart.getByRole('button', { name: 'Voir les agents bloqués' }).click();
  await expect(rows(page), 'asked for again, it is read again').toHaveCount(1);
  await expect(queue(page)).toHaveCount(0);
  await expect(view(page).getByRole('heading')).toBeFocused();
  expect([blockages.calls.length, chat.access.calls.length]).toEqual([2, 2]);
});

test('G5c · the menu leads to both observations by the page of their machine, and reads neither before', { tag: '@flow' }, async ({ page }) => {
  const { blockages, chat } = await start(page, { checks: true, adjust: empty });
  const calls = () => [blockages.calls.length, chat.access.calls.length];
  // Neither has a button of its own out of its page.
  await expect(main(page).getByRole('button', { name: /Agents bloqués|Accès par dépôt|Vérif/ })).toHaveCount(0);
  const items = page.getByRole('menuitem');
  await source(page).focus();
  await page.keyboard.press('Enter');
  await expect(items).toHaveText(['Tous les sujets', /^Ce poste/, /^macbook-work/, /^Lire à nouveau/, /^Raccourcis/]);
  await expect(items.nth(0)).toBeFocused();
  // Opening it or leaving it reads nothing, and no letter leaves the space.
  await page.keyboard.press('p');
  await page.keyboard.press('Escape');
  await expect(items).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  expect(calls()).toEqual([0, 0]);

  await page.keyboard.press('Enter');
  await expect(items.nth(0)).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(items.nth(1)).toBeFocused();
  await page.keyboard.press('Enter');
  const title = page.getByRole('heading', { name: 'Ce poste', level: 1 });
  await expect(title).toBeFocused();
  await expect(rows(page)).toHaveCount(3);
  await expect(access(page).locator('[data-reference]')).toHaveCount(1);
  expect(calls()).toEqual([1, 1]);
  // Asked for where it shows, the page only goes back to its title: each list has its own act.
  await reload(page).focus();
  await machine(page);
  await expect(title).toBeFocused();
  await expect(rows(page)).toHaveCount(3);
  expect(calls()).toEqual([1, 1]);

  // The pointer takes the same way.
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await machine(page);
  await expect(rows(page)).toHaveCount(3);
  await expect(access(page).locator('[data-reference]')).toHaveCount(1);
  expect(calls()).toEqual([2, 2]);
});

test('G5c · a tool that leaves an open menu keeps its line, does nothing and opens no neighbour', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust: empty });
  const item = (await menu(page)).getByRole('menuitem', { name: 'Raccourcis' });
  await item.focus();
  const place = await item.boundingBox();
  rig.options.legacy = true;
  await page.clock.runFor(6_000);
  await expect(item).toBeDisabled();
  await expect(item).toBeFocused();
  expect(await item.boundingBox()).toEqual(place);
  await page.keyboard.press('Enter');
  await page.clock.runFor(1_000);
  expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.clock.runFor(1_000);
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  // Opened again, the menu holds what Fleet offers now.
  await menu(page);
  await expect(item).toHaveCount(0);
  await expect(page.getByRole('menuitem', { name: 'Lire à nouveau' })).toBeVisible();
});

test('G5c · a list that comes or leaves takes nothing from who writes', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust: empty });
  await machine(page);
  await expect(access(page).locator('[data-reference]')).toHaveCount(1);
  const draft = page.getByRole('textbox', { name: 'Message à Fleet' });
  await draft.fill('Toujours ici');
  for (const [list, peer] of [[view(page), rig.blockages], [access(page), rig.chat.access]] as const)
    for (const enabled of [false, true]) {
      peer.enabled = enabled;
      await page.clock.runFor(6_000);
      await expect(list).toHaveCount(enabled ? 1 : 0);
      await expect(draft).toBeFocused();
    }
  await expect(draft).toHaveValue('Toujours ici');
  expect([rig.blockages.calls.length, rig.chat.access.calls.length], 'one that is back waits for its act').toEqual([1, 1]);
});

test('G5c · a choice made after the link dropped reads nothing', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page, { checks: true, adjust: empty });
  const item = (await menu(page)).getByRole('menuitem', { name: 'Ce poste' });
  rig.options.failure = 'unavailable';
  await page.clock.runFor(6_000);
  await expect(item).toHaveText('Ce posteà vérifier');
  await item.click();
  await page.clock.runFor(1_000);
  await expect(view(page)).toHaveText('TerminauxAucun relevé possible pour l’instant.');
  await expect(access(page)).toHaveText('AccèsAucune vérification possible pour l’instant.');
  expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
  // The link comes back by itself. That is no gesture.
  rig.options.failure = '';
  await page.clock.runFor(60_000);
  await expect(reload(page)).toBeVisible();
  await expect(rows(page)).toHaveCount(0);
  expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
});

test('G5c · access needs alone come first in the queue, the search keeps its order', { tag: '@flow' }, async ({ page }) => {
  await start(page, {
    checks: true,
    attention: true,
    adjust: (b) => {
      empty(b);
      b.needsYou.trust.more = 1;
    },
  });
  expect(await offers(page)).toEqual(['Agents bloqués', 'Accès par dépôt']);
  await find(page, 'Toutes les demandes');
  await expect(queue(page).getByRole('note').getByRole('button')).toHaveText([
    'Voir les accès par dépôt',
    'Voir les agents bloqués',
  ]);
});

test('G5c · an error says nothing of the host and reads nothing by itself', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  const held = rig.holdRequest('blockages');
  await find(page, name);
  await expect.poll(held.waiting).toBe(true);
  held.release(secret);
  await expect(view(page).getByText(/Hors connexion/)).toBeVisible();
  await expect(reload(page)).toBeVisible();
  await expect(view(page).getByRole('heading')).toBeFocused();
  // The board is read again, then once more: the first of them has reached the page.
  for (let i = 0; i < 2; i++) await poll(page);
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
    if (cause === 'a lost capability') await expect(view(page)).toHaveCount(0);
    else {
      await expect(view(page).getByText(/Fleet a redémarré ou la connexion a changé/)).toBeVisible();
      await expect(view(page)).not.toContainText(/iris|sessions ouvertes/i);
    }
    if (cause !== 'a failed board read') expect(await offers(page)).toEqual(cause === 'a lost capability' ? [] : [name]);
    expect(blockages.calls).toHaveLength(1);
  });

test('G5c · a page read before closing or a restart never lands after it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await start(page);
  const old = rig.blockages.handle({ epoch: 'demo' });
  const held = rig.holdRequest('blockages');
  await find(page, name);
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  const next = rig.holdRequest('blockages');
  await find(page, name);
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
  const next = rig.holdRequest('blockages');
  await more(page).click();
  await expect.poll(next.waiting).toBe(true);
  next.release('refused');
  await expect(view(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: /agents bloqués/i })).toHaveCount(0);
  expect(await offers(page)).toEqual([]);
  await expect(places(page)).toBeVisible();
});

test('G5c · another source starts empty and names its own host', { tag: '@flow' }, async ({ page }) => {
  const rig = await start(page);
  await consult(page, 3);
  rig.blockages.calls.length = 0;
  const held = rig.holdRequest('blockages');
  await choose(page, 'macbook-work');
  await expect(source(page)).toHaveAccessibleName(/macbook-work, tout est à jour/);
  await expect.poll(held.waiting).toBe(true);
  await expect(view(page)).toHaveText('TerminauxRelevé des agents…');
  held.pass();
  await expect(rows(page)).toHaveCount(3);
  expect(rig.blockages.calls).toEqual([{ epoch: 'demo' }]);
  const there = page.getByRole('region', { name: 'macbook-work', exact: true });
  await expect(there.getByRole('region', { name: 'Terminaux', exact: true })).toBeVisible();
  await expect(there).not.toContainText(/ce poste/i);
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
  await consult(page, 3);
  expect(await view(page).innerHTML()).not.toMatch(/\/(Users|home|tmp)\//);
  await visit(page, 'Aujourd’hui');
  await expect.poll(() => main(page).evaluate((el) => el.scrollTop)).toBe(top);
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
    await expect(headline(page)).toHaveText(/neuf questions/);
    const both = await top();
    rig.blockages.enabled = false;
    await rig.refresh();
    expect(await offers(page)).toEqual(['Accès par dépôt']);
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
      await page.getByRole('menuitem', { name: 'Ce poste' }).press('Enter');
      await expect(rows(page)).toHaveCount(100);
      await expect(access(page).locator('[data-reference]')).toHaveCount(1);
      await expect.poll(() => filled(page)).toEqual([]);
      await expect.poll(() => faint(page)).toEqual([]);
      await expect.poll(() => faint(page, 'texts')).toEqual([]);
      expect(await unmarked(page)).toEqual([]);
      // The page scrolls once, downwards only.
      const scrolls = () => page.locator('[data-part=machine]').evaluate((el) =>
        [el, ...el.querySelectorAll('*')]
          .filter((x) => /auto|scroll/.test(getComputedStyle(x).overflowY) && x.scrollHeight > x.clientHeight + 1)
          .map((x) => x.scrollWidth <= x.clientWidth),
      );
      await expect.poll(scrolls).toEqual([true]);
      // Without a button on the rows, the keyboard still reaches the end of the list.
      await reload(page).focus();
      await page.keyboard.press('Tab');
      await expect(more(page)).toBeFocused();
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
  await page.keyboard.press('Escape');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  await visit(page, 'Aujourd’hui');
  await expect(check).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(input).toBeFocused();
  await expect(input).toHaveValue('Mon brouillon');
  expect([chat.blockages.calls.length, chat.access.calls.length]).toEqual([1, 1]);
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
  await expect(access(page).getByRole('heading')).toBeFocused();
  expect([chat.access.calls.length, chat.blockages.calls.length]).toEqual([1, 1]);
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
    await expect(item).toHaveText(name + 'Ce poste');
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
    // One that is gone moves nothing.
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Mes PR');
    expect([rig.blockages.calls, rig.chat.access.calls]).toEqual([[], []]);
  });
