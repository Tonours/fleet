import { expect, test, type Locator, type Page } from '@playwright/test';
import { blocks, cases, evidence, halts, only, order, plain, said, factoryPeer } from './factory';
import { enlarge, pocket, small, unfit } from './phone';
import { here, offered, on, open, otherViews, places, projectPage, toProject, viewSays, visit } from './rig';
import { act, agent, look, other, part, sheet, step, steps, stepsAre, title, up } from './sheet';
import { learningStudy, outcome, after as observed } from './factory-learning';
import type { FullOrder, Improvement, OrderPage, OrderPhase } from '../src/factory';
import type { LearningChange } from '../src/learning';
import type { Member, Reading } from '../src/desktop';

type Factory = ReturnType<typeof factoryPeer>;
const now = Date.parse('2026-12-15T10:00:00Z');
const pull = { number: 7, url: 'https://github.com/acme/web/pull/7', weakened: [] as string[] };
const view = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });
const list = (page: Page) => view(page).getByRole('list', { name: 'Ordres' });
/** The lines of the orders. */
const rows = (page: Page) => list(page).locator('[data-item]');
async function exchange(page: Page) {
  await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
  return agent(page).getByRole('region', { name: /^Échange avec/ });
}
const enter = (page: Page) => visit(page, 'Usine');
/** The place of an order in hand, along the top. */
const inHand = (page: Page, name: string) => places(page).locator('[data-tab]').filter({ hasText: name });
const show = (page: Page, name: string | RegExp) => view(page).getByRole('navigation', { name: 'Vues de l’usine' }).getByRole('button', { name }).click();

test.use({ timezoneId: 'Europe/Paris' });

const merge = order('connexion', 'ready', now, {
  title: 'Corriger la redirection après la connexion', who: 'owner', pr: { ...pull, weakened: ['tests/login.test.ts (deleted)'] },
  action: `merge ${pull.url} on GitHub; look first at tests/login.test.ts (deleted)`,
});
const reading = order('export', 'reviewing', now, {
  title: 'Exporter les factures en CSV', who: 'fleet', action: 'review.threat: round 1 runs', pr: { ...pull, number: 9 },
  evidence: evidence({
    'checks.local': { state: 'declared', why: 'npm test: 212 passed' },
    'review.threat': { state: 'waiting', why: 'round 1 runs' },
    'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
  }),
  reviews: [{ axis: 'logic', round: 1, findings: [{ severity: 'medium', text: 'An empty list writes no header.' }], questions: [], notReviewed: ['package-lock.json'], omitted: 0 }],
});
const over = order('menu', 'delivered', now, { title: 'Garder le menu ouvert', missingAtMerge: ['review.logic'] });

const start = (page: Page, orders: FullOrder[], projects = ['web']) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.orders = orders;
      chat.factory.projects = projects;
    },
  });

test('The factory opens on what waits for the owner and shows the way of an order', { tag: '@flow' }, async ({ page }) => {
  await start(page, [reading, merge, over]);
  await viewSays(page, 'Usine', '1 pour toi');
  await enter(page);
  await expect(rows(page)).toHaveText([/Corriger la redirection/, /Exporter les factures/]);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('2 ordres, 1 pour toi depuis 20 min');
  await expect(sheet(page), 'the owner chooses what they read').toHaveCount(0);
  await rows(page).first().click();
  await expect(title(page)).toHaveText('Corriger la redirection après la connexion');
  await expect(act(page).getByRole('heading')).toHaveText('Prêt, à regarder');
  await expect(act(page).getByRole('button').first(), 'the gravest first').toHaveText('La PR supprime un fichier de tests : tests/login.test.ts');
  await stepsAre(page).toEqual(['Changement, fait', 'Contrôles, fait', 'Relecture, fait', 'Fusion, à toi']);

  await look(page, 'Exporter');
  await expect(act(page)).toContainText('Un autre agent relit le changement.');
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, en cours');
  await expect(part(page, 'Relecture')).toContainText('L’agent n’a pas encore archivé le plan');
  await expect(review(page, 'Logique')).toContainText('An empty list writes no header.');
  await expect(part(page, 'Relecture')).toContainText('Non lu : package-lock.json.');
  await expect(part(page, 'Changement')).toBeVisible();
  await expect(part(page, 'Parcours').getByRole('listitem').filter({ hasText: 'Essais de l’agent' })).toHaveText('Essais de l’agentdit par l’agent');

  await up(page);
  await show(page, 'Terminés');
  await expect(rows(page)).toHaveText([/Garder le menu/]);
  await look(page, 'Garder le menu');
  await expect(act(page)).toContainText('il manquait encore ceci : relecture de la logique');
});

test('What a review leaves without blocking is counted beside each merge, and read at its step', { tag: '@flow' }, async ({ page }) => {
  const [logic] = reading.reviews;
  const ended = (axis: string, remarks?: number) => ({ kind: 'review_end', by: 'daemon', at: now, axis, round: 1, status: 'complete', blocking: 0, remarks });
  const optional = { failed: ['compare', 'visual'], more: 0, running: true, whole: true };
  const other = order('tarifs', 'ready', now, { title: 'Arrondir les tarifs', who: 'owner', pr: { ...pull, number: 8, optional }, action: merge.action, remarks: 1 });
  await start(page, [{
    ...merge, remarks: 3, facts: [ended('logic', 3), ended('threat')],
    reviews: [
      { ...logic, questions: [{ severity: 'low', text: 'Who reads the last line?' }], omitted: 1 },
      { ...logic, axis: 'threat', findings: [], questions: [] },
    ],
  }, other]);
  await enter(page);
  const noteOf = (id: string) => list(page).locator(`[data-order=${id}] > .order-optional`);
  await expect(noteOf('connexion')).toHaveText('Un fichier de tests supprimé, 3 remarques à lire');
  await expect(noteOf('tarifs')).toHaveText('Compare et visual en échec, des contrôles facultatifs en cours, 1 remarque à lire');
  await page.setViewportSize({ width: 390, height: 900 });
  await expect.poll(() => noteOf('tarifs').evaluate((el) => [el.scrollWidth - el.clientWidth, el.scrollHeight - el.clientHeight]), 'whole on a phone').toEqual([0, 0]);
  await look(page, 'redirection');
  await expect(act(page).getByText('Un fichier de tests supprimé, 3 remarques à lire')).toBeInViewport({ ratio: 1 });
  await act(page).getByRole('button', { name: 'Prêt, à regarder' }).click();
  const left = act(page).getByRole('button', { name: '3 remarques à lire, dans Relecture' });
  const [said, button] = [(await left.boundingBox())!, (await act(page).getByRole('link', { name: 'Fusionner #7' }).boundingBox())!];
  expect(said.y + said.height, 'over its button on a phone').toBeLessThanOrEqual(button.y);
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, 3 remarques, fait');
  await left.click();
  await expect(part(page, 'Relecture').getByRole('heading', { level: 2 })).toBeFocused();
  await expect(part(page, 'Relecture').getByRole('list', { name: 'Relectures' }).getByRole('listitem').first()).toHaveText('Logiquetour 1, rien de bloquant');
  await expect(review(page, 'Logique').getByRole('listitem')).toHaveText(['MoyenAn empty list writes no header.', 'MineurWho reads the last line?']);
  const thread = await exchange(page);
  await expect(thread).toContainText('Relecture de la logique, tour 1 : rien de bloquant, 3 remarques');
  await expect(thread.locator('[data-part=happened] span').filter({ hasText: 'sécurité' })).toHaveText(/ : rien de bloquant$/);
});

test('A line offers to merge only what its owner can merge now', { tag: '@flow' }, async ({ page }) => {
  const held = (id: string, action: string, own: Partial<FullOrder> = {}) => ({ ...merge, id, title: `Ordre ${id}`, action, ...own });
  await start(page, [
    merge, held('fermee', 'PR #7 is closed: reopen it or abandon the order', { hold: 'PR #7 is closed: reopen it or abandon the order' }),
    held('demande', 'answer its question: `fleet context --question q7`'), held('pause', 'Fleet is paused: `fleet resume` starts its agent'),
  ]);
  await enter(page);
  for (const [id, says] of [['fermee', 'PR fermée'], ['demande', 'Une question'], ['pause', 'En pause']]) await expect(list(page).locator(`[data-order=${id}] .order-doing`), id).toContainText(says);
  await expect(list(page).getByRole('link')).toHaveCount(1);
  await expect(list(page).locator('[data-order=connexion]').getByRole('link', { name: 'Fusionner #7' })).toBeVisible();
});

test('What has waited longest for the owner comes first, and says since when', { tag: '@flow' }, async ({ page }) => {
  const hour = 60 * 60_000;
  const asks = order('tarifs', 'building', now, {
    title: 'Arrondir les tarifs', who: 'owner', thread: 'blocked', action: 'answer its question: `fleet context --question q7`', waitsSince: now - 2 * hour,
  });
  const line = (id: string) => list(page).locator(`[data-order=${id}]`);
  await page.clock.install({ time: now });
  // Its PR was read again a minute ago, which is not when it began to wait.
  const { state } = await start(page, [reading, asks, { ...merge, movedAt: now - 60_000, waitsSince: now - 26 * hour }]);
  await enter(page);
  await expect(rows(page)).toHaveText([/Corriger la redirection/, /Arrondir les tarifs/, /Exporter/]);
  const head = view(page).getByRole('heading', { level: 1 });
  await expect(head).toHaveText('3 ordres, 2 pour toi, le premier depuis 1 j 2 h');
  await expect(line('connexion')).toContainText('depuis 1 j 2 h');
  await expect(line('tarifs')).toContainText('depuis 2 h');
  await expect(line('export')).toContainText('20 min');
  await expect(line('export')).not.toContainText('depuis');

  // On one line, then on a phone.
  for (const width of [1100, 390]) {
    await page.setViewportSize({ width, height: 844 });
    const { mark, button, time, end } = await line('connexion').evaluate((row) => {
      const [mark, doing] = [row.querySelector('.step-mark:last-child')!, row.querySelector('.order-doing')!];
      const box = (one: Element) => one.getBoundingClientRect();
      return { mark: box(mark).right, button: box(doing.firstElementChild!).left, time: box(doing.lastElementChild!).right, end: box(doing).right };
    });
    expect(mark, `the button leaves the marks in view at ${width}`).toBeLessThanOrEqual(button);
    expect(Math.round(time), `the time stays in the line at ${width}`).toBeLessThanOrEqual(Math.round(end));
  }
  await look(page, 'redirection');
  await expect(sheet(page)).toContainText('il y a 1 j 2 h');
  await up(page);

  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(head).toHaveText('3 ordres, 2 pour toi');
});

test('A check that failed without being required is named before the merge, in orange', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const optional = { failed: ['compare', 'visual'], more: 0, running: true, whole: true };
  const red = { ...merge, pr: { ...pull, optional } };
  const { chat } = await start(page, [red, { ...over, pr: { ...pull, optional } }]);
  await enter(page);
  const short = list(page).getByText('Compare et visual en échec, des contrôles facultatifs en cours', { exact: true });
  const said = act(page).getByRole('button', { name: 'Contrôles facultatifs en échec : compare, visual. Des contrôles facultatifs sont encore en cours, dans Contrôles', exact: true });
  const before = (one: Node, other: Node | null) => !!(one.compareDocumentPosition(other!) & Node.DOCUMENT_POSITION_FOLLOWING);
  await expect(short).toHaveAttribute('data-tone', 'attention');
  await expect.poll(async () => short.evaluate(before, await list(page).getByRole('link', { name: 'Fusionner #7' }).elementHandle())).toBe(true);
  await rows(page).first().click();
  await expect(said).toHaveAttribute('data-tone', 'attention');
  await expect(act(page).getByRole('heading'), 'it calls for a look').toHaveText('Prêt, à regarder');
  await expect.poll(async () => said.evaluate(before, await act(page).getByRole('link', { name: 'Fusionner #7' }).elementHandle())).toBe(true);

  const none = { ...optional, failed: [], running: false };
  chat.factory.orders = [{ ...merge, pr: { ...pull, optional: { ...none, whole: false } } }, over];
  await page.clock.runFor(21_000);
  await expect(act(page).getByRole('button', { name: 'Ses contrôles facultatifs n’ont pas tous été lus, dans Contrôles' })).toHaveAttribute('data-tone', 'attention');
  await expect(page.locator('#factory-pane').getByText('Des contrôles facultatifs non lus', { exact: true })).toHaveAttribute('data-tone', 'attention');
  chat.factory.orders = [{ ...merge, pr: { ...pull, optional: none } }, over];
  await page.clock.runFor(21_000);
  await expect(page.locator('#factory-pane').getByText('facultatif')).toHaveCount(0);
  await up(page);
  chat.factory.orders = [{ ...over, pr: { ...pull, optional } }];
  await page.clock.runFor(21_000);
  await show(page, 'Terminés');
  const then = 'Contrôles facultatifs en échec : compare, visual. Des contrôles facultatifs étaient encore en cours';
  await expect(list(page).getByText(then, { exact: true })).toHaveAttribute('data-tone', 'warning');
  await rows(page).first().click();
  await expect(act(page).getByText(`${then}.`, { exact: true })).toHaveAttribute('data-tone', 'warning');
});

const refused = order('tva', 'reviewing', now, {
  title: 'Arrondir la TVA', pr: { ...pull, number: 12, checks: [{ name: 'Tests', state: 'passed' }] },
  action: 'review.logic: round 1 of the logic review has 2 blocking: mend or refute them',
  evidence: evidence({ 'review.logic': { state: 'missing', why: 'round 1 of the logic review has 2 blocking: mend or refute them' } }),
});

/** One order for each thing that the daemon can say, the ones of their owner after a wait whose length takes room. */
const every = cases.map(({ phases, own }, i) => {
  const phase = phases.at(-1)!;
  return order(`cas-${i}`, phase, now, { movedAt: now - 95 * 60_000, waitsSince: now - 311 * 60 * 60_000, ...(['checking', 'reviewing'].includes(phase) && { pr: pull }), ...own });
});
/** Where the state of each line stands beside its marks and its time. A button in its place says what to do. */
const states = (page: Page) =>
  list(page).locator('[data-order] .order-doing').evaluateAll((all) =>
    all.flatMap((doing) => {
      const [state, time] = doing.children;
      if (!state.matches('[data-tone]')) return [];
      const box = (one: Element) => one.getBoundingClientRect();
      const words = document.createRange();
      words.selectNodeContents(state.lastChild!);
      return [{
        word: state.textContent!,
        lines: words.getClientRects().length,
        inside: box(state).left >= box(doing.previousElementSibling!).right && box(state).right <= box(doing).right + 1 && box(time).right <= box(doing).right + 1,
        apart: box(time).left >= box(state).right || box(time).top >= box(state).bottom,
        together: box(time).top < box(state).bottom,
      }];
    }),
  );
/** Fleet's own command holds these: their state is the title of their group. */
const stopped = 'À l’arrêt';
const ongoing = cases.filter(({ act, own, word }) => act !== 'Fusionner' && own.who && word !== stopped).map(({ word }) => word);

test('The state of an order holds on one line beside its time, on every screen', { tag: '@flow' }, async ({ page }) => {
  await start(page, every);
  await enter(page);
  for (const width of [1024, 1151, 1280, 1440, 1512, 1800, 2199, 2200]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(async () => {
      const all = await states(page);
      expect(all.map(({ word }) => word)).toEqual(expect.arrayContaining(ongoing));
      expect(all.filter(({ lines, inside, apart, together }) => lines !== 1 || !inside || !apart || !together), `at ${width} px`).toEqual([]);
    }).toPass();
  }
});

test.describe('on a phone', () => {
  test.use(small);
  test('The state of an order is never cut nor over its marks, with larger text too', { tag: '@flow' }, async ({ page }) => {
    await start(page, every);
    await enter(page);
    for (const text of [1, 2]) {
      if (text > 1) await enlarge(page, text);
      for (const [width, height] of [[360, 780], [390, 844], [430, 932], [844, 390], [780, 360]]) {
        await page.setViewportSize({ width, height });
        await expect(async () => {
          const all = await states(page);
          expect(all.length).toBeGreaterThan(20);
          expect(all.filter(({ lines, inside, apart }) => (text === 1 && lines !== 1) || !inside || !apart), `at ${width} px, text ${text}`).toEqual([]);
        }).toPass();
      }
    }
  });
});

test('Opening an order and coming back to its line never restyle the whole list', { tag: '@flow' }, async ({ page, browser, browserName }) => {
  test.skip(browserName !== 'chromium', 'Chromium counts the elements styled in each pass.');
  await start(page, every);
  await enter(page);
  const id = every.find(({ phase }) => phase === 'reviewing')!.id;
  const line = list(page).locator(`[data-order="${id}"] [data-item]`);
  await expect(line).toBeVisible();
  const marks = await list(page).locator('.step-mark').count();
  await browser.startTracing(page, { categories: ['devtools.timeline'] });
  await line.click();
  await expect(sheet(page)).toBeVisible();
  await up(page);
  await expect(line).toBeFocused();
  const trace: { traceEvents: { name: string; args: { elementCount?: number } }[] } = JSON.parse((await browser.stopTracing()).toString());
  const passes = trace.traceEvents.filter(({ name }) => name === 'UpdateLayoutTree').map(({ args }) => args.elementCount ?? 0);
  expect(Math.max(...passes)).toBeGreaterThan(0);
  expect(Math.max(...passes)).toBeLessThan(marks);
});

const lives: [string, OrderPhase[], string][] = [
  ['until its change is written', ['admitted', 'planning', 'building'], 'En cours'],
  ['while its version is checked', ['checking'], 'En cours'],
  ['during its reviews', ['reviewing'], 'En cours'],
  ['when ready to merge', ['ready'], 'En cours'],
  ['once it is over', ['delivered', 'abandoned'], 'Terminés'],
];
/** Each case opens a page and comes back: a test takes a few, so that a slow machine still has time for them. */
const few = 8;
const shares = lives.flatMap(([when, phases, where]) => {
  const own = [...cases.entries()].filter(([i]) => phases.includes(every[i].phase));
  return Array.from({ length: Math.ceil(own.length / few) }, (_, n) => ({ when: n ? `${when}, part ${n + 1}` : when, where, some: own.slice(n * few, (n + 1) * few) }));
});
for (const { when, where, some } of shares) {
  test(`The line of an order, its page and its steps say one thing ${when}`, { tag: '@flow' }, async ({ page }) => {
    test.slow();
    await start(page, every);
    await enter(page);
    await show(page, where);
    for (const [i, { word, now, then, own, act: acts }] of some) {
      const line = list(page).locator(`[data-order=cas-${i}]`);
      if (acts !== 'Fusionner') await expect(word === stopped ? list(page).locator('.order-halted') : line.locator('.order-doing')).toContainText(word);
      await line.locator('[data-item]').click();
      const says = now.replace('Claude', 'Son agent');
      if (acts === 'Débloquer' || word === 'En pause') {
        await expect(part(page, says.slice(0, -1)).getByRole('heading', { level: 2 })).toHaveText(says.slice(0, -1));
        const ways = sheet(page).getByRole('list', { name: 'Façons de repartir' });
        await expect(ways.getByRole('listitem').first()).toBeVisible();
        await expect.poll(() => ways.locator('[data-variant=default]').count()).toBeLessThanOrEqual(1);
      } else {
        /** What one can merge or settle says what it stands on, and what is merged its title. */
        const heading = acts === 'Trancher' ? new RegExp(`^(?:Prêt, sauf )?${word}$`, 'i') : word;
        await expect(act(page)).toContainText(acts === 'Trancher' ? new RegExp(word, 'i') : acts === 'Fusionner' || every[i].phase === 'delivered' ? word : says);
        if (acts) await expect(act(page).getByRole('heading', { level: 2 })).toHaveText(heading);
        const offers = act(page).locator('[data-part=does] [data-variant]');
        await expect.poll(() => offers.count(), `${word}: one act at most`).toBeLessThanOrEqual(1);
      }
      await expect(sheet(page).getByRole('status').filter({ hasText: `Ordre cas-${i} : ` })).toContainText(`Ordre cas-${i} : ${says}`);
      if (then) await expect(act(page)).toContainText(then.replace('Seul Claude', 'Seul son agent').replace('Claude', 'son agent'));
      if (own.who === 'owner') {
        await expect(sheet(page), word).not.toContainText('rien à faire');
        await expect(sheet(page), word).not.toContainText(/Son agent (?:étudie|travaille|lit)|GitHub vérifie|le relit\./);
      }
      await up(page);
    }
  });
}

const lost = '/Users/lea/Library/Application Support/fleet/app/4f1c/bin/fleet';
const held = (id: string, title: string, phase: OrderPhase, minutes: number, own: Partial<FullOrder> = {}) =>
  order(id, phase, now, { title, ...halts(`${lost} is gone`), waitsSince: now - minutes * 60_000, ...own });
/** One outage holds three orders, while one waits for its merge and another goes on. */
const outage = [
  held('droits', 'Droits des invités', 'building', 8),
  held('theme', 'Thème sombre du site vitrine', 'reviewing', 6, { pr: { ...pull, number: 88 } }),
  held('calendrier', 'Calendrier partagé entre les équipes', 'checking', 3),
  { ...merge, waitsSince: now - 100 * 60_000 },
  reading,
];
/** The command runs again: what it held goes on by itself, and the one that merges is still its owner's. */
const mended = outage.map((one) => (one.who === 'owner' && one.hold ? { ...one, who: 'agent' as const, hold: null, action: 'writes the change', waitsSince: undefined } : one));
const down = (page: Page) => list(page).locator('[data-outage]');
const cause = (page: Page) => view(page).getByRole('article', { name: 'La commande de Fleet' });
const see = (within: Page | Locator) => within.getByRole('button', { name: 'Voir ce qui bloque' });

test('Fleet’s own command that does not run is one thing to mend, told once', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.addInitScript(() => {
    const copied: string[] = [];
    Object.defineProperty(window, 'copied', { value: copied });
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: async (text: string) => void copied.push(text) } });
  });
  const { chat } = await factory(page, outage);
  await viewSays(page, 'Usine', '2 pour toi');
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('5 ordres, 2 pour toi, le premier depuis 1 h 40');
  await expect(rows(page)).toHaveText([/^La commande de Fleet/, /^Corriger la redirection/, /^Exporter/, /^Droits des invités/, /^Thème sombre/, /^Calendrier/]);
  await expect(down(page)).toContainText('3 ordres l’attendent');
  await expect(down(page)).toContainText('depuis 8 min');
  await expect(down(page).getByText('En panne', { exact: true })).toHaveAttribute('data-tone', 'destructive');
  await expect(list(page).locator('[data-halted]')).toHaveCount(3);
  await expect(list(page)).toContainText('À l’arrêt. 3 ordres attendent la commande de Fleet et repartiront seuls avec elle.');

  await rows(page).first().click();
  await expect(cause(page).getByRole('heading', { level: 2 })).toBeFocused();
  await expect(cause(page).getByRole('heading', { level: 2 })).toHaveText('La commande de Fleet ne se lance plus');
  await expect(cause(page)).toContainText('En panne depuis 10:52');
  await expect(cause(page)).toContainText(`${lost} n’est plus là.`);
  await expect(cause(page)).toContainText('Si un antivirus l’a retiré, autorise d’abord ce fichier');
  await expect(cause(page)).toContainText('Fleet réessaie tout seul, et reprend ces ordres dès que la commande répond.');
  await expect.poll(async () => (await view(page).innerText()).split(lost).length - 1, 'the path is told once').toBe(1);
  await expect(cause(page).getByRole('listitem')).toHaveText([
    /^Installé depuis un clone, dans ce clone ?bin\/fleet-service update$/,
    /^Installé avec le plugin de Herdr ?herdr plugin action invoke fleet-update --plugin fleet$/,
    /^Lancé depuis un dossier relié, dans ce dossier ?git pull --ff-only; sh plugin\/fleet\.sh build; bin\/fleet restart$/,
  ]);
  await cause(page).getByRole('button', { name: 'Copier la commande : installé avec le plugin de Herdr' }).click();
  await expect(cause(page)).toContainText('Copié');
  expect(await page.evaluate(() => (window as unknown as { copied: string[] }).copied)).toEqual(['herdr plugin action invoke fleet-update --plugin fleet']);

  chat.factory.orders = mended;
  await page.clock.runFor(21_000);
  await expect(down(page)).toHaveCount(0);
  await expect(cause(page)).toHaveCount(0);
  await expect(list(page).locator('.order-halted')).toHaveCount(0);
  await viewSays(page, 'Usine', '1 pour toi');
  await expect(rows(page)).toHaveCount(5);
  await expect(rows(page).first()).toHaveText(/^Corriger la redirection/);
});

test('An outage with structured install and machine shows only the command that repairs that install', { tag: '@flow' }, async ({ page }) => {
  const structuredOutage = [
    order('droits', 'building', now, {
      title: 'Droits des invités',
      who: 'owner',
      hold: 'reworded outage sentence',
      action: 'reworded outage sentence',
      held: { kind: 'command', file: lost, machine: 'atelier', install: 'plugin' },
      waitsSince: now - 8 * 60_000,
    }),
    { ...merge, waitsSince: now - 100 * 60_000 },
  ];
  await factory(page, structuredOutage);
  await enter(page);
  await rows(page).first().click();
  await expect(cause(page)).toContainText(`${lost} n’est plus là.`);
  await expect(cause(page)).toContainText('Lance sur ce poste :');
  await expect(cause(page).getByRole('listitem')).toHaveText([
    /^Installé avec le plugin de Herdr ?herdr plugin action invoke fleet-update --plugin fleet$/,
  ]);
});

test('An order that Fleet’s command holds leads to what blocks it, with the keyboard too', { tag: '@flow' }, async ({ page }) => {
  await factory(page, outage);
  await viewSays(page, 'Usine', '2 pour toi');
  await page.keyboard.press('u');
  await expect(rows(page).first()).toBeFocused();
  for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowDown');
  await expect(rows(page).last()).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(title(page)).toHaveText('Calendrier partagé entre les équipes');
  await expect(cause(page)).toHaveCount(0);
  await expect(act(page)).toContainText('Cet ordre attend la commande de Fleet. Elle ne se lance plus. Il repartira seul avec elle.');
  await expect(sheet(page)).not.toContainText(lost);
  await see(sheet(page)).focus();
  await page.keyboard.press('Enter');
  await expect(cause(page).getByRole('heading', { level: 2 })).toBeFocused();
  await expect(sheet(page)).toHaveCount(0);
  await view(page).getByRole('heading', { level: 1 }).focus();
  await page.keyboard.press('ArrowDown');
  await expect(rows(page).first()).toBeFocused();
  for (const back of ['ArrowLeft', 'Escape']) {
    await page.keyboard.press('ArrowRight');
    await expect(cause(page).getByRole('heading', { level: 2 })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(cause(page).getByRole('button').first()).toBeFocused();
    await page.keyboard.press(back);
    await expect(rows(page).first()).toBeFocused();
  }
});

test('The focus stays in the list while Fleet’s command stops and runs again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await factory(page, mended);
  await enter(page);
  const read = async (orders: FullOrder[]) => {
    chat.factory.orders = orders;
    await page.clock.runFor(21_000);
    await expect(down(page)).toHaveCount(orders === outage ? 1 : 0);
  };
  const guests = rows(page).filter({ hasText: 'Droits des invités' });
  await guests.focus();
  for (const orders of [outage, mended]) {
    await read(orders);
    await expect(guests).toBeFocused();
  }
  for (const place of [down(page).locator('[data-item]'), cause(page).getByRole('heading', { level: 2 })]) {
    await read(outage);
    await down(page).locator('[data-item]').focus();
    await place.focus();
    await read(mended);
    await expect(rows(page).first()).toBeFocused();
    await expect(rows(page).first()).toHaveText(/^Corriger la redirection/);
  }
  /** On its sheet too: its act leaves with what held it. */
  await read(outage);
  await guests.click();
  await see(sheet(page)).focus();
  chat.factory.orders = mended;
  await page.clock.runFor(21_000);
  await expect(see(sheet(page))).toHaveCount(0);
  await expect(act(page)).toBeFocused();
});

test('Every other space says that Fleet’s command does not run, and leads to it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { options, chat } = await factory(page, [...outage, over]);
  const strip = page.locator('#notices');
  await enter(page);
  await show(page, 'Terminés');
  await expect(rows(page)).toHaveText([/Garder le menu/]);
  await expect(strip).toBeEmpty();
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(strip).toContainText('La commande de Fleet ne se lance plus : 3 ordres l’attendent.');
  await see(strip).click();
  await expect(cause(page)).toBeVisible();
  await expect(cause(page).getByRole('heading', { level: 2 })).toBeFocused();
  await expect(strip).toBeEmpty();
  // A list that could not be read again says nothing of now.
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  for (const failure of ['timeout', undefined]) {
    chat.factory.failure = failure;
    await page.clock.runFor(21_000);
    await expect(see(strip)).toHaveCount(failure ? 0 : 1);
  }
  // It leads nowhere once the daemon refuses the orders.
  options.refuse = true;
  await page.clock.runFor(21_000);
  await expect(otherViews(page)).toHaveCount(0);
  await expect(see(strip)).toHaveCount(0);
});

test('A command of Fleet that fails is not said to be gone', { tag: '@flow' }, async ({ page }) => {
  await start(page, [order('droits', 'building', now, halts('fleet timed out after 10000 ms'))]);
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(page.locator('#notices')).toContainText('La commande de Fleet ne se lance plus : 1 ordre l’attend.');
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('1 ordre, 1 pour toi depuis 20 min');
  await expect(down(page)).toContainText('1 ordre l’attend');
  await expect(list(page)).toContainText('1 ordre attend la commande de Fleet et repartira seul avec elle.');
  await expect(cause(page)).toContainText('Elle échoue');
  await expect(cause(page)).toContainText('L’erreur : fleet timed out after 10000 ms.');
  await expect(cause(page)).not.toContainText(/disparu|n’est plus là|antivirus/);
});

/** The words that a line cuts in two. */
const cut = (part: Locator) =>
  part.evaluate((el) => {
    const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const words: string[] = [];
    while (texts.nextNode()) {
      const node = texts.currentNode;
      for (const { 0: word, index } of node.textContent!.matchAll(/[^\s-]+/g)) {
        const range = document.createRange();
        range.setStart(node, index);
        range.setEnd(node, index + word.length);
        if (new Set([...range.getClientRects()].map(({ top }) => Math.round(top))).size > 1) words.push(word);
      }
    }
    return words;
  });

test.describe('on a phone, the outage', () => {
  test.use(small);
  test('is read and reached whole, with larger text too', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await factory(page, outage);
    const title = view(page).getByRole('heading', { level: 1 });
    for (const text of [1, 2]) {
      await visit(page, 'Aujourd’hui');
      await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).tap();
      if (text > 1) await enlarge(page, text);
      for (const [width, height] of [[360, 780], [390, 844], [430, 932], [844, 390], [780, 360]]) {
        await page.setViewportSize({ width, height });
        const strip = page.locator('#notices');
        await expect(async () => {
          expect(await cut(strip), `the strip at ${width} px, text ${text}`).toEqual([]);
          expect((await see(strip).boundingBox())!.height).toBeGreaterThanOrEqual(44);
        }).toPass();
      }
      await see(page.locator('#notices')).tap();
      await expect(cause(page)).toContainText('Lance sur atelier la commande de ton installation');
      await expect(cause(page).getByRole('button')).toHaveCount(0);
      for (const [width, height] of [[360, 780], [390, 844], [430, 932], [844, 390], [780, 360]]) {
        await page.setViewportSize({ width, height });
        await expect(async () => {
          expect(await unfit(page), `at ${width} px, text ${text}`).toEqual([]);
          for (const part of [title, down(page)]) expect(await cut(part), `at ${width} px, text ${text}`).toEqual([]);
        }).toPass();
      }
      await rows(page).last().tap();
      await see(act(page)).tap();
      await expect(cause(page).getByRole('heading', { level: 2 })).toBeInViewport({ ratio: 1 });
    }
  });
});

test('While a contested version is checked, no part of its page announces another review', { tag: '@flow' }, async ({ page }) => {
  const checked: FullOrder = {
    ...contested, phase: 'checking', who: 'github', hold: null, action: 'checks.required: Tests runs',
    pr: { ...contested.pr!, checks: [{ name: 'Tests', state: 'running' }] },
    evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' }, 'review.logic': only('logic') }),
  };
  await page.clock.install({ time: now });
  const { chat } = await factory(page, [checked]);
  chat.factory.lost = checked.id;
  await enter(page);
  await expect(list(page).locator('.order-doing')).toContainText('Contrôles');
  await look(page, 'Arrondir la TVA');
  await expect(act(page), 'before it is read').toContainText('GitHub vérifie le changement. Ensuite : la relecture. Tu n’as rien à faire.');
  await expect(part(page, 'Relecture')).toContainText('Cette étape vient quand les contrôles passent.');
  await expect(sheet(page)).not.toContainText('le relit');
  chat.factory.lost = undefined;
  await page.clock.runFor(21_000);
  await expect(act(page)).toContainText('Seul son agent a répondu à 1 objection grave. Ensuite : ta décision sur l’objection. Tu n’as rien à faire.');
  await expect(part(page, 'Contrôles')).toContainText('GitHub vérifie cette version. La suite attend que tout passe.');
  await expect(part(page, 'Relecture')).toContainText('La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.');
  await expect(sheet(page)).not.toContainText('le relit');

  // Its agent pushed since, and Fleet cannot be read: what was objected to the version before announces nothing of this one.
  chat.factory.lost = checked.id;
  chat.factory.orders = [{ ...checked, movedAt: now, pr: { ...checked.pr!, head: later } }];
  await page.clock.runFor(21_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(act(page)).toContainText('Ensuite : la relecture. Tu n’as rien à faire.');
  await expect(sheet(page)).not.toContainText('ta décision');
});

test('While a version is checked, the step of the review announces what its page does', { tag: '@flow' }, async ({ page }) => {
  const checked = (reviews: Parameters<typeof evidence>[0]): Partial<FullOrder> => ({
    phase: 'checking', who: 'github', hold: null, action: 'checks.required: Tests runs', evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' }, ...reviews }),
  });
  const due = { state: 'waiting' as const, why: 'round 2 starts once the required checks pass' };
  await start(page, [
    { ...contested, ...checked({ 'review.logic': only('logic'), 'review.threat': due }) },
    order('last', 'checking', now, { ...checked({ 'review.logic': blocks('logic', 2) }), reviews: contested.reviews }),
  ]);
  await enter(page);
  for (const [name, then, says] of [
    [contested.title!, 'Ensuite : un autre agent relit le changement.', 'Un agent qui n’a rien écrit du changement le relit, quand les contrôles passent.'],
    ['Ordre last', 'Ensuite : son agent corrige ce qu’une relecture a déjà trouvé.', 'Cette étape vient quand les contrôles passent.'],
  ]) {
    await look(page, name);
    await expect(act(page)).toContainText(then);
    await expect(part(page, 'Relecture')).toContainText(says);
    await expect(review(page, 'Logique')).toContainText('A refund of half a cent is rounded up.');
    await expect(part(page, 'Relecture')).not.toContainText('La relecture s’est arrêtée');
  }
});

test('A review that is missing since its order was read keeps the other one from being told as the last', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const both: FullOrder = {
    ...contested, phase: 'reviewing', who: 'fleet', hold: null, action: 'review.threat: round 1 runs',
    evidence: evidence({ 'review.logic': only('logic'), 'review.threat': { state: 'waiting', why: 'round 1 runs' } }),
  };
  const { chat } = await factory(page, [both]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(part(page, 'Relecture')).toContainText('Un agent qui n’a rien écrit du changement le relit.');
  chat.factory.lost = both.id;
  chat.factory.orders = [{
    ...both, phase: 'checking', who: 'github', movedAt: now, action: 'checks.required: Tests runs',
    evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' }, 'review.logic': only('logic'), 'review.threat': blocks('threat', 1) }),
  }];
  await page.clock.runFor(21_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(part(page, 'Relecture')).toContainText('Cette étape vient quand les contrôles passent.');
  await expect(part(page, 'Relecture')).not.toContainText('La relecture s’est arrêtée');
  await expect(review(page, 'Logique')).toContainText('A refund of half a cent is rounded up.');
  await expect(act(page)).toContainText('Seul son agent a répondu à 1 objection grave.');
});

test('A version pushed since its order was read is not said to be sent back', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const sent: FullOrder = { ...refused, pr: { ...refused.pr!, head: proposed }, reviews: contested.reviews };
  const { chat } = await start(page, [sent]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(step(page, 'Changement')).toHaveAccessibleName('Changement, en cours');
  await expect(part(page, 'Relecture')).toContainText('La relecture a renvoyé cette version à son agent');
  chat.factory.lost = sent.id;
  const unrun = 'Tests has not run on this commit';
  chat.factory.orders = [{
    ...sent, phase: 'checking', movedAt: now, action: `checks.required: ${unrun}`, pr: { ...sent.pr!, head: later, checks: [{ name: 'Tests', state: 'missing' }] },
    evidence: evidence({ 'checks.required': { state: 'missing', why: unrun }, 'review.logic': sent.evidence.find(({ name }) => name === 'review.logic')! }),
  }];
  await page.clock.runFor(21_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(sheet(page).getByRole('complementary')).toContainText('Complète la PR');
  await expect(step(page, 'Changement')).toHaveAccessibleName('Changement, en cours');
  const next = sheet(page).getByRole('button', { name: 'Un nouveau commit est là' });
  await expect(next).toBeVisible();
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, renvoyé');
  await next.click();
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, à venir');
  await expect(sheet(page)).not.toContainText('renvoyé');
  // What the last reading has is still there, with its date.
  await expect(part(page, 'Relecture')).toContainText('A refund of half a cent is rounded up.');
});

test('The step of the review says what it still owes while its order waits for its owner', { tag: '@flow' }, async ({ page }) => {
  const closed = 'PR #12 is closed: reopen it or abandon the order';
  const held = (hold: string, others = {}): Partial<FullOrder> => ({ who: 'owner', action: hold, hold, evidence: evidence(others) });
  const failed = 'the threat review failed 2 times: no login';
  await start(page, [
    order('read', 'reviewing', now, held(closed, { 'plan.archived': { state: 'missing', why: 'the plan is not archived with `x`' } })),
    order('checked', 'checking', now, held(closed, { 'checks.required': { state: 'waiting', why: 'Tests runs' } })),
    order('due', 'reviewing', now, held(`${failed}. Mend it, then \`fleet order retry due\``, { 'review.threat': { state: 'missing', why: failed } })),
    { ...contested, ...held(closed, { 'review.logic': only('logic') }) },
    order('late', 'reviewing', now, held(closed, { 'review.logic': only('logic'), 'review.threat': { state: 'missing' } })),
    order('tests', 'reviewing', now, held(closed, { 'review.logic': only('logic'), 'review.attack_tests': { state: 'missing', why: 'the threat review lists 2 attack tests: keep them in the suite' } })),
  ]);
  await enter(page);
  for (const [name, says, mark = 'arrêté ici'] of [
    ['Ordre read', 'La relecture n’a plus rien de bloquant contre cette version.'],
    ['Ordre checked', 'La relecture n’a plus rien de bloquant contre cette version.', 'à venir'],
    ['Ordre due', 'Un agent qui n’a rien écrit du changement doit le relire.'],
    [contested.title!, 'La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.'],
    ['Ordre late', 'Cette étape n’est pas allée au bout.'],
    ['Ordre tests', 'La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.'],
  ]) {
    await look(page, name);
    await expect(step(page, 'Relecture')).toHaveAccessibleName(`Relecture, ${mark}`);
    await expect(part(page, 'Relecture')).toContainText(says);
  }
});

test('An order put aside while its agent mends stays at the code', { tag: '@flow' }, async ({ page }) => {
  await start(page, [{ ...refused, who: 'nobody', suspended: 'Plus tard.' }]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await stepsAre(page).toEqual(['Changement, arrêté ici', 'Contrôles, à refaire', 'Relecture, renvoyé', 'Fusion, à venir']);
});

const caution = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less: one that the change removes or turns off would not be missed';
const silent = 'no check ran on PR #7 and main requires none, so nothing proves the change. You need no administrator rights: take the PR out of draft if its CI skips drafts, start a workflow on its branch, or add one to main and merge main into the branch. The order goes on by itself once a check reports';

test('An order whose base requires no check says so from its start', { tag: '@flow' }, async ({ page }) => {
  const why = '1 passed, and another can still come';
  await start(page, [
    order('plan', 'planning', now, { title: 'Arrondir la TVA', action: 'its agent writes the plan', caution }),
    order('checks', 'checking', now, {
      title: 'Exporter en CSV', who: 'github', action: `checks.required: ${why}`, caution,
      pr: { ...pull, weakened: ['.github/workflows/ci.yml (CI)'], checks: [{ name: 'Deploy', state: 'skipped' }, { name: 'Tests', state: 'passed' }] },
      evidence: evidence({ 'checks.required': { state: 'waiting', why } }),
    }),
    order('silent', 'checking', now, {
      title: 'Garder le menu ouvert', who: 'owner', action: silent, hold: silent, caution, pr: { ...pull, checks: [] },
      evidence: evidence({ 'checks.required': { state: 'missing', why: 'no check ran on this commit' } }),
    }),
  ]);
  await enter(page);
  const weaker = part(page, 'Contrôles').getByText('Preuve plus faible : main n’exige aucun contrôle sur GitHub.');
  await look(page, 'Garder le menu ouvert');
  await expect(part(page, 'Aucun contrôle n’a tourné')).toContainText('main n’en demande aucun');
  await expect(sheet(page).getByRole('heading', { name: 'Sortir la PR du brouillon' })).toBeVisible();
  await expect(weaker).toBeVisible();

  await look(page, 'Arrondir la TVA');
  await expect(act(page)).toContainText('Son agent écrit le plan.');
  await expect(weaker).toBeVisible();

  await look(page, 'Exporter en CSV');
  await expect(weaker).toContainText('Cette PR change sa CI : .github/workflows/ci.yml.');
  const checks = part(page, 'Contrôles').getByRole('list', { name: 'Contrôles de la PR' });
  await expect(checks.getByRole('listitem')).toHaveText(['Testsréussi', 'Deploysauté']);
  await expect(checks.locator('.text-destructive')).toHaveCount(0);
  await expect(part(page, 'Contrôles')).toContainText('1 contrôle passé, un autre peut encore arriver');
});

test('An order names the other work on its files, and says when it could not read it all', { tag: '@flow' }, async ({ page }) => {
  await start(page, [
    order('crossed', 'building', now, {
      title: 'Arrondir la TVA', action: 'its agent builds the change', overlapsOmitted: 2, overlaps: [
        { kind: 'thread', slug: 'web/tax', number: 8, url: 'https://github.com/acme/web/pull/8', title: 'Refaire la TVA', files: ['src/tax.ts', 'src/total.ts'], moreFiles: 3 },
        { kind: 'thread', slug: 'web/rates', number: 10, url: 'https://github.com/acme/web/pull/10', title: 'Revoir les taux', files: ['src/rates.ts', 'src/tax.ts'], prFiles: ['src/tax.ts'] },
        { kind: 'pr', number: 9, url: 'https://github.com/acme/web/pull/9', title: '<b>Totaux</b>', files: ['src/total.ts'] },
      ],
    }),
    order('unknown', 'building', now, { title: 'Exporter en CSV', action: 'its agent builds the change', overlaps: null, overlapsUnknown: ['the open PRs of the repository'] }),
    order('alone', 'building', now, { title: 'Garder le menu ouvert', action: 'its agent builds the change', overlaps: [] }),
  ]);
  await enter(page);
  const others = part(page, 'Changement').getByRole('region', { name: 'Travaux voisins' });
  await look(page, 'Arrondir la TVA');
  await expect(others.getByRole('listitem')).toHaveText([
    'Refaire la TVA · web/tax · PR #8 : src/tax.ts, src/total.ts et 3 de plus',
    'Revoir les taux · web/rates : src/rates.ts, src/tax.ts, dont src/tax.ts dans la PR #10',
    '<b>Totaux</b> · PR #9 : src/total.ts',
  ]);
  await expect(others).toContainText('Et 2 de plus.');

  await look(page, 'Exporter en CSV');
  await expect(others).toHaveText('Fleet n’a pas pu lire tous les autres travaux du dépôt.');

  await look(page, 'Garder le menu ouvert');
  await expect(act(page)).toContainText('Son agent écrit le code.');
  await expect(others).toHaveCount(0);
});

test('Other work that is over leaves an order that cannot be read again', { tag: '@flow' }, async ({ page }) => {
  const crossed = order('crossed', 'building', now, {
    title: 'Arrondir la TVA', action: 'its agent builds the change',
    overlaps: [{ kind: 'pr', number: 8, url: 'https://github.com/acme/web/pull/8', title: 'Refaire la TVA', files: ['src/tax.ts'] }],
  });
  await page.clock.install({ time: now });
  const { chat } = await factory(page, [crossed]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  const others = part(page, 'Changement').getByRole('region', { name: 'Travaux voisins' });
  await expect(others.getByRole('listitem')).toHaveText(['Refaire la TVA · PR #8 : src/tax.ts']);

  chat.factory.lost = crossed.id;
  chat.factory.orders = [{ ...crossed, overlaps: [] }];
  await page.clock.runFor(41_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(others).toHaveCount(0);

  chat.factory.orders = [{ ...crossed, overlaps: null, overlapsUnknown: ['the open PRs of the repository'] }];
  await page.clock.runFor(21_000);
  await expect(others).toHaveText('Fleet n’a pas pu lire tous les autres travaux du dépôt.');
});

test('A review that refuses a change sends it back to the code', { tag: '@flow' }, async ({ page }) => {
  await start(page, [refused]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(act(page)).toContainText('La relecture a trouvé 2 points bloquants. Son agent les corrige.');
  await stepsAre(page).toEqual(['Changement, en cours', 'Contrôles, à refaire', 'Relecture, renvoyé', 'Fusion, à venir']);
});

const [first, second, proposed, later] = ['a1', 'b2', 'c3', 'd4'].map((two) => two.repeat(20));
const settle = (n: number) =>
  `${n} blocking ${n > 1 ? 'objections' : 'objection'} that only its agent answered: \`fleet order retry tva\` has the change checked again, or merge its PR on GitHub as it is`;
/** Its second round still blocks, and only its agent answered. */
const contested = order('tva', 'reviewing', now, {
  title: 'Arrondir la TVA', who: 'owner', hold: settle(1), action: settle(1), pr: { ...pull, number: 12, head: proposed },
  evidence: evidence({
    'review.logic': only('logic'),
    'review.attack_tests': { state: 'declared' },
    'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
  }),
  reviews: [
    {
      ...{ axis: 'logic', round: 2, head: second, omitted: 0, notReviewed: ['package-lock.json'] },
      findings: [{ severity: 'medium', text: 'The total is rounded twice.' }],
      questions: [{ severity: 'high', text: 'A refund of half a cent is rounded up.' }],
    },
    { axis: 'threat', round: 1, head: first, findings: [{ severity: 'low', text: 'The rate is not logged.' }], questions: [], notReviewed: [], omitted: 0 },
  ],
  answer: '# Corrigé\u202f: oui\n<img src="x" onerror="alert(1)"> **fait**, voir [la PR](https://example.org) et https://example.com/x\u202e',
});
const card = (page: Page) => sheet(page).locator('[data-part=objection]');
const arbiter = (page: Page) => card(page).getByRole('region', { name: /Réponse de .*, non vérifiée/ });
const review = (page: Page, name: string) => sheet(page).getByRole('region', { name, exact: true });
const changed = (page: Page) => card(page).getByRole('link', { name: /^Ce qui a changé depuis/ });
/** The review that only its agent answered, among the evidence. */
const disputed = (page: Page) => part(page, 'Relecture').getByRole('list', { name: 'Relectures' }).getByRole('listitem').filter({ hasText: 'Logique' });
/** The pages that the window asked the system to open. */
async function links(page: Page) {
  await page.evaluate(() => {
    const host = window as unknown as { opened: string[]; __TAURI_INTERNALS__: { invoke(name: string, args: { url: string }): Promise<unknown> } };
    const { invoke } = host.__TAURI_INTERNALS__;
    host.opened = [];
    host.__TAURI_INTERNALS__.invoke = async (name, args) => (name === 'open_web_link' ? host.opened.push(args.url) : invoke(name, args));
  });
  return () => page.evaluate(() => (window as unknown as { opened: string[] }).opened);
}

test('An order to arbitrate shows what its owner needs, then has its version checked once more', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [reading, contested]);
  const opened = await links(page);
  await viewSays(page, 'Usine', '1 pour toi');
  await enter(page);
  await expect(list(page).locator('[data-order=tva]')).toContainText('Une objection');
  await look(page, 'Arrondir la TVA');
  await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Une objection');
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, 1 objection, à toi');

  await expect(arbiter(page)).toBeVisible();
  const inCard = (await card(page).innerText()).replace(/\s+/g, ' ');
  const cardPlaces = [
    'Une objection à trancher', 'Relecture de la logique, tour 2, sur la version b2b2b2b2', 'Grave A refund of half a cent',
    'Ce qui a changé depuis, de b2b2b2b2 à c3c3c3c3', 'Réponse de son agent, non vérifiée', '# Corrigé',
  ].map((words) => inCard.indexOf(words));
  expect(cardPlaces).not.toContain(-1);
  expect(cardPlaces, 'the order of the card').toEqual([...cardPlaces].sort((a, b) => a - b));

  const told = (await part(page, 'Relecture').innerText()).replace(/\s+/g, ' ');
  const places = [
    'La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.', 'Logique une objection contestée', 'L’agent n’a pas encore archivé le plan',
    'Logique, tour 2, le reste', 'Moyen The total is rounded twice', 'Non lu : package-lock.json', 'Sécurité, tour 1',
  ].map((words) => told.indexOf(words));
  expect(places).not.toContain(-1);
  expect(places, 'the order of the part').toEqual([...places].sort((a, b) => a - b));
  await expect(part(page, 'Relecture')).not.toContainText('Un agent qui n’a rien écrit du changement le relit');
  await expect(review(page, 'Sécurité'), 'nothing to settle there').not.toContainText('a1a1a1a1');
  await expect(disputed(page)).not.toContainText('acquis');
  await expect(disputed(page).locator('.text-success')).toHaveCount(0);
  await expect(disputed(page).locator('.text-warning')).toHaveCount(1);
  await expect(review(page, 'Logique').locator('.text-success')).toHaveCount(0);
  await expect(review(page, 'Logique').locator('.text-destructive'), 'what blocks').toHaveCount(1);
  await expect(review(page, 'Logique, le reste').locator('.text-destructive'), 'what does not').toHaveCount(0);

  await changed(page).click();
  expect(await opened()).toEqual([`https://github.com/acme/web/compare/${second}..${proposed}`]);

  await expect(act(page).getByRole('button', { name: 'Aller à l’objection' })).toBeVisible();
  await expect(act(page).locator('[data-part=does]').getByRole('button'), 'the one act').toHaveCount(1);
  await expect(sheet(page).getByRole('link', { name: 'PR #12 sur GitHub' })).toBeVisible();
  await card(page).getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
  await expect(card(page)).toContainText(/une relecture de plus, sur la version actuelle, par un autre modèle que celui de son agent/);
  expect(chat.factory.acted, 'nothing leaves on the first press').toEqual([]);
  await expect(card(page).locator('.order-choice')).toHaveAttribute('data-awake', '');
  await card(page).getByRole('button', { name: 'Faire vérifier', exact: true }).click();
  await expect(act(page)).toContainText('Un autre agent relit le changement.');
  await expect(act(page).getByRole('button')).toHaveCount(0);
  expect(chat.factory.acted).toEqual([{ act: 'retry', id: 'tva' }]);
});

test('The line of an order to arbitrate gives its count whole, beside the marks', { tag: '@flow' }, async ({ page }) => {
  await start(page, [{ ...contested, hold: settle(3), action: settle(3), movedAt: now - 95 * 60_000 }, reading]);
  await enter(page);
  const marksOf = (id: string) => list(page).locator(`[data-order=${id}] .order-marks`).boundingBox();
  const words = list(page).getByText('3 objections', { exact: true });
  for (const width of [350, 390, 1280, 1512]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(words).toBeVisible();
    expect(await words.evaluate((el) => [el.scrollWidth - el.clientWidth, el.scrollHeight - el.clientHeight]), `cut at ${width} px`).toEqual([0, 0]);
    const [marks, said] = [await marksOf('tva'), await words.boundingBox()];
    expect(said!.x, `over the marks at ${width} px`).toBeGreaterThanOrEqual(marks!.x + marks!.width);
    expect((await marksOf('export'))!.width, `marks of one width at ${width} px`).toBe(marks!.width);
  }
});

test('An order to arbitrate says as well that its base requires no check', { tag: '@flow' }, async ({ page }) => {
  await start(page, [{
    ...contested, caution,
    pr: { ...contested.pr!, weakened: ['.github/workflows/ci.yml (CI)'], checks: [{ name: 'Deploy', state: 'skipped' }, { name: 'Tests', state: 'passed' }] },
  }]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Une objection');
  await expect(act(page).getByRole('button', { name: 'La PR change sa CI : .github/workflows/ci.yml, dans Changement' })).toBeVisible();
  await act(page).getByRole('button', { name: 'main n’exige aucun contrôle, dans Contrôles' }).click();
  await expect(part(page, 'Contrôles').getByRole('heading', { level: 2 })).toBeFocused();
  await expect(part(page, 'Contrôles')).toContainText('Preuve plus faible : main n’exige aucun contrôle sur GitHub.');
  for (const words of ['.github/workflows/ci.yml', 'Preuve plus faible']) await expect.poll(async () => (await sheet(page).innerText()).split(words).length - 1, `${words}, once`).toBe(1);
  await expect(part(page, 'Relecture')).toContainText('La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.');
  await expect(part(page, 'Contrôles').getByRole('list', { name: 'Contrôles de la PR' }).getByRole('listitem')).toHaveText(['Testsréussi', 'Deploysauté']);
});

test('An order to arbitrate names the tests that its change weakens before what its owner can do', { tag: '@flow' }, async ({ page }) => {
  const long = `app/desktop/tests/${'session_expired_'.repeat(5)}after_a_restart.spec.ts`;
  await factory(page, [{ ...contested, pr: { ...contested.pr!, weakened: ['tests/login.test.ts (deleted)', `${long} (adds \`test.skip\`)`] } }]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  const told = act(page).getByRole('button', { name: `La PR ajoute de quoi empêcher des tests de tourner : ${long} (test.skip), dans Changement` });
  await expect(act(page).locator('[data-part=points] > *')).toHaveText([
    'La PR supprime un fichier de tests : tests/login.test.ts',
    /^La PR ajoute de quoi empêcher des tests de tourner/,
    'Contrôles exigés réussis',
    'Fichiers pas tous lus ici',
    'Tests d’attaque gardés : seul son agent le dit',
  ]);
  await expect(card(page)).toContainText('La PR supprime un fichier de tests : tests/login.test.ts.');
  const check = act(page).getByRole('button', { name: 'Aller à l’objection' });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(act(page).getByText('Une objection. Un fichier de tests supprimé, des tests empêchés de tourner')).toBeInViewport({ ratio: 1 });
  await act(page).getByRole('button', { name: /^Une objection/ }).click();
  for (const text of [1, 2]) {
    if (text > 1) await enlarge(page, text);
    for (const [width, height] of [[360, 780], [390, 844], [430, 932], [844, 390], [780, 360], [1280, 900], [1512, 900]]) {
      await page.setViewportSize({ width, height });
      await expect(async () => {
        expect(await told.evaluate((el) => el.scrollWidth - el.clientWidth), `cut at ${width} px, text ${text}`).toBeLessThanOrEqual(0);
        /** In a low window they scroll over what its owner can do. */
        await act(page).locator('[data-part=points]').evaluate((el) => el.scrollTo(0, el.scrollHeight));
        const [said, sent] = [(await told.boundingBox())!, (await check.boundingBox())!];
        expect(said.y + said.height <= sent.y || said.x + said.width <= sent.x, `apart from its buttons at ${width} px, text ${text}`).toBe(true);
      }).toPass();
    }
  }
});

test('An order to arbitrate names the optional checks that failed before what its owner can do', { tag: '@flow' }, async ({ page }) => {
  const optional = { failed: ['compare'], more: 0, running: false, whole: true };
  const action = `${settle(1)}; look first at its optional checks that failed: compare`;
  await factory(page, [{ ...contested, action, pr: { ...contested.pr!, optional } }]);
  await enter(page);
  const short = list(page).getByText('Compare en échec, tests d’attaque non vérifiés', { exact: true });
  await expect(short).toHaveAttribute('data-tone', 'attention');
  const [marks, state] = [list(page).locator('[data-order=tva] .order-marks'), list(page).getByText('Une objection', { exact: true })];
  for (const width of [350, 390, 1280, 1512]) {
    await page.setViewportSize({ width, height: 900 });
    const [line, note, count, way] = await Promise.all([rows(page), short, state, marks].map(async (one) => (await one.boundingBox())!));
    expect(note.y, `under its title at ${width} px`).toBeGreaterThanOrEqual(line.y + line.height);
    for (const other of [count, way]) expect(note.y >= other.y + other.height || note.y + note.height <= other.y, `beside its marks at ${width} px`).toBe(true);
  }
  await look(page, 'Arrondir la TVA');
  await expect(act(page).getByRole('button', { name: 'Contrôle facultatif en échec : compare, dans Contrôles' })).toHaveAttribute('data-tone', 'attention');
  const said = act(page).getByText(/(?:Contrôle facultatif en échec : compare|Compare en échec)/);
  const way = act(page).getByRole('button', { name: 'Aller à l’objection' });
  for (const width of [350, 390, 1280, 1512]) {
    await page.setViewportSize({ width, height: 900 });
    for (const one of [said, way]) await expect(one).toBeVisible();
    await expect(async () => {
      const [own, sent] = await Promise.all([said, way].map(async (one) => (await one.boundingBox())!));
      expect(own.y + own.height <= sent.y || own.x + own.width <= sent.x, `apart from its buttons at ${width} px`).toBe(true);
    }).toPass();
  }
});

test('What the agent of a contested order answers is shown as it is written', { tag: '@flow' }, async ({ page }) => {
  await start(page, [contested]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(arbiter(page).getByRole('paragraph')).toHaveText(
    '# Corrigé : oui\n<img src="x" onerror="alert(1)"> **fait**, voir [la PR](https://example.org) et https://example.com/xU+202E', { useInnerText: true },
  );
  await expect(arbiter(page).locator('[data-part=invisible]')).toHaveText(['U+202E']);
  await expect(arbiter(page).locator('img, a, button, [role=link], h1, strong, code')).toHaveCount(0);
  await expect(page.locator('[data-part=factory]')).not.toContainText('Corrigé');
  await expect(sheet(page).getByText('Corrigé'), 'in one place').toHaveCount(1);
  await expect(await exchange(page)).not.toContainText('Corrigé');
});

test('Two reviews that refuse without a grave word are settled together', { tag: '@flow' }, async ({ page }) => {
  const [logic, threat] = contested.reviews;
  await start(page, [{
    ...contested, hold: settle(2), action: settle(2), pr: { ...contested.pr!, head: second },
    evidence: evidence({ 'review.logic': only('logic'), 'review.threat': only('threat') }),
    reviews: [{ ...logic, findings: [], questions: [] }, { ...threat, round: 2 }],
  }]);
  await enter(page);
  await expect(list(page)).toContainText('Deux objections');
  await look(page, 'Arrondir la TVA');
  const [one, other] = ['Logique', 'Sécurité'].map((name) => review(page, name));
  for (const each of [one, other]) await expect(each).toContainText('Le relecteur refuse cette version sans dire ce qui est grave.');
  await expect(other).toContainText('Relecture de sécurité, tour 2, sur la version a1a1a1a1');
  await expect(other.getByRole('listitem')).toHaveText(['MineurThe rate is not logged.']);
  await expect(review(page, 'Logique, le reste')).toContainText('Non lu : package-lock.json');
  await expect(review(page, 'Sécurité, le reste')).toHaveCount(0);
  await expect(changed(page)).toHaveText([/^Ce qui a changé depuis, de a1a1a1a1 à b2b2b2b2/]);
  const told = await card(page).innerText();
  const places = ['Relecture de la logique, tour 2', 'Relecture de sécurité, tour 2', 'Le code n’a pas changé depuis la version b2b2b2b2.', 'Ce qui a changé depuis, de a1a1a1a1', 'Réponse de son agent'].map((words) => told.indexOf(words));
  expect(places).not.toContain(-1);
  expect(places, 'both objections, then what changed').toEqual([...places].sort((a, b) => a - b));
  expect(told.match(/Réponse de son agent/g)).toHaveLength(1);
});

test('What two reviews of one version object to is compared once, and a cut report says so', { tag: '@flow' }, async ({ page }) => {
  const [logic, threat] = contested.reviews;
  await start(page, [{
    ...contested, hold: settle(2), action: settle(2),
    evidence: evidence({ 'review.logic': only('logic'), 'review.threat': only('threat') }),
    reviews: [{ ...logic, questions: [], omitted: 1 }, { ...threat, round: 2, head: second }],
  }]);
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(changed(page)).toHaveCount(1);
  await expect(review(page, 'Logique')).toContainText('1 de plus dans le rapport.');
  await expect(review(page, 'Logique')).not.toContainText('sans dire ce qui est grave');
  await expect(review(page, 'Logique, le reste').getByRole('listitem')).toHaveText(['MoyenThe total is rounded twice.']);
  await expect(review(page, 'Logique, le reste')).not.toContainText('de plus dans le rapport');
});

test('A review that only its agent answered asks for nothing while the other one goes on', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [{
    ...contested, who: 'fleet', hold: null, action: 'review.threat: round 2 runs', answer: undefined,
    evidence: evidence({ 'review.logic': only('logic'), 'review.threat': { state: 'waiting', why: 'round 2 runs' } }),
  }]);
  await enter(page);
  await expect(list(page)).toContainText('Relecture, tour 2');
  await look(page, 'Arrondir la TVA');
  await expect(part(page, 'Relecture')).toContainText('Un agent qui n’a rien écrit du changement le relit.');
  await expect(part(page, 'Relecture')).not.toContainText('La relecture s’est arrêtée');
  await expect(review(page, 'Logique')).toContainText('A refund of half a cent is rounded up.');
  await expect(disputed(page)).toHaveCount(1);
  await expect(disputed(page).locator('.text-success, .text-warning')).toHaveCount(0);
  await expect(act(page).getByRole('button')).toHaveCount(0);
});

test('A change merged on the word of its agent alone goes on saying so', { tag: '@flow' }, async ({ page }) => {
  const { reviews, evidence } = contested;
  await start(page, [order('ci', 'delivered', now), order('tva', 'delivered', now, { title: 'Arrondir la TVA', pr: contested.pr, reviews, evidence, missingAtMerge: ['review.logic'] })]);
  await enter(page);
  await show(page, 'Terminés');
  const reviewed = (id: string) => page.locator(`[data-part=factory] [data-order=${id}] [data-mark]`).nth(3);
  await expect(reviewed('ci')).toHaveAttribute('data-mark', 'done');
  await expect(reviewed('tva'), 'before it is opened').toHaveAttribute('data-mark', 'stopped');
  await look(page, 'Arrondir la TVA');
  await expect(reviewed('tva')).toHaveAttribute('data-mark', 'stopped');
  await expect(act(page)).toContainText('il manquait encore ceci : relecture de la logique');
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, arrêté ici');
  await expect(part(page, 'Relecture')).toContainText('La relecture s’est arrêtée sur ce qui suit, et seul son agent y a répondu.');
  await expect(part(page, 'Relecture')).toContainText('A refund of half a cent is rounded up.');
  await expect(part(page, 'Relecture')).not.toContainText(/n’a plus rien de bloquant contre cette version|par un autre modèle/);
  await expect(disputed(page)).toHaveCount(1);
  await expect(disputed(page).locator('.text-success, .text-warning'), 'neither given nor waited for').toHaveCount(0);
  await expect(act(page).getByRole('button'), 'nothing is left to settle').toHaveText(['Fermer l’onglet', 'Suivant : MCP']);
});

test('A change merged before its review was given never says that it was reviewed', { tag: '@flow' }, async ({ page }) => {
  const due = { state: 'waiting' as const, why: 'round 1 starts once the required checks pass' };
  await start(page, [order('ci', 'delivered', now), order('menu', 'delivered', now, { title: 'Garder le menu ouvert', evidence: evidence({ 'review.logic': due }), missingAtMerge: ['review.logic'] })]);
  await enter(page);
  await show(page, 'Terminés');
  await expect(list(page).locator('[data-order=menu] [data-mark]').nth(3)).toHaveAttribute('data-mark', 'stopped');
  await look(page, 'Garder le menu ouvert');
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, arrêté ici');
  await expect(part(page, 'Relecture')).toContainText('Cette étape n’est pas allée au bout.');
});

test('What the owner settles comes from one reading of the order, and never green before it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await factory(page, [contested]);
  chat.factory.lost = contested.id;
  await enter(page);
  await look(page, 'Arrondir la TVA');
  await expect(act(page).getByRole('button', { name: 'Aller à l’objection' })).toBeVisible();
  await expect(card(page)).toContainText('Le détail de l’objection n’a pas pu être lu.');
  await expect(part(page, 'Relecture')).toContainText('seul son agent y a répondu');
  await expect(disputed(page)).toHaveCount(1);
  await expect(disputed(page).locator('.text-success')).toHaveCount(0);

  chat.factory.lost = undefined;
  await page.clock.runFor(21_000);
  await expect(arbiter(page)).toBeVisible();
  chat.factory.lost = contested.id;
  chat.factory.orders = [{ ...contested, movedAt: now, pr: { ...contested.pr!, head: later }, answer: 'Corrigé autrement.' }];
  await page.clock.runFor(41_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(arbiter(page)).toContainText('# Corrigé');
  await expect(changed(page)).toHaveText(/^Ce qui a changé depuis, de b2b2b2b2 à c3c3c3c3/);

  chat.factory.lost = undefined;
  await page.clock.runFor(21_000);
  await expect(arbiter(page)).toContainText('# Corrigé');
  await sheet(page).getByRole('button', { name: 'Un nouveau commit est là' }).click();
  await expect(arbiter(page)).toContainText('Corrigé autrement.');
  await expect(changed(page)).toHaveText(/^Ce qui a changé depuis, de b2b2b2b2 à d4d4d4d4/);
});

test('The keyboard goes from the orders to a sheet, to what its steps lead to, and back', { tag: '@flow' }, async ({ page }) => {
  await start(page, [reading, merge]);
  await viewSays(page, 'Usine', '1 pour toi');
  await page.keyboard.press('u');
  await expect(rows(page).first()).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(rows(page).last()).toBeFocused();
  await expect(sheet(page), 'a line that is passed over opens nothing').toHaveCount(0);
  await page.keyboard.press('k');
  await expect(rows(page).first()).toBeFocused();
  await page.keyboard.press('j');
  for (const key of ['ArrowRight', 'Enter']) {
    await page.keyboard.press(key);
    await expect(title(page)).toHaveText('Exporter les factures en CSV');
    await expect(title(page)).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(rows(page).last()).toBeFocused();
  }
  await page.keyboard.press('Enter');
  await page.keyboard.press('Tab');
  await expect(steps(page).first()).toBeFocused();
  await page.keyboard.press('Tab');
  await page.keyboard.press('Enter');
  await expect(part(page, 'Contrôles').getByRole('heading', { level: 2 })).toBeFocused();
  await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
  await page.keyboard.press('Escape');
  await expect(rows(page).last()).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(view(page)).toBeHidden();
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await page.keyboard.press('f');
  await page.keyboard.press('1');
  await expect(view(page)).toBeVisible();
});

test('The conversation stays beside the factory, with its draft', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await start(page, [reading]);
  const field = page.getByRole('main').locator('[data-part=composer] textarea');
  await page.keyboard.press('/');
  await field.fill('Où en est l’export ?');
  await enter(page);
  await expect(field).toBeVisible();
  await expect(field).toHaveValue('Où en est l’export ?');
  const [left, right] = [await view(page).boundingBox(), await page.getByRole('main').boundingBox()];
  expect(left!.x + left!.width).toBeLessThanOrEqual(right!.x + 1);
  await rows(page).first().focus();
  await page.keyboard.press('/');
  await expect(field).toBeFocused();
  await expect(view(page)).toBeVisible();
  // In a narrow window the factory is alone.
  await page.setViewportSize({ width: 1000, height: 900 });
  await expect(field).toBeHidden();
  await expect(view(page)).toBeVisible();
});

test('A sheet takes the place of the conversation, then gives it back where it was read', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await answered(page, Array.from({ length: 30 }, (_, i) => `Point ${i + 1} : ${'le menu garde sa place, '.repeat(9)}`).join('\n\n'), [reading]);
  await enter(page);
  const talk = page.locator('main');
  const field = talk.locator('[data-part=composer] textarea');
  await expect.poll(() => talk.evaluate((el) => Math.round(el.scrollHeight - el.clientHeight - el.scrollTop)), 'read to its end').toBe(0);
  await rows(page).first().click();
  await expect(title(page)).toBeFocused();
  await expect(field).toBeHidden();
  await page.setViewportSize({ width: 1440, height: 760 });
  const left = await title(page).evaluate((el) => {
    el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    const talk = document.querySelector('main')!;
    return Math.round(talk.scrollHeight - talk.clientHeight - talk.scrollTop);
  });
  expect(left, 'at its end in its first frame').toBe(0);
  await expect(field).toBeVisible();

  await rows(page).first().click();
  await page.keyboard.press('/');
  await expect(field).toBeFocused();
  await expect(sheet(page)).toBeHidden();
  await inHand(page, 'Exporter').click();
  await expect(title(page)).toBeFocused();
});

test('An order that moves shows by itself, and a reading that fails keeps the last one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, state } = await start(page, [reading]);
  await enter(page);
  await look(page, 'Exporter');
  await expect(step(page, 'Relecture')).toHaveAccessibleName('Relecture, en cours');
  await expect(act(page).getByRole('link')).toHaveCount(0);
  chat.factory.orders = [{ ...reading, movedAt: now, phase: 'ready', who: 'owner', action: `merge ${pull.url} on GitHub`, evidence: evidence() }];
  await page.clock.runFor(21_000);
  await expect(step(page, 'Fusion')).toHaveAccessibleName('Fusion, à toi');
  await expect(act(page).getByRole('link', { name: 'Fusionner #9' }), 'the foot follows the order').toBeVisible();
  await viewSays(page, 'Usine', '1 pour toi');
  chat.factory.failure = 'timeout';
  await page.clock.runFor(21_000);
  await expect(sheet(page)).toContainText('Fleet ne répond pas. Les ordres continuent, cette page date');
  await up(page);
  await expect(view(page)).toContainText('Fleet ne répond pas. Les ordres continuent, cette page date');
  await expect(rows(page)).toHaveCount(1);
  chat.factory.failure = undefined;
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(view(page)).toContainText('Hors connexion. Les ordres continuent, cette page date');
});

test('An order that closes stays until the owner goes elsewhere', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, [merge, reading]);
  await enter(page);
  await look(page, 'redirection');
  chat.factory.orders = [reading, order('connexion', 'delivered', now, { title: merge.title })];
  await page.clock.runFor(21_000);
  await expect(act(page).getByRole('heading')).toHaveText('Fusionné');
  await expect(title(page)).toHaveText(merge.title!);
  await up(page);
  await expect(rows(page)).toHaveText([/^Exporter/]);
  await expect(rows(page).first(), 'its own line is gone').toBeFocused();
});

test('An order that moves shows at once when the daemon tells of it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.follows = true;
      chat.factory.orders = [reading];
    },
  });
  await enter(page);
  await look(page, 'Exporter');
  await expect(step(page, 'Relecture')).toHaveAccessibleName(/en cours/);
  await page.clock.runFor(300);
  await expect.poll(() => chat.factory.calls.filter((call) => 'after' in call).length).toBe(1);
  chat.factory.orders = [{ ...reading, movedAt: now, phase: 'ready', who: 'owner', action: `merge ${pull.url} on GitHub`, evidence: evidence() }];
  await expect(step(page, 'Fusion')).toHaveAccessibleName(/à toi/);
  await page.clock.runFor(300);
  await expect.poll(() => chat.factory.calls.filter((call) => 'after' in call).length, 'it goes on following').toBe(2);
});

test('The older orders come on demand', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c'].map((id) => order(id, 'delivered', now));
    },
  });
  await enter(page);
  await show(page, 'Terminés');
  await expect(rows(page)).toHaveCount(2);
  await view(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(rows(page)).toHaveCount(3);
  await expect(view(page).getByRole('button', { name: 'Plus anciens' })).toHaveCount(0);
});

test('An order that closes while the older ones are shown leaves no gap', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await enter(page);
  await show(page, 'Terminés');
  await view(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(rows(page)).toHaveCount(4);
  chat.factory.orders = [order('new', 'delivered', now), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(rows(page)).toHaveText([/Ordre new/, /Ordre a/, /Ordre b/, /Ordre c/, /Ordre d/]);
});

test('More orders than one page that close at once start the list again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await enter(page);
  await show(page, 'Terminés');
  await view(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(rows(page)).toHaveCount(4);
  chat.factory.orders = [...['x', 'y', 'z'].map((id) => order(id, 'delivered', now)), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(rows(page)).toHaveText([/Ordre x/, /Ordre y/]);
  await view(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(rows(page)).toHaveText([/Ordre x/, /Ordre y/, /Ordre z/, /Ordre a/]);
});

test('An order whose own reading fails says so while its line goes on', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, [merge]);
  await enter(page);
  await look(page, 'redirection');
  const thread = await exchange(page);
  await expect(thread).toContainText('Ordre reçu');
  chat.factory.lost = merge.id;
  await page.clock.runFor(41_000);
  await expect(sheet(page)).toContainText('Le journal et les remarques datent de');
  await expect(thread).toContainText('Ordre reçu');
});

test('Without an order the factory says how to start one', { tag: '@flow' }, async ({ page }) => {
  await start(page, []);
  await enter(page);
  await expect(view(page)).toContainText('fleet order start web');
});

test('A daemon without orders offers no factory', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { now });
  await expect(otherViews(page)).toHaveCount(0);
  await page.keyboard.press('1');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

const factory = (page: Page, orders: FullOrder[], more: (peer: Factory) => void = () => {}) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, { enabled: true, acts: true, orders });
      more(chat.factory);
    },
  });
const editor = projectPage;
const fields = async (page: Page) => {
  for (const name of ['Code', 'Réservé']) await editor(page).getByRole('button', { name: 'Changer · ' + name }).click();
};
const edit = async (page: Page) => {
  await enter(page);
  await toProject(page);
  await expect(editor(page).getByRole('list', { name: 'Étapes' }).locator(':scope > li')).toHaveCount(6);
  await fields(page);
};

test('A project asks for more, reviewed part by part before it is saved', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [merge]);
  await edit(page);
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
  await expect(editor(page)).toContainText('Toujours toi, sur GitHub.');
  await editor(page).getByLabel('Consignes pour l’agent').fill('Utilise npm.\n\nÉcris en anglais. ');
  await editor(page).getByRole('button', { name: 'Ajouter une étape' }).click();
  await editor(page).getByLabel('Nom de l’étape 1').fill('Journal');
  await editor(page).getByLabel('Ce que demande l’étape 1').fill('ajoute une ligne à CHANGELOG.md');
  await expect(editor(page).getByRole('alert')).toContainText('minuscules, chiffres et tirets : « Journal »');
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toBeDisabled();
  await editor(page).getByLabel('Nom de l’étape 1').fill('journal');
  await editor(page).getByRole('button', { name: 'Changer · Relecture' }).click();
  await page.getByRole('menuitemradio', { name: 'À chaque changement' }).click();
  await editor(page).getByRole('button', { name: 'Revoir les 3 changements' }).click();
  await expect(editor(page).getByLabel('Changements')).toContainText('journal : ajoute une ligne à CHANGELOG.md');
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).locator('form > [role=status]')).toContainText('Les prochains travaux suivront ces étapes');
  expect(chat.factory.lines.web.workflow).toEqual({
    threatAlways: true, keep: [], reviewers: [], wakes: null,
    steps: [{ name: 'journal', ask: 'ajoute une ligne à CHANGELOG.md' }], guidance: ['Utilise npm.', 'Écris en anglais.'], dismissed: [],
  });
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
});

test('A line that changed elsewhere is never written over unseen, and a draft outlives the window', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  await edit(page);
  await editor(page).getByLabel('Fichiers et dossiers réservés').fill('migrations');
  await editor(page).getByRole('button', { name: 'Usine' }).click();
  await visit(page, 'Aujourd’hui');
  await expect(view(page)).toBeHidden();
  await edit(page);
  await expect(editor(page).getByLabel('Fichiers et dossiers réservés')).toHaveValue('migrations');
  chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, guidance: ['Utilise pnpm.'] } };
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).getByRole('alert')).toContainText('ont changé depuis ton brouillon');
  expect(chat.factory.lines.web.revision).toBe('r9');
  // What it would undo is shown first.
  await editor(page).getByRole('button', { name: 'Revoir les 2 changements' }).click();
  await expect(editor(page).getByLabel('Changements')).toContainText('Utilise pnpm.');
  await editor(page).getByRole('button', { name: 'Repartir de la version actuelle' }).click();
  await fields(page);
  await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue('Utilise pnpm.');
  await expect(editor(page).getByLabel('Fichiers et dossiers réservés')).toHaveValue('');
});

test('What is taken back from a line does not undo what the line becomes', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  await edit(page);
  await editor(page).getByLabel('Fichiers et dossiers réservés').fill('migrations');
  await editor(page).getByLabel('Fichiers et dossiers réservés').fill('');
  chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, guidance: ['Utilise pnpm.'] } };
  await page.reload();
  await edit(page);
  await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue('Utilise pnpm.');
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
});

test('A line saved by an editor that was left leaves the next one open to write', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  const { handle } = chat;
  let save: (() => void) | undefined;
  chat.handle = (q) => (q.line?.workflow ? new Promise<never>((done) => (save = () => done(handle(q) as never))) as never : handle(q));
  await edit(page);
  const guidance = editor(page).getByLabel('Consignes pour l’agent');
  const review = editor(page).getByRole('button', { name: 'Revoir le changement' });
  await guidance.fill('Utilise pnpm.');
  await review.click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect.poll(() => !!save).toBe(true);
  await editor(page).getByRole('button', { name: 'Usine' }).click();
  await toProject(page);
  await review.click();
  await expect(guidance).toHaveCount(0);
  save!();
  await fields(page);
  await expect(guidance).toHaveValue('');
  await guidance.pressSequentially('Utilise npm.');
  await expect(guidance).toHaveValue('Utilise npm.');
});

test('A line that was saved without an answer does not undo what the line becomes', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  const { handle } = chat;
  await edit(page);
  chat.handle = (q) => q.line?.workflow ? (handle(q), 'timeout') : q.line ? 'timeout' : handle(q);
  await editor(page).getByLabel('Consignes pour l’agent').fill('Utilise pnpm.');
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).getByRole('alert')).toBeVisible();
  chat.handle = handle;
  for (const guidance of ['Utilise pnpm.', 'Utilise npm.']) {
    chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, guidance: [guidance] } };
    await page.reload();
    await edit(page);
    await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue(guidance);
    await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
  }
});

test('A line that cannot be read is mended as it shows', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [], (peer) => { peer.lines.web = { revision: 'r1', workflow: plain, problem: 'its file is damaged' }; });
  await edit(page);
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).locator('form > [role=status]')).toContainText('Enregistré');
  expect(chat.factory.lines.web).toMatchObject({ revision: 'r2', workflow: plain });
});

/** The name of a work that is not launched yet. */
const named = (form: Locator) => form.getByRole('button', { name: /^Nom du travail/ });

test('The owner starts an order here, and a refusal keeps what was typed', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [], (peer) => { peer.follows = true; });
  await enter(page);
  await view(page).getByRole('button', { name: 'Nouveau travail' }).click();
  const form = view(page).getByRole('form', { name: 'Nouveau travail' });
  await form.getByLabel('Demande').fill('Réparer la redirection après la connexion\n\nElle va à l’accueil.');
  await expect(named(form)).toHaveText('reparer-la-redirection-apres');
  chat.factory.refusal = 'project web has 2 repos: pass --repo';
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(form.getByRole('alert')).toHaveText(/^Fleet ne l’a pas lancé\. Ce projet a plusieurs dépôts.*\. Ta demande reste ici\.$/);
  await expect(form.getByLabel('Demande')).toHaveValue(/^Réparer/);
  chat.factory.refusal = undefined;
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(title(page)).toHaveText('Réparer la redirection après la connexion');
  // The daemon answers before the agent runs. Nothing waits for the owner meanwhile.
  await expect(act(page)).toContainText('Son agent démarre.');
  await expect(page.locator('[data-part=factory] h1')).toHaveText('1 ordre');
  expect(chat.factory.acted.at(-1)).toMatchObject({ act: 'start', project: 'web', slug: 'reparer-la-redirection-apres' });
  chat.factory.orders = chat.factory.orders.map((one) => ({ ...one, phase: 'planning', who: 'agent', action: 'its agent writes the plan' }));
  await expect(act(page)).toContainText('Son agent écrit le plan.');
});

const writing = async (page: Page) => {
  await enter(page);
  await view(page).getByRole('button', { name: 'Nouveau travail' }).click();
  return view(page).getByRole('form', { name: 'Nouveau travail' });
};
const migrations = { revision: 'r1', workflow: { ...plain, keep: ['migrations'] } };

test('The owner sees what no order may change, and is told when the request names some of it', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [], (peer) => { peer.lines.web = migrations; });
  const form = await writing(page);
  const request = form.getByLabel('Demande');
  await expect(request).toHaveAccessibleDescription(/réservés : \.github, scripts et migrations\..* même si la demande l’autorise : .* passe par un terminal\.$/);
  await request.pressSequentially('Laisser scripts/ci.sh et db/migrations/1.sql');
  await expect(form.getByRole('status')).toContainText('Cette demande nomme scripts et migrations. Aucun travail lancé d’ici n’y touche, même si elle l’autorise');
  expect(chat.factory.asked.filter(({ task }) => task).length).toBeLessThan(20);
  await request.fill('Réécrire les scripts, sauf db/migrations/1.sql');
  await expect(form.getByRole('status')).toContainText('Cette demande nomme migrations.');
  const held = holdRequest('line');
  await request.fill('Laisser README.md');
  await expect(form.getByRole('status')).toBeHidden();
  await expect.poll(held.waiting).toBe(true);
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(title(page)).toHaveText('Laisser README.md');
});

test('The owner reads what an order may change although other names are reserved', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], (peer) => {
    peer.opens = ['.claude'];
    peer.projects = ['web', 'api'];
    peer.lines.api = { revision: 'r1', workflow: { ...plain, keep: ['.Claude'] } };
  });
  const form = await writing(page);
  const request = form.getByLabel('Demande');
  await form.getByLabel('Projet').selectOption('web');
  await expect(request).toHaveAccessibleDescription(
    /passe par un terminal\. Exception : sous \.claude, un travail change ce que la demande dit\. Chaque version reçoit alors une relecture de sécurité\.$/,
  );
  await form.getByLabel('Projet').selectOption('api');
  await expect(request).toHaveAccessibleDescription(/ : \.github, scripts et \.Claude\..* passe par un terminal\.$/);
  await edit(page);
  const reserved = editor(page).getByLabel('Fichiers et dossiers réservés');
  await expect(reserved).toHaveAccessibleDescription(/ Il ouvre \.claude, .* écris ce nom ici pour le fermer\.$/);
  await reserved.fill('.Claude');
  await expect(reserved).toHaveAccessibleDescription(/ Etabli réserve déjà [^:]*\.$/);
});

test('Another project says its own reserved names, and never those of the one before', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [], (peer) => {
    peer.projects = ['web', 'api'];
    peer.lines.web = migrations;
  });
  const form = await writing(page);
  const request = form.getByLabel('Demande');
  const task = 'Laisser scripts/ci.sh et db/migrations/1.sql';
  await form.getByLabel('Projet').selectOption('web');
  await request.fill(task);
  await expect(form.getByRole('status')).toContainText('nomme scripts et migrations.');
  const held = holdRequest('line');
  await form.getByLabel('Projet').selectOption('api');
  await expect.poll(held.calls).toBe(2);
  await expect(request).toHaveAccessibleDescription('');
  await expect(form.getByRole('status')).toBeHidden();
  held.release(chat.factory.line({ project: 'api', task }));
  await expect(request).toHaveAccessibleDescription(/réservés : \.github et scripts\./);
  await expect(form.getByRole('status')).toContainText('nomme scripts.');
});

test('A daemon that does not read a request still says what is reserved, and starts it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [], (peer) => { peer.older = true; });
  const form = await writing(page);
  const request = form.getByLabel('Demande');
  await request.fill('Laisser scripts/ci.sh');
  await expect.poll(() => chat.factory.asked.some(({ task }) => task)).toBe(true);
  await expect(request).toHaveAccessibleDescription(/réservés : \.github et scripts\./);
  await expect(form.getByRole('alert')).toBeHidden();
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(title(page)).toHaveText('Laisser scripts/ci.sh');
});

test('An order starts with what its owner expects, and a refusal keeps it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [], (peer) => { peer.expects = true; });
  const form = await writing(page);
  const [expected, same] = [form.getByLabel('Résultat attendu'), form.getByLabel('À ne pas changer')];
  await form.getByLabel('Demande').fill('Réparer la redirection');
  await expected.fill(' La page demandée s’ouvre ');
  await same.fill('Les mots de passe');
  chat.factory.refusal = 'order start refused: order web-1 carries this request without these expectations';
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(form.getByRole('alert')).toContainText('Un ordre porte déjà cette demande, sans ces attentes');
  await expect(expected).toHaveValue(' La page demandée s’ouvre ');
  await expect(same).toHaveValue('Les mots de passe');
  chat.factory.refusal = undefined;
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(title(page)).toHaveText('Réparer la redirection');
  const asked = { act: 'start', project: 'web', slug: 'reparer-la-redirection', task: 'Réparer la redirection' };
  expect(chat.factory.acted.at(-1)).toEqual({ ...asked, expected: 'La page demandée s’ouvre', mustNotChange: 'Les mots de passe' });

  await enter(page);
  await view(page).getByRole('button', { name: 'Nouveau travail' }).click();
  await expect(expected).toHaveValue('');
  await expect(same).toHaveValue('');
  await form.getByLabel('Demande').fill('Réparer le menu');
  await expected.fill('  ');
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(() => chat.factory.acted.at(-1)).toEqual({ act: 'start', project: 'web', slug: 'reparer-le-menu', task: 'Réparer le menu' });
});

test('An older daemon is not asked for what it would refuse', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  const form = await writing(page);
  await form.getByLabel('Demande').fill('Réparer le menu');
  await expect(form.getByRole('textbox')).toHaveCount(1);
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(() => chat.factory.acted.at(-1)).toEqual({ act: 'start', project: 'web', slug: 'reparer-le-menu', task: 'Réparer le menu' });
});

test('The merge shows what its owner expected, and green is what the review saw alone', { tag: '@flow' }, async ({ page }) => {
  const expected = { name: 'expected', text: 'La page demandée s’ouvre' };
  const same = { name: 'mustNotChange', text: 'Les mots de passe' };
  const mine = { who: 'owner' as const, pr: pull, action: `merge ${pull.url} on GitHub` };
  await start(page, [
    order('vu', 'ready', now, { ...mine, expectations: [{ ...expected, state: 'shown', place: 'tests/login.test.ts:12' }, { ...same, state: 'unchecked', place: null }] }),
    order('faux', 'ready', now, { ...mine, expectations: [{ ...expected, state: 'contradicted', place: 'src/login.ts:4' }, { ...same, state: 'unchecked', place: 'aucun test' }] }),
    order('rien', 'ready', now, mine),
  ]);
  await enter(page);
  const own = part(page, 'Résultat').getByRole('list', { name: 'Tes attentes' });
  const seen = (tone: string) => own.getByRole('listitem').filter({ has: page.locator(`svg.${tone}`) });
  await look(page, 'Ordre vu');
  await expect(own.getByRole('listitem')).toHaveText(['Résultat attendu : La page demandée s’ouvremontré, tests/login.test.ts, ligne 12', 'À ne pas changer : Les mots de passenon vérifié']);
  await expect(seen('text-success')).toHaveText([/La page demandée/]);
  await expect(seen('text-warning')).toHaveText([/Les mots de passe/]);
  await expect(step(page, 'Résultat'), 'the worst of them').toHaveAccessibleName('Résultat, non vérifié');

  await look(page, 'Ordre faux');
  await expect(own.getByRole('listitem')).toHaveText([/contredit, src\/login\.ts, ligne 4$/, /non vérifié, aucun test$/]);
  await expect(seen('text-destructive')).toHaveText([/La page demandée/]);
  await expect(seen('text-success')).toHaveCount(0);
  await expect(step(page, 'Résultat')).toHaveAccessibleName('Résultat, contredit');
  await expect(act(page).getByRole('heading')).toHaveText('Prêt, à regarder');
  const gap = act(page).getByRole('button').first();
  await expect(gap).toHaveText('Contredit par la relecture : La page demandée s’ouvre');
  await expect(gap).toHaveAccessibleName('Contredit par la relecture : La page demandée s’ouvre, dans Résultat');

  await look(page, 'Ordre rien');
  await expect(act(page).getByRole('heading')).toHaveText('Prêt à fusionner');
  await expect(own).toHaveCount(0);
  await expect(step(page, 'Résultat')).toHaveCount(0);
});

test('An order that starts late leaves what was typed since in a window that started over', { tag: '@flow' }, async ({ page }) => {
  let over = false;
  const { holdRequest, refresh } = await open(page, (b) => void (b.desktop.feed.reset = over), true, true, {
    now,
    prepare: (chat) => void Object.assign(chat.factory, { enabled: true, acts: true, orders: [] }),
  });
  const form = view(page).getByRole('form', { name: 'Nouveau travail' });
  const again = async () => {
    await enter(page);
    await view(page).getByRole('button', { name: 'Nouveau travail' }).click();
  };
  await again();
  await form.getByLabel('Demande').fill('Réparer la redirection');
  const held = holdRequest('order');
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(held.waiting).toBe(true);
  over = true;
  await refresh();
  over = false;
  await expect(form).toHaveCount(0);
  await again();
  await named(form).click();
  await form.getByLabel('Nom du travail').fill('seconde-idee');
  held.release({ version: 1, order: 'reparer-la-redirection', refused: null });
  await show(page, 'En cours');
  await again();
  await expect(form.getByLabel('Demande')).toHaveValue('Réparer la redirection');
  await expect(named(form)).toHaveText('seconde-idee');
});

test('An order goes on being the owner’s to act on once its project takes no more', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [reading], (peer) => { peer.projects = []; });
  await enter(page);
  await look(page, 'Exporter');
  await expect(await other(page, 'Abandonner…')).toBeVisible();
  await page.keyboard.press('Escape');
  await up(page);
  await expect(view(page).getByRole('button', { name: 'Nouveau travail' })).toHaveCount(0);
});

test('An order that stopped is started again or given up, with its reason', { tag: '@flow' }, async ({ page }) => {
  const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
  const reading = order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why, pr: pull });
  const { chat } = await factory(page, [reading]);
  await enter(page);
  await look(page, 'Exporter');
  await expect(sheet(page)).not.toContainText(/Faire vérifier|seul son agent/);
  await sheet(page).getByRole('button', { name: 'Relancer' }).click();
  await expect(act(page)).toContainText('Un autre agent relit le changement.');
  await expect(sheet(page).getByRole('button', { name: 'Relancer' })).toHaveCount(0);
  await expect(title(page), 'the focus of the button that left').toBeFocused();
  await (await other(page, 'Abandonner…')).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask.getByRole('button', { name: 'Abandonner' })).toBeDisabled();
  await ask.getByLabel('Pourquoi').fill('Plus utile');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect(act(page)).toContainText('Cet ordre est abandonné');
  await expect(await other(page, 'Temps et jetons')).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Abandonner…' })).toHaveCount(0);
  expect(chat.factory.acted).toEqual([{ act: 'retry', id: 'export' }, { act: 'abandon', id: 'export', reason: 'Plus utile' }]);
  expect(chat.factory.orders[0]).toMatchObject({
    pr: pull, facts: expect.arrayContaining([...reading.facts, expect.objectContaining({ phase: 'abandoned' })]),
    steps: expect.arrayContaining([...reading.steps, expect.objectContaining({ phase: 'abandoned' })]),
  });
});

test('An order is put aside with its reason and taken up again, where the daemon can', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const mine = order('export', 'building', now, { title: 'Exporter', acts: ['suspend'], who: 'owner', action: 'answer its question: `fleet context --question q1`' });
  const { chat } = await factory(page, [mine, order('ancien', 'building', now, { title: 'Ancien' })]);
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toContainText('1 pour toi');
  await look(page, 'Ancien');
  await expect(await other(page, 'Abandonner…')).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Suspendre…' })).toHaveCount(0);
  await page.keyboard.press('Escape');

  await look(page, 'Exporter');
  await (await other(page, 'Suspendre…')).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask.getByRole('button', { name: 'Suspendre' })).toBeDisabled();
  await ask.getByLabel('Pourquoi').fill('Après la livraison.');
  await ask.getByRole('button', { name: 'Suspendre' }).click();
  await expect(act(page)).toContainText('Cet ordre est suspendu.');
  await expect(sheet(page).locator('.order-who')).toContainText('Suspendu : Après la livraison.');
  await expect(sheet(page).getByText(/Après la livraison/)).toHaveCount(1);
  await expect(act(page)).toContainText('Fleet ne réveille plus son agent');
  await expect(step(page, 'Changement')).toHaveAccessibleName('Changement, arrêté ici');
  await up(page);
  await expect(rows(page).filter({ hasText: 'Exporter' })).toHaveAccessibleName(/Code arrêté ici/);
  await expect(list(page)).toContainText('Suspendu');
  await expect(view(page).getByRole('heading', { level: 1 })).not.toContainText('pour toi');

  await look(page, 'Exporter');
  const resume = act(page).getByRole('button', { name: 'Reprendre' });
  await expect(resume).toBeVisible();
  // The margin ignores a press in the first 300 ms after the action changes.
  await page.clock.runFor(300);
  await resume.click();
  await expect(resume).toHaveCount(0);
  await expect(await other(page, 'Suspendre…')).toBeVisible();
  expect(chat.factory.acted).toEqual([{ act: 'suspend', id: 'export', reason: 'Après la livraison.' }, { act: 'resume', id: 'export' }]);
});

test('What came back in the last orders is proposed, and only the owner adds it', { tag: '@flow' }, async ({ page }) => {
  const nothing = { threatAlways: false, wakes: null, step: null, guidance: null };
  const guidance = 'Before you hand a version over, run what the check `lint` runs.';
  const { chat } = await factory(page, [], (peer) => {
    peer.lessons = [
      { id: 'check:lint', kind: 'check', value: 'lint', orders: ['export', 'menu'], of: 6, add: { ...nothing, guidance } },
      { id: 'stall', kind: 'stall', value: null, orders: ['menu', 'panier', 'taxe'], of: 6, add: { ...nothing, wakes: 2 } },
    ];
    peer.effects = [{ id: 'threat', kind: 'threat', value: null, before: { seen: 3, of: 10 }, after: { seen: 1, of: 4 } }];
  });
  await enter(page);
  await expect(view(page).getByRole('button', { name: 'Projets 2 propositions' })).toBeVisible();
  await toProject(page);
  const proposed = editor(page).getByRole('region', { name: 'Propositions du projet' }).getByRole('listitem');
  await expect(proposed).toHaveCount(2);
  await expect(proposed.first()).toContainText('2 des 6 derniers travaux : export, menu');
  // Another window changed the line: that is said, and nothing is left stuck.
  chat.factory.lines.web = { revision: 'r7', workflow: { ...plain, keep: ['db'] } };
  await proposed.last().getByRole('button', { name: 'Écarter' }).click();
  await expect(editor(page).getByRole('alert')).toContainText('Ces étapes ont changé entre-temps');
  await expect(proposed.last().getByRole('button', { name: 'Écarter' })).toBeEnabled();
  await proposed.first().getByRole('button', { name: 'Ajouter' }).click();
  await expect(proposed.first().getByRole('button', { name: 'Revoir' })).toBeVisible();
  await expect(proposed.getByRole('button', { name: 'Ajouter' })).toHaveCount(1);
  await fields(page);
  await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue(guidance);
  expect(chat.factory.lines.web.revision).toBe('r7');
  // Putting one aside sends no part of the draft, and keeps it.
  await proposed.getByRole('button', { name: 'Écarter' }).click();
  await expect(proposed.getByRole('button', { name: 'Ajouter' })).toHaveCount(0);
  await expect(editor(page).locator('form > [role=status]')).toContainText('Proposition écartée');
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], dismissed: ['stall'] });
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).locator('form > [role=status]')).toContainText('Enregistré');
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], guidance: [guidance], dismissed: ['stall'] });
  await editor(page).getByText('Ce que tes ajouts ont changé').click();
  await expect(editor(page)).toContainText('Avant, 3 travaux sur 10. Depuis, 1 travail sur 4.');
  await fields(page);
  // What another window put aside meanwhile stays aside.
  await editor(page).getByLabel('Consignes pour l’agent').fill('Utilise npm.');
  chat.factory.lines.web = { ...chat.factory.lines.web, revision: 'elsewhere', workflow: { ...plain, dismissed: ['stall', 'tests'] } };
  for (let i = 0; i < 2; i++) {
    await editor(page).locator('form').getByRole('button', { name: /^Revoir/ }).click();
    await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
    await expect(editor(page).getByRole('button', { name: 'Enregistrer' })).toHaveCount(0);
  }
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], guidance: ['Utilise npm.'], dismissed: ['stall', 'tests'] });
});

test('What the traces show is proposed with its proof, and starts only when the owner says so', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const found = (id: string, target: string, title: string): Improvement => ({
    id, target, title, cause: 'Chaque agent cherche la commande des tests.', request: 'Écris la commande dans le README.',
    proof: 'Le prochain ordre la lance du premier coup.', evidence: [{ order: 'export', quote: 'npm test: missing script' }], state: 'open', work: null,
  });
  const { chat, holdRequest } = await factory(page, [over], (peer) => {
    // No project takes orders any more: the ones that closed can still be read.
    peer.projects = [];
    peer.study = { every: 10, unread: 3, last: null, improvements: [] };
  });
  await enter(page);
  await toProject(page);
  const study = projectPage(page).getByRole('article', { name: 'Analyse des traces' });
  await expect(study).toContainText('Aucune analyse pour l’instant.');
  await study.getByRole('button', { name: 'Analyser maintenant' }).click();
  await expect(study).toContainText('Analyse de 3 ordres en cours');
  await expect(study.getByRole('button', { name: 'Analyser maintenant' })).toHaveCount(0);

  chat.factory.study = {
    every: 10, unread: 0,
    last: { status: 'complete', orders: 3, startedAt: now, endedAt: now, reason: null, model: 'gpt-x', partial: 1 },
    improvements: [found('i1-1', 'web', 'Dire comment lancer les tests'), found('i1-2', 'etabli', 'Raccourcir la consigne')],
  };
  await projectPage(page).getByRole('button', { name: 'Usine' }).click();
  await visit(page, 'Aujourd’hui');
  await enter(page);
  await page.clock.runFor(21_000);
  await expect(view(page).getByRole('button', { name: 'Projets 2 propositions' })).toBeVisible();
  await toProject(page);
  await expect(study).toContainText('Traces incomplètes pour 1 ordre');
  const proposed = study.getByRole('region', { name: 'Propositions' }).locator(':scope > ul > li');
  await proposed.first().getByText('Ce que montrent les traces · 1 extrait').click();
  await expect(proposed.first()).toContainText('« npm test: missing script »');
  await proposed.first().getByText('Ce que recevra l’agent').click();
  await expect(proposed.first().getByText('Écris la commande dans le README.')).toBeVisible();

  await expect(proposed).toHaveCount(1);
  await projectPage(page).getByRole('button', { name: 'Usine' }).click();
  await toProject(page, 'etabli');
  chat.factory.refusal = 'order study refused: no project holds etabli any more';
  await page.clock.runFor(300);
  await proposed.last().getByRole('button', { name: 'Lancer sur etabli' }).click();
  await expect(study.getByRole('alert')).toContainText('Fleet n’a plus de projet pour etabli.');
  chat.factory.refusal = undefined;
  await proposed.last().getByRole('button', { name: 'Écarter' }).click();
  await expect(proposed).toHaveCount(0);
  await projectPage(page).getByRole('button', { name: 'Usine' }).click();
  await toProject(page);
  await expect(proposed).toHaveCount(1);
  await page.clock.runFor(300);
  const list = holdRequest('orders');
  await proposed.first().getByRole('button', { name: 'Lancer sur web' }).click();
  // The order that starts is in hand at once, by the name that Fleet gives it, and its owner still reads the study.
  const tabs = places(page).locator('[data-part=tab-name]');
  await expect(tabs).toHaveText(['Aujourd’hui', 'Écris la commande dans le README.', 'web']);
  await expect(here(page)).toContainText('web');
  list.pass();
  await expect(proposed).toHaveCount(0);
  await page.clock.runFor(300);
  expect(chat.factory.acted.map((one) => one.act)).toEqual(['study', 'improve', 'dismiss', 'improve']);
  await expect(tabs).toHaveText(['Aujourd’hui', 'Écris la commande dans le README.', 'web']);
  await study.getByText('Dire comment lancer les tests · lancée sur web').click();
  await study.getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(title(page)).toHaveText('Écris la commande dans le README.');
});

test('A study says what it read before what it proposes, and an earlier one does the same', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const ran = { status: 'complete' as const, startedAt: now, endedAt: now, reason: null, model: 'gpt-x' };
  const found = (id: string, study: string, title: string, ...orders: string[]): Improvement => ({
    id, study, target: 'web', title, cause: 'Une cause.', request: 'Une demande.', proof: 'Une preuve.',
    evidence: orders.map((order) => ({ order, project: 'web', quote: 'npm test: missing script' })), state: 'open', work: null,
  });
  await factory(page, [over], (peer) => {
    peer.study = {
      every: 10, unread: 0,
      last: { ...ran, id: 'study-2', orders: 10, partial: 3, projects: { api: 3, web: 7 }, tools: { claude: 8, codex: 3 }, traces: { none: 2, part: 1, whole: 7 } },
      /** Kept from before Fleet wrote down the tools and the traces. */
      earlier: [{ ...ran, id: 'study-1', orders: 4, partial: 0, projects: { web: 4 }, tools: null, traces: null }],
      improvements: [found('i2-1', 'study-2', 'Dire comment lancer les tests', 'export', 'menu'), found('i1-1', 'study-1', 'Raccourcir la consigne', 'export')],
    };
  });
  await enter(page);
  await toProject(page);
  const study = projectPage(page).getByRole('article', { name: 'Analyse des traces' });
  await expect(study.getByRole('region', { name: 'Propositions' }).getByRole('button', { name: 'Lancer sur web' })).toHaveCount(2);
  const read = async () => (await study.innerText()).replace(/\s+/g, ' ');
  const order = [
    /10 ordres analysés [^.]*, par gpt-x\./,
    /Projet web pour 7 ordres, api pour 3 Agent Claude Code pour 8 ordres, Codex pour 3 \(un ordre qui change d’agent compte pour chacun\) Traces lues pour 7 ordres, seulement le journal pour 2, lues en partie pour 1/,
    /Traces incomplètes pour 3 ordres/,
    /À décider/,
    /Dire comment lancer les tests/,
    /S’appuie sur 2 des 10 ordres lus : export \(web\), menu \(web\)\./,
    /4 ordres analysés [^.]*, par gpt-x\./,
    /Projet web pour 4 ordres Agent inconnu Traces détail inconnu/,
    /Raccourcir la consigne/,
    /S’appuie sur 1 des 4 ordres lus : export \(web\)\./,
  ];
  await expect.poll(read).toMatch(new RegExp(order.map(({ source }) => source).join('.*')));
});

test('A started improvement of the rules stays in progress until its PR is merged', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const one = (id: string, title: string, work: string): Improvement => ({
    id, target: 'etabli', title, cause: 'Une cause.', request: 'Une demande.', proof: 'Une preuve.', evidence: [], state: 'started', work,
  });
  const agent = (id: string, slug: string, own: Partial<Member>): Member => ({
    id, slug, generation: `gen-${id}`, project: 'etabli', state: 'working', stage: 'code', fact: 'Working', base: 'Working', note: null,
    session: `session-${id}`, wake: null, pane: { agent: slug, harness: 'claude', state: 'working' },
    activity: { tool: 'Bash', at: new Date(now - 12_000).toISOString(), stalled: false }, pr: null, ...own,
  });
  const members = [
    agent('tproof', 'cli-boundary-proof', {}),
    agent('tarchive', 'archive-metadata', {
      fact: '#31 · Ready to merge', base: '#31 · Ready to merge', pane: { agent: 'archive', harness: 'claude', state: 'idle' },
      pr: { number: 31, state: 'OPEN', url: 'https://github.com/acme/etabli/pull/31' },
    }),
  ];
  const archive = one('i1-2', 'Utiliser le commit seul', 'tarchive');
  const mine = { repo: 'acme/etabli', number: 31, title: 'Archive', fact: 'Ready to merge', head: null, updatedAt: null, forYou: false };
  const prs: Reading['prs'] & object = { total: 1, read: 1, readAt: new Date(now).toISOString(), groups: [{ key: 'merge', items: [mine] }], requests: null };
  await open(page, (board: Reading) => {
    board.desktop.missions = [{ ...board.desktop.missions[0], ticket: null, members, decisions: [] }];
    board.prs = prs;
  }, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, { enabled: true, acts: true, study: {
        every: 10, unread: 0, last: { status: 'complete', orders: 3, startedAt: now, endedAt: now, reason: null, model: 'gpt-x', partial: null },
        improvements: [one('i1-1', 'Prévoir les tests aux frontières', 'tproof'), archive],
      } });
    },
  });
  await viewSays(page, 'Usine', '1 pour toi');
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('2 améliorations, 1 pour toi');
  const going = view(page).getByRole('list', { name: 'Améliorations' }).getByRole('listitem');
  await expect(going).toHaveCount(2);
  await expect(going.first()).toContainText(/Prévoir les tests aux frontières.*etabli.*Bash.*1\d s/);
  await expect(going.last().getByRole('link', { name: 'Fusionner #31' })).toBeVisible();
  await expect(view(page)).not.toContainText('Aucun ordre en cours');

  await toProject(page, 'etabli');
  await projectPage(page).getByText('Prévoir les tests aux frontières · en cours sur etabli').click();
  await expect(projectPage(page).getByRole('button', { name: 'Voir son agent' })).toBeVisible();
  await projectPage(page).getByRole('button', { name: 'Usine' }).click();

  /** Its agent is over and its PR is not merged: the owner sees to it. The other one ended with no PR. */
  members[0].state = 'resolved';
  members[1].state = 'resolved';
  archive.learning = { ...learningStudy(now).improvements[0].learning!, workKind: 'thread', stage: 'unknown', pr: 31, canVerify: false };
  await page.clock.runFor(21_000);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('1 amélioration, 1 pour toi');
  await expect(going).toHaveCount(1);
  await expect(going.getByRole('link', { name: 'Ouvrir #31' })).toBeVisible();
  await toProject(page, 'etabli');
  await projectPage(page).getByText(/Utiliser le commit seul ·/).click();
  await expect(decision(page, 'Utiliser le commit seul').getByRole('button', { name: 'Voir son agent' })).toBeVisible();
  await projectPage(page).getByRole('button', { name: 'Usine' }).click();

  /** It is merged: nobody reads the PR of an agent that is over, but it left the list of the open ones. */
  prs.groups = [];
  prs.total = 2;
  await page.clock.runFor(21_000);
  await expect(going, 'the list was not read whole').toHaveCount(1);
  prs.total = prs.read = 0;
  await page.clock.runFor(21_000);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('Rien en cours');
  await expect(view(page).getByRole('list', { name: 'Améliorations' })).toHaveCount(0);
});

test('A view that is no longer there gives way to the orders', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [reading], (peer) => { peer.follows = true; });
  await expect(await writing(page)).toBeVisible();
  chat.factory.projects = [];
  chat.factory.orders = [{ ...reading, movedAt: now }];
  await expect(rows(page)).toHaveText([/Exporter/]);
});

test('The search leads to the orders, and the keys of the conversation stay in it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await factory(page, [reading, merge]);
  await offered(page, ['Usine']);
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox')).toBeFocused();
  await page.keyboard.type('usine');
  await page.keyboard.press('Enter');
  await expect(rows(page).first()).toBeFocused();
  await page.getByRole('main').getByRole('button', { name: 'Voir lesquelles' }).focus();
  await page.keyboard.press('j');
  await expect(rows(page).and(page.locator(':focus'))).toHaveCount(0);
});

const written = '```ordre\nprojet: web\nnom: menu-clavier\n\nOuvrir le menu au clavier\n\nIl ne s’ouvre qu’à la souris.\n```';
const answered = (page: Page, reply: string, orders: FullOrder[], more: (peer: Factory) => void = () => {}) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, { enabled: true, acts: true, orders });
      chat.turns.push(said(reply, now));
      more(chat.factory);
    },
  });
const draft = (page: Page) => page.getByRole('main').getByRole('region', { name: 'Ordre écrit par le Chief : menu-clavier' });

test('An order that the Chief names leads to its step', { tag: '@flow' }, async ({ page }) => {
  await answered(page, 'Un défaut sur `export:checking`, et `connexion` attend ta fusion.', [reading, merge]);
  await page.getByRole('link', { name: 'Ouvrir l’ordre Exporter les factures en CSV, Contrôles' }).click();
  await expect(title(page)).toHaveText('Exporter les factures en CSV');
  await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
  await expect(part(page, 'Contrôles').getByRole('heading', { level: 2 })).toBeFocused();
  await step(page, 'Changement').click();
  await visit(page, 'Aujourd’hui');
  await page.getByRole('link', { name: 'Ouvrir l’ordre Corriger la redirection après la connexion' }).click();
  await expect(title(page)).toHaveText('Corriger la redirection après la connexion');
  await expect(title(page)).toBeFocused();
  // The link leads there once: its owner finds the order as they left it.
  await look(page, 'Exporter');
  await expect(title(page)).toHaveText('Exporter les factures en CSV');
  await expect(part(page, 'Changement').getByRole('heading', { level: 2 })).toBeFocused();
  await expect(step(page, 'Changement')).toHaveAttribute('aria-current', 'true');
});

test('An older order that the Chief names is read on its own', { tag: '@flow' }, async ({ page }) => {
  const old = order('o7k2m9x4qa', 'delivered', now, { title: 'Ranger les factures' });
  await answered(page, 'Voir `o7k2m9x4qa:checking`, puis `o9zzzzzzzz`. Rien pour `overlay`.', [reading, over, old], (peer) => { peer.size = 1; });
  await expect(page.getByRole('link', { name: 'Ouvrir l’ordre overlay' })).toHaveCount(0);
  await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa, Contrôles' }).click();
  await expect(title(page)).toHaveText('Ranger les factures');
  await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
  // One that the daemon does not have says so, and leaves the list as it was.
  await visit(page, 'Aujourd’hui');
  await page.getByRole('link', { name: 'Ouvrir l’ordre o9zzzzzzzz' }).click();
  await expect(sheet(page)).toContainText('L’ordre o9zzzzzzzz n’a pas pu être lu');
  await expect(title(page)).toBeFocused();
  await enter(page);
  await expect(rows(page)).toHaveText([/Exporter/]);
});

test('An order that a link leads to before the list has it brings the list up to date', { tag: '@flow' }, async ({ page }) => {
  const late = held('o7k2m9x4qa', 'Droits des invités', 'building', 8);
  let read = false;
  await answered(page, 'Voir `o7k2m9x4qa`.', [reading, merge, late], (peer) => {
    const { handle } = peer;
    peer.handle = async (asked) => {
      read ||= 'order' in asked && asked.order === late.id;
      const answer = await handle(asked);
      return !read && typeof answer === 'object' && 'open' in answer ? { ...answer, open: answer.open.filter(({ id }) => id !== late.id) } : answer;
    };
  });
  await viewSays(page, 'Usine', '1 pour toi');
  await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' }).click();
  await expect(title(page)).toHaveText('Droits des invités');
  await expect(act(page)).toContainText('Cet ordre attend la commande de Fleet.');
  await viewSays(page, 'Usine', '2 pour toi');
  await see(act(page)).press('Enter');
  await expect(cause(page)).toContainText(`${lost} n’est plus là.`);
  await expect(cause(page).getByRole('heading', { level: 2 })).toBeFocused();
  await expect(rows(page)).toHaveText([/^La commande de Fleet/, /^Corriger la redirection/, /^Exporter/, /^Droits des invités/]);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText(/^3 ordres, 2 pour toi/);
});

test('An order that Fleet’s command holds stays the one being read while the list does not have it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await answered(page, 'Voir `o7k2m9x4qa`.', [held('o7k2m9x4qa', 'Droits des invités', 'building', 8)], (peer) => {
    const { handle } = peer;
    peer.handle = async (asked) => {
      const answer = await handle(asked);
      return typeof answer === 'object' && 'open' in answer ? { ...answer, open: [] } : answer;
    };
  });
  await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' }).click();
  for (const seconds of [21, 21, 0]) {
    await expect(title(page)).toHaveText('Droits des invités');
    await expect(act(page)).toContainText('Cet ordre attend la commande de Fleet.');
    await page.clock.runFor(seconds * 1000);
  }
});

test('An order says what it cost, and each step its own', { tag: '@flow' }, async ({ page }) => {
  const cost = { total: 1_240_000, steps: { planning: 210_000, building: 1_030_000 }, whole: true };
  const { chat } = await start(page, [order('export', 'building', now, { title: 'Exporter les factures', cost })]);
  await enter(page);
  await look(page, 'Exporter');
  await (await other(page, 'Temps et jetons')).click();
  const spent = page.getByRole('dialog', { name: 'Temps et jetons' });
  await expect(spent.getByRole('row')).toHaveText([/^ÉtapeTempsJetons$/, /^Plan.*210\s000$/, /^Code.*\D1\s030\s000$/, /^En tout.*\D1\s240\s000$/]);
  chat.factory.orders = [order('export', 'delivered', now, { title: 'Exporter les factures', cost: { ...cost, whole: false } })];
  await expect(spent.getByRole('row').last()).toHaveText(/^En tout.*au moins 1\s240\s000$/, { timeout: 25_000 });
  await expect(spent.getByRole('row').filter({ hasText: /Contrôles|Relecture|Fusion/ })).toHaveText([/non compté$/, /non compté$/, /non compté$/]);
  await expect(spent).toContainText('« Au moins » : une partie n’a pas pu être comptée.');
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toContainText(/fusionné à/);
});

test('A held work that left the list keeps its ways disabled until it is read again', { tag: '@flow' }, async ({ page }) => {
  const id = 'o7k2m9x4qa';
  const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry o7k2m9x4qa`';
  const work = order(id, 'reviewing', now, { who: 'owner', action: why, hold: why });
  const { chat } = await answered(page, 'Voir `o7k2m9x4qa`.', [work], (peer) => {
    const { handle } = peer;
    peer.handle = async (asked) => {
      const answer = await handle(asked);
      return typeof answer === 'object' && 'open' in answer ? { ...answer, open: [] } : answer;
    };
  });
  const link = page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' });
  await link.click();
  const restart = sheet(page).getByRole('button', { name: 'Relancer la relecture' });
  await expect(restart).toBeEnabled();
  await visit(page, 'Aujourd’hui');
  chat.factory.lost = id;
  await link.click();
  await expect(restart).toBeDisabled();
  await expect(sheet(page).getByRole('button', { name: 'Abandonner…' })).toBeDisabled();
});

test('An older order asked for offline waits for the connection', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const old = order('o7k2m9x4qa', 'delivered', now, { title: 'Ranger les factures' });
  const { state } = await answered(page, 'Voir `o7k2m9x4qa`.', [reading, over, old], (peer) => { peer.size = 1; });
  state.offline = true;
  await page.clock.runFor(61_000);
  await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' }).click();
  await expect(view(page)).toContainText('L’ordre o7k2m9x4qa sera lu au prochain relevé.');
  state.offline = false;
  await page.clock.runFor(61_000);
  await expect(title(page)).toHaveText('Ranger les factures');
});

test('An order that cannot be read is said where no order goes on', { tag: '@flow' }, async ({ page }) => {
  await answered(page, 'Voir `o9zzzzzzzz`.', []);
  await page.getByRole('link', { name: 'Ouvrir l’ordre o9zzzzzzzz' }).click();
  await expect(title(page)).toHaveText('o9zzzzzzzz');
  await expect(sheet(page).getByRole('status').filter({ hasText: 'L’ordre o9zzzzzzzz n’a pas pu être lu' })).toBeVisible();
});

test('The owner speaks of an order or of the step they read, and finds it where they left it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 1100 });
  const { chat } = await answered(page, 'Tout avance.', [reading, merge]);
  await enter(page);
  await look(page, 'Exporter');
  const about = page.getByRole('main').locator('[data-part=composer]').getByText('À propos de');
  await (await other(page, 'En parler à Fleet')).click();
  await expect(about).toHaveText('À propos de Exporter les factures en CSV');
  await inHand(page, 'Exporter').click();
  await step(page, 'Contrôles').click();
  await (await other(page, 'En parler à Fleet')).click();
  const field = page.getByRole('main').locator('[data-part=composer] textarea');
  await expect(field).toBeFocused();
  await expect(about).toHaveText('À propos de Exporter les factures en CSV, Contrôles');
  for (const name of ['Changement', 'Fusion', 'Contrôles']) {
    await inHand(page, 'Exporter').click();
    await step(page, name).click();
    await (await other(page, 'En parler à Fleet')).click();
    await expect(about, 'the first one and the last one too').toHaveText(`À propos de Exporter les factures en CSV, ${name}`);
  }
  await field.fill('Pourquoi si long ?');
  await field.press('Enter');
  await expect.poll(() => chat.turns.at(-1)?.message).toBe('Réf : order:export « Exporter les factures en CSV » (web), Contrôles\n\nPourquoi si long ?');
  await inHand(page, 'Exporter').click();
  await expect(title(page)).toHaveText('Exporter les factures en CSV');
  await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
});

test('The Chief writes an order and only the owner starts it, once', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await answered(page, `Je te propose ceci.\n\n${written}`, []);
  await expect(draft(page)).toContainText('Il ne s’ouvre qu’à la souris.');
  expect(chat.factory.acted).toEqual([]);
  chat.factory.refusal = 'project web has 2 repos: pass --repo';
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(draft(page).getByRole('alert')).toContainText('Ce projet a plusieurs dépôts');
  chat.factory.refusal = undefined;
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(draft(page)).toContainText('Ordre lancé');
  await expect(places(page)).toContainText('Ouvrir le menu au clavier');
  await expect(here(page), 'its owner reads on').toContainText('Aujourd’hui');
  await expect(draft(page).getByRole('button', { name: /^Lancer/ })).toHaveCount(0);
  expect(chat.factory.acted.at(-1)).toEqual({ act: 'start', project: 'web', slug: 'menu-clavier', task: 'Ouvrir le menu au clavier\n\nIl ne s’ouvre qu’à la souris.' });
  await draft(page).getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(title(page)).toHaveText('Ouvrir le menu au clavier');
  // Given up, it can start again from the same reply.
  await (await other(page, 'Abandonner…')).click();
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Mauvaise demande');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect(act(page)).toContainText('Cet ordre est abandonné');
  await visit(page, 'Aujourd’hui');
  await expect(draft(page).getByRole('button', { name: 'Lancer sur web' })).toBeVisible();
});

test('An order whose request starts with a line of signs alone goes by its short name', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await answered(page, written.replace('Ouvrir', '###\nOuvrir'), []);
  const tab = places(page).locator('[data-part=tabs] [data-part=tab-name]');
  const list = holdRequest('orders');
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(tab, 'before the list has it').toHaveText('menu-clavier');
  list.pass();
  await draft(page).getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(title(page)).toHaveText('menu-clavier');
  await expect(sheet(page).getByRole('article', { name: 'menu-clavier' })).toBeVisible();
  await expect(tab).toHaveText('menu-clavier');
  await page.reload();
  await expect(tab, 'the next time that the window opens').toHaveText('menu-clavier');
});

test('An order that the Chief wrote waits in its own card, and is still there when it did not leave', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, holdRequest } = await answered(page, `Je te propose ceci.\n\n${written}`, []);
  const sends = draft(page).getByRole('button', { name: 'Lancer sur web' });
  await expect(sends).toBeVisible();
  await page.clock.pauseAt(now + 60_000);
  const held = holdRequest('order');
  await sends.click();
  await expect(draft(page).getByRole('button', { name: 'Lancement…' })).toBeVisible();
  await page.clock.runFor(4000);
  await expect(draft(page).getByRole('status')).toHaveText(/^4 s ?Fleet écrit ton travail\. Tu peux aller ailleurs/);
  held.release('rejected');
  await expect(draft(page).getByRole('alert')).toHaveText('Pas parti : Fleet l’a refusé. Ta demande reste ici.');
  await expect(draft(page)).toContainText('Il ne s’ouvre qu’à la souris.');
  expect(chat.factory.acted).toEqual([]);
  await sends.click();
  await expect(draft(page)).toContainText('Ordre lancé');
  expect(chat.factory.acted).toHaveLength(1);
});

test('A draft that names something reserved says so before it starts', { tag: '@flow' }, async ({ page }) => {
  await answered(page, written.replace('à la souris.', 'à la souris. Range aussi scripts/menu.sh.'), []);
  await expect(draft(page).getByRole('status')).toContainText('Cette demande nomme scripts.');
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(draft(page)).toContainText('Ordre lancé');
  await expect(draft(page).getByRole('status')).toHaveCount(0);
});

test('A draft that cannot start offers nothing to press', { tag: '@flow' }, async ({ page }) => {
  await answered(page, written, [], (peer) => { peer.projects = ['api']; });
  await expect(draft(page)).toContainText('Le projet web ne prend pas d’ordre.');
  await expect(draft(page).getByRole('button')).toHaveCount(0);
});

test('A draft that an older order delivered leads to it, without a second one', { tag: '@flow' }, async ({ page }) => {
  const old = order('o7k2m9x4qa', 'delivered', now, { title: 'Ouvrir le menu au clavier', slug: 'menu-clavier' });
  const { chat } = await answered(page, written, [over, old], (peer) => { peer.size = 1; });
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(draft(page)).toContainText('Ordre lancé');
  await draft(page).getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(title(page)).toHaveText('Ouvrir le menu au clavier');
  expect(chat.factory.orders).toHaveLength(2);
});

test('A draft names its repo when the project has several', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await answered(page, written.replace('nom:', 'dépôt: /work/site\nnom:'), []);
  await expect(draft(page)).toContainText('web · site · menu-clavier');
  await draft(page).getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(draft(page)).toContainText('Ordre lancé');
  expect(chat.factory.acted.at(-1)).toMatchObject({ act: 'start', project: 'web', repo: '/work/site', slug: 'menu-clavier' });
});

test('A draft that an order already carries leads to it', { tag: '@flow' }, async ({ page }) => {
  await answered(page, written, [order('o1', 'building', now, { title: 'Ouvrir le menu au clavier', slug: 'menu-clavier' })]);
  await expect(draft(page).getByRole('button', { name: 'Voir l’ordre' })).toBeVisible();
  await expect(draft(page).getByRole('button', { name: /^Lancer/ })).toHaveCount(0);
});

const learned = (peer: Factory) => {
  peer.learning = true;
  peer.study = learningStudy(now);
};
function shareCheckout(peer: Factory, ...ids: string[]) {
  for (const id of ids) peer.checkouts.set(id, 'original');
}
const studyPage = (page: Page) => page.getByRole('article', { name: 'Analyse des traces' });
const proposals = (page: Page) => studyPage(page).getByRole('region', { name: 'Propositions' }).locator(':scope > ul > li');
const decision = (page: Page, title: string) => studyPage(page).getByRole('region', { name: 'Déjà décidées' }).locator('details').filter({ hasText: title }).first();

function horizontallyClippedControls(area: Locator) {
  return area.evaluate((area) => {
    const controls = area.querySelectorAll('button, input, select, textarea, table, summary, p, h5, code');
    const outside = [area, ...controls].filter(el => {
      if (!el.getClientRects().length) return false;
      const rect = el.getBoundingClientRect();
      if (rect.left < -1 || rect.right > window.innerWidth + 1) return true;
      for (let box = el.parentElement; box; box = box.parentElement) {
        if (box !== area && getComputedStyle(box).overflowX === 'visible') continue;
        const left = box.getBoundingClientRect().left + box.clientLeft;
        if (rect.left < left - 1 || rect.right > left + box.clientWidth + 1) return true;
      }
      return false;
    });
    return outside.map(el => el.outerHTML.slice(0, 100));
  });
}

async function fitsHorizontally(page: Page) {
  expect(await horizontallyClippedControls(projectPage(page))).toEqual([]);
}

test('Factory learning detects horizontal clipping inside the factory or beyond the viewport', { tag: '@component' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 900 });
  await page.setContent(`<section aria-label="Usine" style="width: 500px">
    <button style="margin-left: 400px">Outside</button>
    <div style="width: 30px; overflow: hidden"><button style="width: 80px">Clipped</button></div>
    <button>Visible</button>
  </section>`);
  expect(await horizontallyClippedControls(view(page))).toEqual([
    expect.stringContaining('<section'), expect.stringContaining('>Outside<'), expect.stringContaining('>Clipped<'),
  ]);
});

test('Factory learning shows the plan pilot before the first order closes', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [reading], (peer) => {
    learned(peer);
    Object.assign(peer.study!, { last: null, unread: 0, improvements: [] });
    Object.assign(peer.study!.diagnostics!, {
      orders: 0, pilot: { orders: 1, planned: 1, failures: 0, unknown: 0, decision: 'monitor' },
    });
  });
  await enter(page);
  await toProject(page);
  const study = studyPage(page);
  await expect(study.getByRole('region', { name: 'Pilote des plans' })).toContainText('Plans (1 sur 1)');
  await expect(study.getByText(/^Mesures sur/)).toHaveCount(0);
  await expect(study.getByRole('table')).toHaveCount(0);
});

test('Factory learning keeps the trace study available when there are no project pages', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], (peer) => {
    peer.projects = [];
    peer.study = { every: 10, unread: 2, last: null, improvements: [] };
  });
  await enter(page);
  await expect(view(page).getByRole('button', { name: /^Projets/ })).toHaveCount(0);
  await expect(studyPage(page).getByRole('button', { name: 'Analyser maintenant' })).toBeVisible();
});

test('Factory learning opens a verified order beyond the first page of history', { tag: '@flow' }, async ({ page }) => {
  const old = order('o7k2m9x4qa', 'delivered', now, { title: 'Ranger les factures' });
  const { chat } = await factory(page, [over, old], (peer) => {
    learned(peer);
    peer.size = 1;
    const item = peer.study!.improvements.at(-1)!;
    item.work = old.id;
    Object.assign(item.learning!, { workKind: 'order', pruned: false });
  });
  await enter(page);
  await toProject(page);
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  const item = decision(page, 'Préserver les cas limites');
  await expect(item.getByRole('button', { name: 'Voir l’ordre' })).toBeVisible();
  await item.getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(title(page)).toHaveText('Ranger les factures');
  expect(chat.factory.calls).toContainEqual(expect.objectContaining({ order: old.id }));
  expect(chat.factory.calls.some(call => 'before' in call && call.before)).toBe(false);
});

test('Factory learning guards a click when a review becomes due', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await factory(page, [], (peer) => {
    learned(peer);
    peer.follows = true;
    peer.study!.improvements.at(-1)!.learning!.stage = 'working';
  });
  await enter(page);
  await toProject(page);
  const review = studyPage(page).getByRole('button', { name: 'Voir le suivi' });
  await expect(review).toHaveCount(0);
  const dismiss = proposals(page).first().getByRole('button', { name: 'Écarter…' });
  await expect(dismiss).toBeVisible();
  await page.clock.pauseAt(now + 60_000);
  chat.factory.study!.improvements.at(-1)!.learning!.stage = 'merged';
  await expect(review).toBeVisible();
  await dismiss.dispatchEvent('click', { detail: 1 });
  const reason = proposals(page).first().getByLabel('Motif de la décision');
  await expect(reason).toHaveCount(0);
  await page.clock.runFor(300);
  await dismiss.dispatchEvent('click', { detail: 1 });
  await expect(reason).toBeVisible();
});

test('Factory learning activates only a confirmed change on its original target once', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  learned(peer);
  const proposal = peer.study!.improvements[0];
  const item = peer.study!.improvements.at(-1)!;
  const progress = item.learning!;
  const activate = (one: Improvement) => peer.act({
    act: 'learn', id: one.id, revision: one.learning!.revision, change: { kind: 'activate' },
  });
  const rejected = (one: Improvement) => {
    const before = structuredClone(one);
    expect(activate(one)).toMatchObject({ order: null, refused: expect.any(String) });
    expect(one).toEqual(before);
  };
  rejected(proposal);
  progress.bound = false;
  rejected(item);
  progress.bound = true;
  for (const stage of ['working', 'abandoned', 'unknown', 'blocked'] as const) {
    progress.stage = stage;
    rejected(item);
  }
  progress.stage = 'unknown';
  progress.canVerify = true;
  peer.confirmedMerges.set(item.work!, 99);
  rejected(item);
  progress.canVerify = false;
  progress.stage = 'merged';
  expect(activate(item)).toMatchObject({ order: item.id, refused: null });
  expect(progress).toMatchObject({ stage: 'observing', activatedAt: now, revision: 2 });
  peer.now += 60_000;
  rejected(item);
  expect(progress.activatedAt).toBe(now);
});

test('Factory learning directs a legacy launch to the owner terminal and keeps dismissal available', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], peer => {
    learned(peer);
    const old = peer.study!.improvements[2];
    delete old.metric;
    delete old.remedy;
    old.learning!.needsConfirmation = true;
  });
  await enter(page);
  await toProject(page);
  const old = proposals(page).last();
  await expect(old).toContainText('fleet order study');
  await expect(old.getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await expect(old.getByRole('button', { name: 'Écarter…' })).toBeEnabled();
  await expect(old.getByRole('button', { name: 'Modifier la demande' })).toHaveCount(0);
});

test('Factory learning keeps an edited brief on refusal, attaches the selected proof and records a dismissal', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const errors: string[] = [];
  page.on('pageerror', e => errors.push(e.message));
  page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
  const { chat } = await factory(page, [], learned);
  await enter(page);
  await toProject(page);
  const study = studyPage(page);
  const first = proposals(page).first();
  await expect(proposals(page)).toHaveCount(3);
  await expect(proposals(page).last().getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await study.getByText(/^Mesures sur/).click();
  await expect(study.getByRole('region', { name: 'Pilote des plans' })).toContainText('causes encore inconnues');
  await expect(study.getByRole('region', { name: 'Récurrences' })).toContainText('web, api');
  await expect(study).toContainText('Questions consignées sur 2 ordres (0)');
  await study.getByText(/^Mesures sur/).click();
  await first.getByText(/^Référence ·/).first().click();
  await first.getByText(/Essai synthétique ·/).click();
  await expect(first).toContainText('2 échecs corrigés');
  await first.getByRole('button', { name: 'Modifier la demande' }).click();
  const draft = first.getByLabel('Demande à l’agent');
  const limit = 'a'.repeat(3999) + '\u{10400}';
  await draft.fill(limit + 'é');
  await expect(draft).toHaveAccessibleDescription(/1 caractère de trop, 4\s000 au plus/);
  await expect(draft).toHaveAttribute('aria-invalid', 'true');
  await expect(first.getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await draft.press('Control+Enter');
  await expect(draft).toHaveValue(limit + 'é');
  await draft.fill(limit);
  await expect(draft).toHaveAccessibleDescription('Encore 0 caractère');
  await expect(draft).not.toHaveAttribute('aria-invalid', 'true');
  await expect(first.getByRole('button', { name: 'Lancer sur web' })).toBeEnabled();
  const message = 'Preserve every case. ' + 'x'.repeat(250);
  await draft.fill(message);
  await first.getByRole('checkbox').check();
  for (const width of [1440, 390]) {
    await page.setViewportSize({ width, height: 900 });
    await fitsHorizontally(page);
  }
  chat.factory.refusal = 'the observations changed, repeat the experiment';
  await draft.press('Control+Enter');
  await expect(first.getByRole('alert')).toContainText('Relance l’essai');
  await expect(draft).toHaveValue(message);
  chat.factory.refusal = undefined;
  await page.clock.pauseAt(now + 60_000);
  await first.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(proposals(page)).toHaveCount(2);
  expect(chat.factory.acted.at(-1)).toEqual({ act: 'learn', id: 'i1-1', revision: 1, change: { kind: 'launch', request: message, includeReport: true } });
  // The next proposal moved under the pointer. A second press cannot dismiss it.
  await first.getByRole('button', { name: /Écarter/ }).click();
  await expect(first.getByLabel('Motif de la décision')).toHaveCount(0);
  await page.clock.runFor(300);
  await first.getByRole('button', { name: /Écarter/ }).click();
  await expect(first.getByRole('button', { name: 'Confirmer le classement' })).toBeDisabled();
  await first.getByLabel('Motif de la décision').selectOption('later');
  await first.getByRole('button', { name: 'Confirmer le classement' }).click();
  await expect(proposals(page)).toHaveCount(1);
  const kept = decision(page, 'Conserver les exemples de saisie');
  await page.clock.runFor(300);
  await kept.locator('summary').first().click();
  await expect(kept).toContainText('À revoir plus tard');
  expect(chat.factory.acted.at(-1)).toEqual({ act: 'learn', id: 'i1-2', revision: 1, change: { kind: 'dismiss', reason: 'later' } });
  expect(errors).toEqual([]);
});

test('Factory learning opens the agent of a thread launch without creating an order', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await factory(page, [], (peer) => {
    learned(peer);
    peer.study!.improvements[0].learning!.route = 'thread';
  });
  await enter(page);
  await toProject(page);
  await proposals(page).first().getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(proposals(page)).toHaveCount(2);
  expect(chat.factory.orders).toHaveLength(0);
  expect(chat.factory.study!.improvements[0].learning).toMatchObject({ workKind: 'thread', stage: 'working' });
  await page.clock.runFor(21_000);
  const kept = decision(page, 'Signaler la suppression d’un test');
  await kept.locator('summary').first().click();
  await expect(kept.getByRole('button', { name: 'Voir son agent' })).toBeVisible();
});

test('Factory learning hides a reused thread from the study details when the board changed projects', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], peer => {
    learned(peer);
    const item = peer.study!.improvements.at(-1)!;
    item.work = 'reused';
    Object.assign(item.learning!, { stage: 'blocked', pruned: false, pr: null });
    peer.threads.push({
      id: item.work, slug: 'other', project: 'api', state: 'working', stage: 'code',
      fact: 'Working', note: null, session: 'other', wake: null, pane: null, activity: null, pr: null,
    });
  });
  await enter(page);
  await toProject(page);
  const kept = decision(page, 'Préserver les cas limites');
  await kept.locator('summary').first().click();
  await expect(kept.getByRole('button', { name: /Voir son agent/ })).toHaveCount(0);
});

test('Factory learning follows the launched order through delivery or abandonment', { tag: '@component' }, async () => {
  for (const phase of ['delivered', 'abandoned'] as const) {
    const peer = factoryPeer(now);
    learned(peer);
    const item = peer.study!.improvements[0];
    const act = (change: LearningChange) => peer.act({ act: 'learn', id: item.id, revision: item.learning!.revision, change });
    const read = async () => ((await peer.handle({})) as OrderPage).study!.improvements[0].learning!;
    expect(act({ kind: 'launch' })).toMatchObject({ refused: null });
    const work = peer.orders[0];
    expect(await read()).toMatchObject({ stage: 'working', pr: null, workKind: 'order' });
    expect(act({ kind: 'activate' })).toMatchObject({ refused: expect.any(String) });

    const closed = { ...work, phase, closedAt: now, pr: pull };
    for (const other of [undefined, { ...closed, project: 'api' }, { ...closed, createdAt: work.createdAt + 1 }]) {
      peer.orders = other ? [other] : [];
      expect(await read()).toMatchObject({ stage: 'unknown', pr: null, canVerify: false });
      expect(act({ kind: 'activate' })).toMatchObject({ refused: expect.any(String) });
    }

    peer.orders = [closed];
    if (phase === 'abandoned') {
      expect(await read()).toMatchObject({ stage: 'abandoned', pr: 7 });
      expect(act({ kind: 'activate' })).toMatchObject({ refused: expect.any(String) });
      continue;
    }
    expect(await read()).toMatchObject({ stage: 'merged', pr: 7 });
    expect(act({ kind: 'activate' })).toMatchObject({ refused: null });
    expect(await read()).toMatchObject({ stage: 'observing', pr: 7 });
    expect(act({ kind: 'verdict', verdict: 'inconclusive', orders: [], finding: 'No later orders.' })).toMatchObject({ refused: null });
    expect(await read()).toMatchObject({ stage: 'evaluated', pr: 7 });
  }
});

test('Factory learning wakes a waiting page when only the launched thread changes', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  learned(peer);
  peer.follows = true;
  const item = peer.study!.improvements[0];
  item.learning!.route = 'thread';
  const act = (change: LearningChange) => peer.act({ act: 'learn', id: item.id, revision: item.learning!.revision, change });
  expect(act({ kind: 'launch' })).toMatchObject({ refused: null });
  const thread = peer.threads[0];
  const read = (after?: string) => peer.handle({ after }) as Promise<OrderPage>;
  const first = await read();
  expect(first.mark).toBeTruthy();
  const next = read(first.mark);
  thread.pr = { number: 7, state: 'OPEN', url: pull.url };
  const opened = await read();
  expect(opened.mark).not.toBe(first.mark);
  expect((await next).study!.improvements[0].learning).toMatchObject({ stage: 'working', pr: 7 });
  thread.pr.url = null;
  const changed = await read();
  expect(changed.mark).not.toBe(opened.mark);
  thread.state = 'blocked';
  const blocked = await read(changed.mark);
  expect(blocked.study!.improvements[0].learning).toMatchObject({ stage: 'blocked', pr: 7 });
  expect(act({ kind: 'activate' })).toMatchObject({ refused: expect.any(String) });
  thread.state = 'resolved';
  const ended = await read(blocked.mark);
  expect(ended.study!.improvements[0].learning).toMatchObject({ stage: 'unknown', canVerify: false });
  thread.pr.url = pull.url;
  const verify = await read(ended.mark);
  expect(verify.study!.improvements[0].learning).toMatchObject({ stage: 'unknown', canVerify: true });
  thread.resolution = 'merged';
  const confirmed = await read(verify.mark);
  expect(confirmed.study!.improvements[0].learning).toMatchObject({ stage: 'merged' });
  thread.resolution = null;
  thread.pr.state = 'MERGED';
  const merged = await read(confirmed.mark);
  expect(merged.study!.improvements[0].learning).toMatchObject({ stage: 'merged', pr: 7 });
  expect(act({ kind: 'activate' })).toMatchObject({ refused: null });
  expect((await read()).study!.improvements[0].learning).toMatchObject({ stage: 'observing', pr: 7 });
});

test('Factory learning starts work on the bound target only, through the proposed route', { tag: '@component' }, () => {
  for (const route of ['order', 'thread', 'fleet', 'etabli', null] as const) {
    const peer = factoryPeer(now);
    learned(peer);
    const item = peer.study!.improvements[0];
    item.target = route === 'fleet' || route === 'etabli' ? route : 'api';
    Object.assign(item.learning!, { route, bound: route != null });
    const answer = peer.act({ act: 'learn', id: item.id, revision: 1, change: { kind: 'launch' } });
    if (route == null) {
      expect(answer).toMatchObject({ order: null, refused: expect.any(String) });
      expect(item.learning).toMatchObject({ stage: 'open', revision: 1 });
      continue;
    }
    const isOrder = route === 'order';
    expect(answer).toMatchObject({ order: item.work, refused: null });
    expect(item.learning).toMatchObject({ workKind: isOrder ? 'order' : 'thread', revision: 2 });
    expect(isOrder ? peer.orders : peer.threads).toMatchObject([{ id: item.work, project: item.target }]);
    expect(isOrder ? peer.threads : peer.orders).toHaveLength(0);
  }
});

test('Factory learning keeps due reviews visible in a read-only factory', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], (peer) => {
    learned(peer);
    peer.acts = false;
  });
  await viewSays(page, 'Usine', '1 pour toi');
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('1 décision pour toi');
  await expect(view(page).getByRole('button', { name: /^Projets/ })).toHaveCount(0);
  const due = view(page).getByRole('region', { name: 'Améliorations à suivre' });
  await expect(due.getByRole('listitem')).toHaveText(['Préserver les cas limites (i0-1)']);
  await expect(due.locator('code')).toHaveText('fleet order study');
  await expect(due.getByRole('button')).toHaveCount(0);
});

test('Factory learning separates admissions on either side of activation in the same millisecond', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  learned(peer);
  const item = peer.study!.improvements.at(-1)!;
  const repo = '/work/web';
  item.evidence[0].id = 'source';
  const witness = (id: string) => order(id, 'delivered', now, { repo, createdAt: now, closedAt: now });
  peer.orders = [witness('before'), witness('source')];
  shareCheckout(peer, 'before', 'source', 'after');
  const act = (change: LearningChange) => peer.act({
    act: 'learn', id: item.id, revision: item.learning!.revision, change,
  });
  expect(act({ kind: 'activate' })).toMatchObject({ refused: null });
  peer.orders.unshift(witness('after'));
  const verdict = (id: string) => act({ kind: 'verdict', verdict: 'helped', finding: 'Fewer failures.', orders: [id] });
  expect(verdict('before')).toMatchObject({ refused: expect.any(String) });
  expect(verdict('after')).toMatchObject({ refused: null });
});

test('Factory learning rejects a missing, early or out-of-scope witness without recording a verdict', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  learned(peer);
  const item = peer.study!.improvements.at(-1)!;
  const progress = item.learning!;
  const active = now - 86400000;
  const repo = '/work/web';
  peer.orders = [
    order('source', 'delivered', now, { repo }),
    order('discovery', 'delivered', now, { repo }),
    order('early', 'delivered', now, { repo, createdAt: active }),
    order('live', 'building', now, { repo }),
    order('project', 'delivered', now, { repo, project: 'api' }),
    order('other', 'delivered', now, { repo: '/work/other' }),
    order(item.work!, 'delivered', now, { repo }),
    order('valid', 'delivered', now, { repo }),
  ];
  item.evidence[0].id = 'source';
  peer.studyOrders.set(item.study!, new Set(['source', 'discovery']));
  shareCheckout(peer, 'source', 'discovery', 'early', 'live', 'project', item.work!, 'valid');
  peer.checkouts.set('other', 'different');
  const verdict = (orders: string[]) => peer.act({
    act: 'learn', id: item.id, revision: 1, change: { kind: 'verdict', verdict: 'harmed', finding: 'A regression.', orders },
  });
  expect(verdict(['valid'])).toMatchObject({ refused: expect.any(String) });
  Object.assign(progress, { activatedAt: active, stage: 'observing' });
  for (const id of ['missing', 'early', 'live', 'project', 'other', item.work!, 'valid', 'discovery', 'source']) {
    expect(verdict(['valid', id])).toMatchObject({ refused: expect.any(String) });
    expect(progress).toMatchObject({ revision: 1, verdict: null, stage: 'observing' });
  }
  expect(verdict(['valid'])).toMatchObject({ refused: null });
  expect(progress.revision).toBe(2);
});

test('Factory learning refuses a verdict when the same path has no checkout identity', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  learned(peer);
  const item = peer.study!.improvements.at(-1)!;
  item.evidence[0].id = 'source';
  Object.assign(item.learning!, { activatedAt: now - 86400000, stage: 'observing' });
  const repo = '/work/web';
  peer.orders = [order('later', 'delivered', now, { repo }), order('source', 'delivered', now - 86400000, { repo })];
  const cite = () => peer.act({
    act: 'learn', id: item.id, revision: 1, change: { kind: 'verdict', verdict: 'helped', finding: 'Fewer failures.', orders: ['later'] },
  });
  expect(cite()).toMatchObject({ refused: expect.any(String) });
  peer.checkouts.set('source', 'original');
  expect(cite()).toMatchObject({ refused: expect.any(String) });
  expect(item.learning!.revision).toBe(1);
});

test('Factory learning can cite a checkout alias but refuses a different checkout at the old name', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  learned(peer);
  const item = peer.study!.improvements.at(-1)!;
  item.evidence[0].id = 'source';
  Object.assign(item.learning!, { activatedAt: now - 86400000, stage: 'observing' });
  peer.orders = [
    order('new', 'delivered', now, { repo: '/work/web' }),
    order('alias', 'delivered', now, { repo: '/link/web' }),
    order('source', 'delivered', now - 86400000, { repo: '/work/web' }),
  ];
  peer.checkouts.set('source', 'original').set('alias', 'original').set('new', 'replacement');
  const cite = (id: string) => peer.act({
    act: 'learn', id: item.id, revision: 1, change: { kind: 'verdict', verdict: 'helped', finding: 'Fewer failures.', orders: [id] },
  });
  expect(cite('new')).toMatchObject({ refused: expect.any(String) });
  expect(cite('alias')).toMatchObject({ refused: null });
});

test('Factory learning keeps a migrated launch inactive until its checkout is confirmed in the terminal', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], peer => {
    learned(peer);
    Object.assign(peer.study!.improvements.at(-1)!.learning!, { bound: false, needsConfirmation: true, route: null });
  });
  await enter(page);
  await toProject(page);
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  const item = decision(page, 'Préserver les cas limites');
  await expect(item).toContainText('fusionnée, dépôt à confirmer');
  await expect(item).toContainText('fleet order study');
  await expect(item).toContainText('Le travail ne sera pas relancé');
  await expect(item.getByRole('button', { name: 'Confirmer la mise en service' })).toBeDisabled();
});

test('Factory learning keeps activation separate from confirmation of a migrated checkout', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], peer => {
    learned(peer);
    peer.study!.improvements.at(-1)!.learning!.route = null;
  });
  await enter(page);
  await toProject(page);
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  const item = decision(page, 'Préserver les cas limites');
  await expect(item).toContainText('Dépôt confirmé dans le terminal');
  await expect(item.getByRole('button', { name: 'Confirmer la mise en service' })).toBeEnabled();
});

for (const scanned of [0, 2]) test(`Factory learning shows the observed model and question coverage with ${scanned} orders scanned after activation`, { tag: '@flow' }, async ({ page }) => {
  await factory(page, [], peer => {
    learned(peer);
    const run = peer.study!.last!;
    delete run.requestedModel;
    delete run.effort;
    run.effectiveModel = 'observed-model';
    const progress = peer.study!.improvements.at(-1)!.learning!;
    progress.activatedAt = now;
    progress.stage = 'observing';
    progress.comparison!.after = {
      ...observed, orders: 0, scanned, unknown: scanned, ids: [], available: [], reviews: 0, submissions: 0,
      retries: 0, contested: 0, unruled: 0, recurring: [], causes: {}, outcomes: {},
      elapsed: { known: 0, ms: 0 }, cost: { whole: 0, missing: 0, partial: 0, tokens: 0 },
      metrics: { attention: { eligible: 0, affected: 0, unknown: scanned } },
    };
  });
  await enter(page);
  await toProject(page);
  await expect(studyPage(page)).toContainText('Exécuté par observed-model.');
  await expect(studyPage(page)).not.toContainText('Modèle demandé ·');
  const item = decision(page, 'Préserver les cas limites');
  await item.locator('summary').first().click();
  await item.getByText(/^Après activation/).click();
  const after = item.getByText(`Après · ${scanned} examinés, ${scanned} sans mesure.`).locator('..');
  await expect(after).toContainText(scanned ? 'Nombre de questions inconnu' : 'Questions consignées sur 0 ordre (0)');
});

test('Factory learning follows activation and lets the owner correct an evidenced verdict', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const repo = '/work/web';
  const source = order('o-menu', 'delivered', now - 86400000, { repo, slug: 'menu' });
  const { chat } = await factory(page, [source], peer => {
    learned(peer);
    peer.study!.improvements.at(-1)!.evidence[0].id = source.id;
  });
  await viewSays(page, 'Usine', '1 pour toi');
  await enter(page);
  await expect(view(page).getByRole('heading', { level: 1 })).toHaveText('1 décision pour toi');
  const study = view(page).getByRole('button', { name: 'Projets 3 propositions et 1 décision', exact: true });
  await expect(study).toBeVisible();
  await expect(study).toContainText('4');
  await toProject(page);
  const item = decision(page, 'Préserver les cas limites');
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  await expect(item.locator('summary').first()).toBeFocused();
  await expect(item).toContainText('Agent archivé');
  await expect(item).not.toContainText('Vérifie que le travail a bien été fait dans ce dépôt');
  await item.getByRole('button', { name: 'Confirmer la mise en service' }).click();
  await expect(item.getByRole('button', { name: 'Dresser le bilan' })).toBeVisible();
  const progress = chat.factory.study!.improvements.at(-1)!.learning!;
  const same = { distinct: 1, unknown: 0 };
  const provenance = { rules: same, recipe: same, model: { distinct: 2, unknown: 0 }, effort: { distinct: 1, unknown: 1 } };
  progress.comparison!.after = { ...observed, scanned: 40, unknown: 38, provenance };
  progress.comparison!.provenance = { ...provenance, rules: { distinct: 2, unknown: 0 } };
  chat.factory.now += 4 * 3600000;
  await page.clock.setSystemTime(new Date(chat.factory.now));
  const witnesses = [
    order('o7', 'delivered', chat.factory.now, { repo, slug: 'ouvrir-le-menu' }),
    order('o8', 'delivered', chat.factory.now, { repo, slug: 'recalculer' }),
  ];
  chat.factory.orders.unshift(...witnesses);
  shareCheckout(chat.factory, source.id, ...witnesses.map(row => row.id));
  progress.witnesses = Object.fromEntries(witnesses.map(({ id, project, slug }) => [id, { project, slug }]));
  await page.clock.runFor(21000);
  await expect(item).toContainText('38 ordres sans mesure');
  await expect(proposals(page).first()).not.toContainText('Après activation');
  await item.getByText(/^Après activation/).click();
  await expect(item).toContainText('0 sur 2');
  await expect(item).toContainText('Réglages différents parmi les ordres comparés · règles, modèle demandé');
  await expect(item).toContainText('effort demandé (1 valeur, 1 ordre sans indication)');
  await expect(item).toContainText('Nombre de questions inconnu');
  await page.setViewportSize({ width: 390, height: 844 });
  await item.getByRole('button', { name: 'Dresser le bilan' }).press('Enter');
  await item.getByLabel('Effet constaté').selectOption('harmed');
  await item.getByLabel('Ton constat').fill('La règle a ralenti la revue.');
  const save = item.getByRole('button', { name: 'Enregistrer le bilan' });
  await expect(save).toBeDisabled();
  const witness = item.getByRole('button', { name: /ouvrir-le-menu.*web/ });
  await witness.click();
  await expect(witness).toHaveAttribute('aria-pressed', 'true');
  const note = item.getByLabel('Ton constat');
  await note.fill('a'.repeat(2002));
  await expect(note).toHaveAccessibleDescription(/2 caractères de trop, 2\s000 au plus/);
  await expect(note).toHaveAttribute('aria-invalid', 'true');
  await expect(save).toBeDisabled();
  await note.fill(' ' + 'é'.repeat(2000) + ' ');
  await expect(note).toHaveAccessibleDescription('Encore 0 caractère');
  await expect(save).toBeEnabled();
  await note.fill('La règle a ralenti la revue.');
  await expect(note).not.toHaveAttribute('aria-describedby');
  await fitsHorizontally(page);
  await note.press('Control+Enter');
  await expect(item.getByText(/Examine un retour en arrière/)).toBeVisible();
  await expect(item).toContainText('Ordres témoins · ouvrir-le-menu (web)');
  await expect(item).toContainText('Effet négatif · noté');
  expect(chat.factory.acted.at(-1)).toMatchObject({ change: { orders: ['o7'] } });
  await page.clock.runFor(300);
  await item.getByRole('button', { name: 'Revoir le bilan' }).click();
  await expect(item.getByLabel('Ton constat')).toHaveValue('La règle a ralenti la revue.');
  await item.getByLabel('Effet constaté').selectOption('inconclusive');
  await item.getByLabel('Identifiants des ordres témoins').fill('');
  await item.getByLabel('Ton constat').fill('Un autre changement a modifié la durée.');
  await save.click();
  await expect(item.getByText(/Examine un retour en arrière/)).toHaveCount(0);
  expect(chat.factory.acted.at(-1)).toMatchObject({ act: 'learn', revision: 3, change: { kind: 'verdict', verdict: 'inconclusive', orders: [] } });
});

test('Factory learning disables stale and offline actions without losing the text', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, state } = await factory(page, [], learned);
  await enter(page);
  await toProject(page);
  const first = proposals(page).first();
  await first.getByRole('button', { name: 'Modifier la demande' }).click();
  await first.getByLabel('Demande à l’agent').fill('Conserver la saisie');
  chat.factory.study!.improvements[0].learning!.revision++;
  await page.clock.runFor(21000);
  await expect(first.getByRole('alert')).toContainText('Ce suivi a changé');
  await expect(first.getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await expect(first.getByLabel('Demande à l’agent')).toHaveValue('Conserver la saisie');
  await first.getByRole('button', { name: 'Annuler' }).click();
  state.offline = true;
  await page.clock.runFor(61000);
  await expect(first.getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await expect(first.getByRole('button', { name: /Écarter/ })).toBeDisabled();
  expect(chat.factory.acted).toEqual([]);
});

test('Factory learning opens traces from an older reader without harness or model labels', { tag: '@flow' }, async ({ page }) => {
  const traces = { complete: true, traces: 1, repeatedCalls: 2, repeatedReads: 1, failedCalls: 0 };
  const old = order('o1', 'delivered', now, { learning: { ...outcome, traces } });
  await factory(page, [old], peer => { peer.learning = true; });
  await enter(page);
  await show(page, /^Terminés/);
  await rows(page).click();
  const review = sheet(page).getByRole('region', { name: 'Après la livraison' });
  await review.getByText('Traces complètes', { exact: true }).click();
  await expect(review).toContainText('Modèles demandés · inconnus');
  await expect(review).toContainText('Modèles observés · inconnus');
  await expect(review).toContainText('Lectures répétées · 1');
});

test('Factory learning reads and records a first assessment without a seeded result', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  const delivered = order('new', 'delivered', now);
  const abandoned = order('old', 'abandoned', now);
  const active = order('active', 'building', now);
  peer.orders = [active, delivered, abandoned];
  const read = (row: FullOrder) => peer.handle({ order: row.id });
  expect(await read(delivered)).toEqual({ version: 1, at: new Date(now).toISOString(), order: delivered });
  peer.learning = true;
  expect(await read(active)).toEqual({ version: 1, at: new Date(now).toISOString(), order: active });
  const blank = {
    revision: 0, cause: 'unknown', source: null, at: null, pr: null, suggestions: [], traces: null, restart: null, restartSource: null,
  };
  expect(await read(delivered)).toMatchObject({ order: { learning: { ...blank, outcome: 'unknown' } } });
  expect(await read(abandoned)).toMatchObject({ order: { learning: { ...blank, outcome: 'abandoned' } } });
  const save = (id: string, revision: number) => peer.act({
    act: 'learn', id, revision, change: { kind: 'outcome', outcome: 'clear', cause: 'unknown' },
  });
  expect(save(active.id, 0)).toMatchObject({ order: null, refused: expect.any(String) });
  expect(save(delivered.id, 1)).toMatchObject({ order: null, refused: expect.any(String) });
  for (const change of [
    { outcome: 'clear', cause: 'plan' }, { outcome: 'unknown', cause: 'unknown', pr: 17 },
    { outcome: 'corrected', cause: 'base', pr: 0 }, { outcome: 'corrected', cause: 'base', pr: 2147483648 },
  ] as const) {
    expect(peer.act({
      act: 'learn', id: delivered.id, revision: 0, change: { kind: 'outcome', ...change },
    })).toMatchObject({ order: null, refused: expect.any(String) });
    expect(delivered.learning).toBeUndefined();
  }
  expect(save(delivered.id, 0)).toMatchObject({ order: delivered.id, refused: null });
  expect(await read(delivered)).toMatchObject({ order: { learning: { revision: 1, outcome: 'clear', source: 'owner', at: now } } });
  expect(save(delivered.id, 0)).toMatchObject({ order: null, refused: expect.any(String) });
  const direct = order('direct', 'abandoned', now);
  peer.orders.push(direct);
  expect(peer.act({
    act: 'learn', id: direct.id, revision: 0, change: { kind: 'outcome', outcome: 'unknown', cause: 'plan' },
  })).toMatchObject({ order: direct.id, refused: null });
  expect(direct.learning).toMatchObject({ revision: 1, outcome: 'abandoned', cause: 'plan' });
});

test('Factory learning waits for a new reading before editing the outcome of an order that left the list', { tag: '@flow' }, async ({ page }) => {
  const prior = order('o1', 'delivered', now, { pr: pull, learning: outcome });
  const { chat } = await factory(page, [prior], (peer) => {
    peer.learning = true;
    peer.size = 1;
    peer.follows = true;
  });
  await enter(page);
  await show(page, /^Terminés/);
  await rows(page).click();
  const note = sheet(page).getByRole('button', { name: 'Noter le résultat' });
  await expect(note).toBeEnabled();
  chat.factory.slow = prior.id;
  chat.factory.orders.unshift(order('o2', 'delivered', now));
  await expect(note).toBeDisabled();
  chat.factory.slow = undefined;
  await expect(note).toBeEnabled();
});

test('Factory learning records an incident, its cause and a later PR without inferring an outcome', { tag: '@flow' }, async ({ page }) => {
  const prior = order('o1', 'delivered', now, { pr: pull, learning: outcome });
  const { chat } = await factory(page, [prior], (peer) => { peer.learning = true; });
  await enter(page);
  await show(page, /^Terminés/);
  await rows(page).click();
  const review = sheet(page).getByRole('region', { name: 'Après la livraison' });
  await expect(review).toContainText('Effet inconnu');
  await review.getByRole('button', { name: 'Noter le résultat' }).click();
  await review.getByLabel('Résultat observé').selectOption('escaped');
  await review.getByLabel('Cause principale').selectOption('plan');
  await expect(review.getByLabel('PR de suivi')).toHaveValue('');
  await review.getByRole('button', { name: '#15' }).click();
  chat.factory.refusal = 'the assessment changed, read it again before deciding';
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review.getByRole('alert')).toContainText('Le suivi a changé');
  await expect(review.getByLabel('PR de suivi')).toHaveValue('15');
  chat.factory.refusal = undefined;
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review.getByRole('button', { name: 'Corriger le résultat' })).toBeVisible();
  expect(chat.factory.acted.at(-1)).toEqual({ act: 'learn', id: 'o1', revision: 0, change: { kind: 'outcome', outcome: 'escaped', cause: 'plan', pr: 15 } });
  await review.getByRole('button', { name: 'Corriger le résultat' }).click();
  await review.getByLabel('Résultat observé').selectOption('clear');
  await expect(review.getByLabel('PR de suivi')).toHaveCount(0);
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review).toContainText('Aucun incident constaté');
  expect(chat.factory.acted.at(-1)).toEqual({ act: 'learn', id: 'o1', revision: 1, change: { kind: 'outcome', outcome: 'clear', cause: 'unknown' } });
});

test('Factory learning reads the order after a lost reply and never sends the outcome twice', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const prior = order('o1', 'delivered', now, { pr: pull, learning: outcome });
  const { chat, holdRequest } = await factory(page, [prior], (peer) => { peer.learning = true; });
  await enter(page);
  await show(page, /^Terminés/);
  await rows(page).click();
  const review = sheet(page).getByRole('region', { name: 'Après la livraison' });
  await review.getByRole('button', { name: 'Noter le résultat' }).click();
  await review.getByLabel('Résultat observé').selectOption('clear');
  await page.clock.pauseAt(now + 60_000);
  const held = holdRequest('order');
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect.poll(held.calls).toBe(1);
  // The write reached Fleet, but neither the reply nor the first read got back.
  chat.factory.act({ act: 'learn', id: 'o1', revision: 0, change: { kind: 'outcome', outcome: 'clear', cause: 'unknown' } });
  chat.factory.lost = 'o1';
  held.release('offline');
  const check = review.getByRole('button', { name: 'Vérifier l’envoi' });
  await expect.poll(async () => { await page.clock.runFor(1000); return check.isVisible(); }).toBe(true);
  await expect(review.getByLabel('Résultat observé')).toBeDisabled();
  chat.factory.lost = undefined;
  await page.clock.runFor(300);
  await check.click();
  await expect(review.getByRole('button', { name: 'Corriger le résultat' })).toBeVisible();
  await expect(review).toContainText('Aucun incident constaté');
  expect(chat.factory.acted).toHaveLength(1);
});

test('Factory learning rejects restarts that do not follow the abandoned order in the same repository', { tag: '@component' }, () => {
  const peer = factoryPeer(now);
  const repo = '/work/web';
  const old = order('o1', 'abandoned', now - 86400000, { repo, learning: { ...outcome, outcome: 'abandoned' } });
  peer.learning = true;
  peer.orders = [
    order('later', 'building', now, { repo, createdAt: old.closedAt! }),
    order('other', 'building', now, { repo: '/work/other' }),
    order('project', 'building', now, { repo, project: 'api' }),
    old,
    order('early', 'building', now, { repo, createdAt: old.closedAt! }),
    order('before-clock-change', 'building', now, { repo, createdAt: old.closedAt! + 1 }),
  ];
  shareCheckout(peer, old.id, 'later', 'project', 'early', 'before-clock-change', 'after-clock-change');
  peer.checkouts.set('other', 'different');
  for (const restart of ['missing', 'early', 'before-clock-change', 'other', 'project']) {
    const reply = peer.act({ act: 'learn', id: old.id, revision: 0, change: { kind: 'outcome', cause: 'base', outcome: 'unknown', restart } });
    expect(reply).toMatchObject({ refused: expect.any(String) });
    expect(old.learning).toMatchObject({ revision: 0, restart: null });
  }
  const linked = peer.act({ act: 'learn', id: old.id, revision: 0, change: { kind: 'outcome', cause: 'base', outcome: 'unknown', restart: 'later' } });
  expect(linked).toMatchObject({ refused: null });
  expect(old.learning).toMatchObject({ restart: 'later', restartSource: 'owner' });
  peer.atAbandonment.set(old.id, new Set([old.id, 'early', 'before-clock-change']));
  peer.orders.unshift(order('after-clock-change', 'planning', now, { repo, createdAt: old.closedAt! - 1 }));
  const corrected = peer.act({ act: 'learn', id: old.id, revision: 1, change: { kind: 'outcome', cause: 'base', outcome: 'unknown', restart: 'after-clock-change' } });
  expect(corrected).toMatchObject({ refused: null });
  expect(old.learning).toMatchObject({ restart: 'after-clock-change', restartSource: 'owner' });
});

test('Factory learning refuses a restart when the same path has no checkout identity', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  peer.learning = true;
  const repo = '/work/web';
  peer.orders = [order('later', 'planning', now, { repo }), order('old', 'abandoned', now - 86400000, { repo })];
  peer.requestKeys.set('old', 'same').set('later', 'same');
  expect(await peer.handle({ order: 'old' })).toMatchObject({ order: { learning: { restart: null } } });
  expect(peer.act({ act: 'learn', id: 'old', revision: 0, change: {
    kind: 'outcome', cause: 'base', outcome: 'unknown', restart: 'later',
  } })).toMatchObject({ refused: expect.any(String) });
});

test('Factory learning excludes work already in flight at abandonment, even in the same millisecond', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  peer.learning = true;
  const repo = '/work/web';
  const first = order('o1', 'building', now, { repo });
  const inflight = order('o2', 'building', now, { repo, createdAt: now });
  peer.orders = [inflight, first];
  shareCheckout(peer, 'o1', 'o2', 'o3');
  for (const id of ['o1', 'o2', 'o3']) peer.requestKeys.set(id, 'same request');
  const read = () => peer.handle({ order: first.id });
  const link = (restart: string) => peer.act({
    act: 'learn', id: first.id, revision: 0, change: { kind: 'outcome', cause: 'base', outcome: 'unknown', restart },
  });
  expect(peer.act({ act: 'abandon', id: first.id, reason: 'Retry' })).toMatchObject({ refused: null });
  expect(await read()).toMatchObject({ order: { learning: { restart: null, restartSource: null } } });
  expect(link('o2')).toMatchObject({ refused: expect.any(String) });
  peer.orders.unshift(order('o3', 'building', now, { repo, createdAt: now }));
  expect(await read()).toMatchObject({ order: { learning: { restart: 'o3', restartSource: 'request' } } });
  expect(link('o3')).toMatchObject({ refused: null });
});

test('Factory learning uses closure time for a legacy abandonment without an event boundary', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  peer.learning = true;
  const first = order('o1', 'abandoned', now);
  peer.orders = [order('o2', 'planning', now, { createdAt: first.closedAt! - 1 }), first];
  shareCheckout(peer, 'o1', 'o2');
  peer.requestKeys.set('o1', 'same request').set('o2', 'same request');
  expect(await peer.handle({ order: 'o1' })).toMatchObject({ order: { learning: { restart: null } } });
  expect(peer.act({ act: 'learn', id: 'o1', revision: 0, change: {
    kind: 'outcome', cause: 'base', outcome: 'unknown', restart: 'o2',
  } })).toMatchObject({ refused: expect.any(String) });
});

test('Factory learning compares the full request and expectations when an order starts again', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  peer.learning = true;
  const request = { act: 'start' as const, project: 'api', repo: '/work/api', slug: 'menu', task: 'Menu\nOpen it', expected: 'Opens', mustNotChange: 'Toolbar' };
  const read = () => peer.handle({ order: 'menu' });
  const abandon = () => peer.act({ act: 'abandon', id: peer.orders[0].id, reason: 'Retry' });
  const start = (input: typeof request) => {
    const result = peer.act(input);
    if (typeof result === 'string' || result.order == null) throw new Error('Expected the peer to admit an order');
    shareCheckout(peer, result.order);
    return result;
  };
  expect(start(request)).toMatchObject({ order: 'menu' });
  abandon();
  for (const change of [{ task: 'Menu\nClose it' }, { expected: 'Closes' }, { mustNotChange: 'Sidebar' }, { slug: 'menu-again' }, { repo: '/work/api-alias' }]) {
    start({ ...request, ...change });
    expect(await read()).toMatchObject({ order: { learning: { restart: null } } });
    abandon();
  }
  start(request);
  expect(peer.orders[0].id).not.toBe('menu');
  expect(await read()).toMatchObject({ order: { learning: { restart: peer.orders[0].id, restartSource: 'request' } } });
});

test('Factory learning recovers the first exact restart after reloading and clearing an owner override', { tag: '@component' }, async () => {
  const peer = factoryPeer(now);
  peer.learning = true;
  const repo = '/work/web';
  const old = order('o1', 'abandoned', now, { repo, learning: { ...outcome, revision: 1, outcome: 'abandoned', restart: 'o3', restartSource: 'owner' } });
  peer.orders = [
    order('o4', 'building', now, { repo }),
    order('o3', 'planning', now, { repo }),
    order('o2', 'building', now, { repo, createdAt: old.closedAt! - 1 }),
    order('other', 'building', now, { repo: '/work/other' }),
    order('different', 'building', now, { repo }),
    old,
    order('earlier', 'building', now, { repo }),
  ];
  peer.requestKeys = new Map(peer.orders.map(row => [row.id, ['different', 'o3'].includes(row.id) ? 'changed expectations' : 'same request']));
  shareCheckout(peer, old.id, 'o2', 'o3', 'o4', 'different', 'earlier');
  peer.checkouts.set('other', 'different');
  peer.atAbandonment.set(old.id, new Set([old.id, 'earlier']));
  const read = () => peer.handle({ order: old.id });
  expect(await read()).toMatchObject({ order: { learning: { restart: 'o3', restartSource: 'owner' } } });
  expect(peer.act({ act: 'learn', id: old.id, revision: 1, change: { kind: 'outcome', cause: 'base', outcome: 'unknown' } }))
    .toMatchObject({ refused: null });
  expect(await read()).toMatchObject({ order: { learning: { revision: 2, restart: 'o2', restartSource: 'request' } } });
});

test('Factory learning separates a restart from a delivered change and leaves automatic matches tentative', { tag: '@flow' }, async ({ page }) => {
  const repo = '/work/web';
  const old = order('o1', 'abandoned', now - 86400000, { repo, learning: { ...outcome, outcome: 'abandoned' } });
  const possible = order('o2', 'building', now, { repo });
  const confirmed = order('o3', 'planning', now, { repo });
  const { chat } = await factory(page, [confirmed, possible, old], peer => {
    peer.learning = true;
    shareCheckout(peer, confirmed.id, possible.id, old.id);
    peer.requestKeys.set(old.id, 'same request').set(possible.id, 'same request');
  });
  await enter(page);
  await show(page, /^Terminés/);
  await rows(page).click();
  const review = sheet(page).getByRole('region', { name: 'Après l’abandon' });
  await expect(review).toContainText('Reprise possible');
  await review.getByRole('button', { name: 'Noter le résultat' }).click();
  await expect(review.getByLabel('Résultat observé')).toHaveCount(0);
  await expect(review.getByLabel('Ordre de reprise')).toHaveValue('');
  await review.getByLabel('Cause principale').selectOption('base');
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review.getByRole('button', { name: 'Corriger le résultat' })).toBeVisible();
  await expect(review).toContainText('Reprise possible, même demande · o2');
  await review.getByRole('button', { name: 'Corriger le résultat' }).click();
  await review.getByLabel('Ordre de reprise').fill('o3');
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review).toContainText('Reprise confirmée');
  expect(chat.factory.acted.at(-1)).toMatchObject({ change: { kind: 'outcome', outcome: 'unknown', cause: 'base', restart: 'o3' } });
  await review.getByRole('button', { name: 'Corriger le résultat' }).click();
  await review.getByLabel('Ordre de reprise').fill('');
  await review.getByRole('button', { name: 'Enregistrer le résultat' }).click();
  await expect(review).toContainText('Reprise possible, même demande · o2');
});

test('Factory learning keeps blocked work visible and retiring a rule goes through the normal diff', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [merge], peer => {
    peer.learning = true;
    const label = 'Keep the regression example.';
    peer.lines.web = { revision: 'r1', workflow: { ...plain, guidance: [label] } };
    peer.health = {
      capacity: { guidance: { used: 1, max: 1 } }, limit: 50, sample: 10,
      rules: [{ label, field: 'guidance', exposures: 10, since: now - 7 * 86400000, lastUsed: now - 1000, eligible: 10, recurrences: 0, lastHit: null, suggestion: 'retire' }],
      blocked: [{
        id: 'check:lint', kind: 'check', value: 'lint', of: 10, orders: ['export', 'menu'],
        add: { guidance: 'Lancer lint avant la remise.', wakes: null, step: null, threatAlways: false },
      }],
    };
  });
  await edit(page);
  const line = editor(page);
  const blocked = line.getByRole('region', { name: 'Propositions en attente de place' });
  await expect(blocked).toContainText('Lancer lint avant la remise.');
  await line.getByText(/^Suivi des règles/).click();
  await expect(line).toContainText('0 sur 10');
  await line.getByRole('button', { name: 'Retirer du brouillon' }).click();
  await expect(line.getByLabel('Consignes pour l’agent')).toHaveValue('');
  const dismiss = blocked.getByRole('button', { name: 'Écarter' });
  const held = holdRequest('line');
  await dismiss.click();
  await expect.poll(held.waiting).toBe(true);
  await expect(blocked.locator('button[data-waiting]')).toBeDisabled();
  const refused = chat.factory.line({ project: 'web' });
  if (typeof refused === 'string') throw new Error('Expected the project line');
  held.release({ ...refused, refused: 'order workflow refused: this proposal cannot be dismissed' });
  await expect(blocked.getByRole('alert')).toContainText('this proposal cannot be dismissed');
  await dismiss.click();
  await expect(line.getByRole('status')).toContainText('Proposition écartée');
  expect(chat.factory.lines.web.workflow.dismissed).toEqual(['check:lint']);
  expect(chat.factory.lines.web.workflow.guidance).toEqual(['Keep the regression example.']);
  await expect(line.getByLabel('Consignes pour l’agent')).toHaveValue('');
  await line.getByRole('button', { name: /Revoir le changement/ }).click();
  await expect(line.getByLabel('Changements')).toContainText('Keep the regression example.');
  expect(chat.factory.lines.web.revision).toBe('r2');
  await line.getByRole('button', { name: 'Enregistrer' }).click();
  await expect(line.getByRole('status')).toContainText('Enregistré');
  expect(chat.factory.lines.web.workflow.guidance).toEqual([]);
});

test('Factory learning requests owner confirmation to check a stale pull request and keeps a refusal visible', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [], (peer) => {
    learned(peer);
    Object.assign(peer.study!.improvements.at(-1)!.learning!, { stage: 'unknown', canVerify: true });
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await enter(page);
  await toProject(page);
  const item = decision(page, 'Préserver les cas limites');
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  const confirm = item.getByRole('button', { name: 'Vérifier la fusion et confirmer la mise en service' });
  await expect(confirm).toBeVisible();
  expect(chat.factory.acted).toHaveLength(0);
  await fitsHorizontally(page);
  await confirm.click();
  await expect(item).toContainText('Fusion de la PR initiale non confirmée');
  await expect(item.getByRole('button', { name: 'Dresser le bilan' })).toHaveCount(0);
  chat.factory.confirmedMerges.set('t1', 26);
  await confirm.click();
  await expect(item.getByRole('button', { name: 'Dresser le bilan' })).toBeVisible();
  expect(chat.factory.acted.at(-1)).toMatchObject({ act: 'learn', revision: 1, change: { kind: 'activate' } });
});

test('Factory learning offers an inconclusive verdict after a month without measurable work', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await pocket(page);
  await factory(page, [], (peer) => {
    learned(peer);
    Object.assign(peer.study!.improvements.at(-1)!.learning!, { stage: 'observing', activatedAt: now - 31 * 86400000 });
  });
  await enter(page);
  await toProject(page);
  await studyPage(page).getByRole('button', { name: 'Voir le suivi' }).click();
  const item = decision(page, 'Préserver les cas limites');
  await expect(item).toContainText('Tu peux choisir « Résultat incertain »');
  await item.getByRole('button', { name: 'Dresser le bilan' }).click();
  const ids = item.getByLabel('Identifiants des ordres témoins');
  await expect(ids).toHaveAttribute('autocapitalize', 'none');
  await expect(ids).toHaveAttribute('autocorrect', 'off');
  await expect(ids).toHaveAttribute('autocomplete', 'off');
  await expect(ids).toHaveAttribute('spellcheck', 'false');
  await expect(item.getByLabel('Ton constat')).not.toHaveAttribute('autocorrect', 'off');
  await item.getByLabel('Effet constaté').selectOption('inconclusive');
  await item.getByLabel('Ton constat').fill('Pas encore assez de commandes comparables.');
  const save = item.getByRole('button', { name: 'Enregistrer le bilan' });
  for (const invalid of ['bad_id', 'bad.id', 'Bad-id', 'o-1, o-1']) {
    await ids.fill(invalid);
    await expect(item).toContainText('Vérifie les identifiants');
    await expect(save).toBeDisabled();
  }
  await ids.fill('');
  await expect(item).not.toContainText('Vérifie les identifiants');
  await save.click();
  await expect(item.getByRole('button', { name: 'Revoir le bilan' })).toBeVisible();
});

test('Factory learning keeps the edited order in hand before the next list arrives', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page, [], learned);
  await enter(page);
  await toProject(page);
  const first = proposals(page).first();
  await first.getByRole('button', { name: 'Modifier la demande' }).click();
  const name = 'Garder les exemples existants.';
  await first.getByLabel('Demande à l’agent').fill(`# ${name}\nVérifier la liste après la livraison.`);
  const list = holdRequest('orders');
  await first.getByRole('button', { name: 'Lancer sur web' }).click();
  const tabs = places(page).locator('[data-part=tab-name]');
  await expect(tabs).toHaveText(['Aujourd’hui', name, 'web']);
  await expect(here(page)).toContainText('web');
  list.pass();
  await expect(proposals(page)).toHaveCount(2);
  await expect(tabs).toHaveText(['Aujourd’hui', name, 'web']);
  await tabs.filter({ hasText: name }).click();
  await expect(title(page)).toHaveText(name);
});

test('Factory learning sends the edited launch once while waiting for the daemon', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page, [], learned);
  await enter(page);
  await toProject(page);
  const first = proposals(page).first();
  await first.getByRole('button', { name: 'Modifier la demande' }).click();
  const draft = first.getByLabel('Demande à l’agent');
  const message = 'Garder les exemples existants.';
  await draft.fill(message);
  const held = holdRequest('order');
  await first.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(held.waiting).toBe(true);
  const waiting = first.locator('button[data-waiting]');
  await expect(waiting).toHaveAccessibleName('Lancement…');
  await expect(waiting).toBeFocused();
  await page.keyboard.press('Enter');
  await waiting.click({ force: true });
  expect(held.calls()).toBe(1);
  held.release({ version: 1, order: null, refused: 'the observations changed, repeat the experiment' });
  await expect(first.getByRole('alert')).toContainText('Relance l’essai');
  await expect(waiting).toHaveCount(0);
  await expect(draft).toHaveValue(message);
});

test('Returning to a started order while focus is in the Chief field does not close it', { tag: '@flow' }, async ({ page }) => {
  // On a Mac a field keeps Alt and a figure, which write signs there.
  await on(page, 'X11; Linux x86_64');
  await page.setViewportSize({ width: 1440, height: 900 });
  const { chat, holdRequest } = await factory(page, []);
  await enter(page);
  await view(page).getByRole('button', { name: 'Nouveau travail' }).click();
  const form = view(page).getByRole('form', { name: 'Nouveau travail' });
  await form.getByLabel('Demande').fill('Réparer la redirection');
  const held = holdRequest('order');
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(held.waiting).toBe(true);
  const started = order('reparer-la-redirection', 'planning', now, { title: 'Réparer la redirection', project: 'web' });
  // Release launch before the order enters the list, leave focus in #main-pane, then return to the started order as it arrives.
  held.release({ version: 1, order: started.id, refused: null });
  await page.getByRole('button', { name: /^Aujourd’hui/ }).click();
  await page.getByRole('textbox', { name: 'Message au Chief' }).focus();
  chat.factory.orders = [started];
  // Returning via keyboard shortcut Alt+1 while focus is in #main-pane must open the started order rather than closing it.
  await page.keyboard.press('Alt+1');
  await expect(title(page)).toHaveText('Réparer la redirection');
});
