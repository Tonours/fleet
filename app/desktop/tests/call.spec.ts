import { expect, test, type Locator, type Page } from '@playwright/test';
import type { FullOrder, OrderPhase } from '../src/factory';
import { day, now, place as filters, search } from './beside';
import { order } from './factory';
import { pocket } from './phone';
import { call, caretAt, here as lit, machine, places as bar, poll, request, scrolls, seedMessages, shapes, visit } from './rig';
import { agent as margin, sheet, step, title } from './sheet';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1440, height: 900 } });

/** The key of the first tab, as this machine writes it. */
const first = process.platform === 'darwin' ? '⌥1' : 'Alt 1';
const pull = (number: number) => ({ number, url: `https://github.com/atelier/portail/pull/${number}`, weakened: [] });
const one = (id: string, phase: OrderPhase, title: string, own: Partial<FullOrder> = {}) => order(id, phase, now, { title, project: 'portail', ...own });
/** It goes on alone, until it waits for its owner. */
const goes = { phase: 'reviewing', who: 'fleet', action: 'review.logic: round 1 runs' } as const;
const waits = { phase: 'ready', who: 'owner', action: 'merge https://github.com/atelier/portail/pull/97 on GitHub' } as const;
const several = () => [
  one('dark', 'building', 'Thème sombre', { threadId: 't9' }),
  one('csv', 'reviewing', 'Exporter les factures en CSV', { ...goes, pr: pull(94) }),
  one('mail', 'reviewing', 'Notifications par mail', { ...goes, pr: pull(95) }),
  one('contacts', 'reviewing', 'Importer les contacts', { ...goes, pr: pull(96) }),
];
/** Who works on « Thème sombre ». */
const nora = { ...search, id: 't9', agent: 'Nora', slug: 'theme-sombre', pr: null, said: 'Les deux thèmes sont prêts.' };
const crew = { subjects: [{ ...search }, nora] };
const pane = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });
const row = (page: Page, words: string) => pane(page).locator('[data-item]').filter({ hasText: words });
/** A place of the bar, by its name. */
const place = (page: Page, name: string) => bar(page).locator('[data-tab]').filter({ hasText: name });
/** The names of the places on a wash. */
const washed = (page: Page) => bar(page).locator('.tab[data-calls] [data-part=tab-name]').allTextContents();
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const opens = (page: Page) => call(page).locator('[data-part=call-open]');
const later = (page: Page) => call(page).getByRole('button', { name: /^Plus tard/ });
/** A press of the mouse on what has just come falls: the owner looks at it first. */
const press = (button: Locator, given: () => Promise<void>) =>
  expect(async () => {
    await button.click({ timeout: 500 });
    await given();
  }).toPass();

type Setup = Partial<Parameters<typeof day>[1]> & { talks?: boolean };
/** The owner reads the sheet of « Thème sombre », or `talks` with Fleet beside Usine, and has another work in hand. Then some of them begin to wait. */
async function busy(page: Page, { prepare, talks, ...setup }: Setup = {}) {
  const rig = await day(page, {
    subjects: [{ ...search }], ...setup, today: true,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: several() });
      prepare?.(chat);
    },
  });
  for (const work of ['Exporter les factures en CSV', 'Thème sombre']) {
    await place(page, 'Aujourd’hui').click();
    await row(page, work).click();
    await expect(lit(page)).toContainText(work);
  }
  if (talks) await visit(page, 'Usine');
  const turn = async (own: Partial<FullOrder>, ids: string[]) => {
    rig.chat.factory.orders = rig.chat.factory.orders.map((order) => (ids.includes(order.id) ? { ...order, ...own } : order));
    await poll(page);
  };
  return { ...rig, turn, wait: (...ids: string[]) => turn(waits, ids), go: (...ids: string[]) => turn(goes, ids) };
}

/** All that the window says of what begins to wait, from now on. */
async function heard(page: Page) {
  await page.locator('[data-part=waiting-news]').evaluate((region) => {
    const said: string[] = [];
    Object.assign(window, { said });
    new MutationObserver(() => region.textContent && said.push(region.textContent)).observe(region, { childList: true, characterData: true, subtree: true });
  });
  return () => page.evaluate(() => (window as unknown as { said: string[] }).said);
}
/** Where these stand in the window. */
const stand = (what: Locator) => what.evaluateAll((all) => all.map((el) => { const { x, y, width, height } = el.getBoundingClientRect(); return [x, y, width, height]; }));

const sides = (what: Locator) => what.evaluate((el) => { const { left, right } = el.getBoundingClientRect(); return [left, right]; });

/** What stays where it is on a sheet: its page, the words of its agent, their field and what is left to its owner. */
const parts = (page: Page) => sheet(page).locator('h1, h2, h3, nav button, .order-who, .order-notes > :not([data-part=strut]) > *, .order-foot > :not([data-part=call]) > *');

for (const [where, talks] of [['on the sheet of an order', false], ['in the conversation', true]] as const)
  test(`A work that begins to wait elsewhere is said by one card, once: ${where} nothing else moves, and what one writes goes on`, { tag: '@flow' }, async ({ page }) => {
    const { wait } = await busy(page, { ...crew, talks, prepare: (chat) => seedMessages(chat, 2) });
    const field = talks ? composer(page) : margin(page).getByRole('textbox');
    await field.fill('Une idée');
    await caretAt(field, 3);
    const said = await heard(page);
    const lines = talks ? page.locator('main [data-part=message], main .foot > :not([data-part=call])') : parts(page);
    const before = await stand(lines);
    expect(before.length).toBeGreaterThan(2);
    await wait('csv');
    await expect((talks ? page.locator('main .foot') : margin(page).locator('.foot')).locator(call(page))).toHaveCount(1);
    await expect(call(page)).toHaveAccessibleName('Exporter les factures en CSV t’attend');
    await expect(call(page)).toHaveText(`Exporter les factures en CSV Prêt à fusionner Ouvrir ${first}`, { useInnerText: true });
    await expect(call(page).locator('[data-part=ring]')).toHaveAttribute('data-tone', 'attention');
    expect(await washed(page)).toEqual(['Exporter les factures en CSV']);
    expect(await stand(lines)).toEqual(before);
    await expect(field).toBeFocused();
    await page.keyboard.type(' ou deux');
    await expect(field).toHaveValue('Une ou deux idée');
    for (let i = 0; i < 2; i++) await poll(page);
    expect(await said()).toEqual(['Exporter les factures en CSV t’attend. Il ne manque que ta fusion.']);
    await expect(page.locator('.notice')).toHaveCount(0);
  });

test('The same voice says how many requests wait once that changes', { tag: '@flow' }, async ({ page }) => {
  const asks: NonNullable<Setup['asks']> = [{ ...filters }, { ...filters, id: 'order', text: 'On trie la liste par nom, ou par date ?' }];
  const { wait } = await busy(page, { asks });
  const said = await heard(page);
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  asks.pop();
  await poll(page);
  await expect.poll(said).toEqual(['Exporter les factures en CSV t’attend. Il ne manque que ta fusion.', 'Une décision t’attend.']);
});

test('A work that takes an agent while it calls is the same one: it is not said again, and the keyboard stays on its card', { tag: '@flow' }, async ({ page }) => {
  const { wait, turn } = await busy(page, crew);
  const said = await heard(page);
  await wait('csv');
  await opens(page).focus();
  await turn({ threadId: search.id }, ['csv']);
  await expect(call(page)).toHaveAccessibleName('Exporter les factures en CSV t’attend');
  await expect(opens(page)).toBeFocused();
  expect(await said()).toEqual(['Exporter les factures en CSV t’attend. Il ne manque que ta fusion.']);
});

test('A question that first appears in view has one announcement of the count', { tag: '@flow' }, async ({ page }) => {
  const asks: NonNullable<Setup['asks']> = [];
  const { wait } = await busy(page, { asks });
  await visit(page, 'Fleet');
  const said = await heard(page);
  asks.push(filters);
  await wait();
  await expect(request(page)).toBeInViewport({ ratio: 1 });
  await expect(call(page)).toHaveCount(0);
  await expect.poll(said).toEqual(['Une décision t’attend.']);
  await place(page, 'Thème sombre').click();
  await expect(call(page)).toHaveCount(1);
  await expect.poll(said).toEqual(['Une décision t’attend.']);
});

test('A question outside a low conversation calls in the row until it comes back into view', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 460 });
  const asks: NonNullable<Setup['asks']> = [];
  const { wait } = await busy(page, { asks, prepare: (chat) => seedMessages(chat, 12) });
  await visit(page, 'Fleet');
  asks.push(filters);
  await wait();
  await expect(request(page)).toBeAttached();
  await page.getByRole('main').evaluate((main) => main.scrollTo(0, 0));
  await expect(request(page)).not.toBeInViewport();
  await expect(page.locator('.call-row').locator(call(page))).toHaveCount(1);
  await opens(page).press('Enter');
  await expect(request(page)).toBeInViewport();
  await expect(call(page)).toHaveCount(0);
});

for (const [width, height] of [[900, 650], [1440, 460], [390, 844]])
  test(`The answer with the keyboard stays above its act when a work calls, ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const text = 'La cause de la panne ? ' + 'Voici ce que chaque choix change pour les comptes invités. '.repeat(24);
    const { wait } = await busy(page, { asks: [{ ...filters, text }], prepare: (chat) => seedMessages(chat, 6) });
    await visit(page, 'Fleet');
    const held = request(page).getByRole('radio').first();
    await held.check();
    await held.focus();
    const room = (place = false) => held.evaluate(async (el, place) => {
      const main = el.closest('main')!;
      const act = main.querySelector('.acts[data-stays]')!;
      const row = el.closest('.choice-row')!;
      const gap = () => act.getBoundingClientRect().top - row.getBoundingClientRect().bottom;
      if (place) main.scrollTop += 8 - gap();
      await new Promise(requestAnimationFrame);
      return Math.round(gap());
    }, place);
    await room(true);
    await expect.poll(async () => Math.abs((await room()) - 8)).toBeLessThanOrEqual(1);
    await wait('csv');
    await expect(call(page)).toHaveCount(1);
    await expect(held).toBeFocused();
    await expect.poll(() => room()).toBeGreaterThanOrEqual(0);
  });

test('After dismissal in Fleet, Enter leaves the composer at rest', { tag: '@flow' }, async ({ page }) => {
  const { wait } = await busy(page);
  await visit(page, 'Fleet');
  await wait('csv');
  await later(page).press('Enter');
  await expect(call(page)).toHaveCount(0);
  await page.keyboard.press('Enter');
  await expect(composer(page)).not.toBeFocused();
  await expect(page.locator('body')).not.toBeFocused();
});

test('A pull request already open in Mes PR does not call for itself', { tag: '@flow' }, async ({ page }) => {
  let waits = false;
  const rig = await busy(page, { adjust(board) {
    board.desktop.personalDetail = true;
    const group = board.prs!.groups![0];
    group.key = 'merge';
    group.items[0].forYou = waits;
  } });
  await visit(page, 'Mes PR');
  await page.getByRole('button', { name: /Affiner les droits/ }).click();
  waits = true;
  await rig.refresh();
  await expect(call(page)).toHaveCount(0);
  await place(page, 'Thème sombre').click();
  await expect(call(page)).toHaveCount(0);
});

test('In a narrow exchange the keyboard has a place after the last card leaves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  const { wait } = await busy(page, crew);
  await margin(page).getByRole('button', { name: 'Échange' }).click();
  await wait('csv');
  await later(page).press('Enter');
  await expect(call(page)).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => document.activeElement !== document.body)).toBe(true);
});

test.describe('On a wide touch screen', () => {
  test.use({ hasTouch: true });
  test('A sheet read just above its end stays on the same line when the card takes the foot', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1024, height: 520 });
    const { wait } = await busy(page, crew);
    await page.addStyleTag({ content: '.order-sheet { min-height: 1200px }' });
    const top = await sheet(page).evaluate((el) => (el.scrollTop = el.scrollHeight - el.clientHeight - 40));
    expect(top).toBeGreaterThan(0);
    await wait('csv');
    await expect(call(page)).toHaveCount(1);
    await expect(call(page)).not.toHaveAttribute('data-free');
    await expect.poll(() => sheet(page).evaluate((el) => el.scrollTop)).toBe(top);
  });
});

test('The agent read without a tab does not call while its owner is on its page', { tag: '@flow' }, async ({ page }) => {
  const agent = { ...search };
  const { wait } = await busy(page, { subjects: [agent] });
  await visit(page, 'Fleet');
  await page.keyboard.press('j');
  await expect(page.locator('[data-part=subject]:visible')).toContainText('Les filtres sont faits.');
  agent.state = 'blocked';
  await wait();
  await expect(call(page)).toHaveCount(0);
  await place(page, 'Thème sombre').click();
  await expect(call(page)).toHaveCount(0);
});

test('A question that its owner has seen in the conversation keeps its card on the next page, and is not said again', { tag: '@flow' }, async ({ page }) => {
  const asks: NonNullable<Setup['asks']> = [];
  const { wait } = await busy(page, { asks });
  const said = await heard(page);
  asks.push(filters);
  await wait();
  await expect(call(page)).toHaveCount(1);
  await visit(page, 'Fleet');
  await expect(request(page)).toBeInViewport({ ratio: 1 });
  await expect(call(page)).toHaveCount(0);
  await place(page, 'Thème sombre').click();
  await expect(call(page)).toHaveAccessibleName('Filtres de recherche t’attend');
  expect((await said()).filter((words) => words.startsWith('Filtres de recherche'))).toHaveLength(1);
});

for (const [by, open] of [
  ['A press on it', (page: Page) => press(opens(page), () => expect(call(page)).toHaveCount(0, { timeout: 500 }))],
  ['Its figure', (page: Page) => page.keyboard.press('Alt+1')],
] as const)
  test(`${by} opens the work that calls, and its place keeps the mark without the wash`, { tag: '@flow' }, async ({ page }) => {
    const { wait } = await busy(page);
    await wait('csv');
    await expect(opens(page)).toHaveAttribute('aria-keyshortcuts', 'Alt+1');
    await open(page);
    await expect(lit(page)).toContainText('Exporter les factures en CSV');
    await expect(call(page)).toHaveCount(0);
    await place(page, 'Thème sombre').click();
    await expect(lit(page)).toContainText('Thème sombre');
    await expect(call(page)).toHaveCount(0);
    expect(await washed(page)).toEqual([]);
    await expect(place(page, 'Exporter les factures').locator('[data-part=ring]')).toHaveAttribute('data-tone', 'attention');
    await expect(place(page, 'Exporter les factures')).toContainText('Prêt à fusionner');
  });

test('The card of a work whose agent asks leads to the question, by its figure too, and not to the page left there', { tag: '@flow' }, async ({ page }) => {
  const asks: NonNullable<Setup['asks']> = [];
  const { wait } = await busy(page, {
    asks,
    prepare: ({ factory }) => void (factory.orders = factory.orders.map((order) => (order.id === 'csv' ? { ...order, threadId: search.id } : order))),
  });
  asks.push(filters);
  await wait();
  await expect(call(page)).toHaveText(`Exporter les factures en CSV Une question Ouvrir ${first}`, { useInnerText: true });
  await page.keyboard.press('Alt+1');
  await expect(request(page).locator('h2')).toContainText('On met les filtres au-dessus de la liste');
  await expect(request(page)).toBeInViewport({ ratio: 1 });
  await expect(call(page)).toHaveCount(0);
});

test('A question that one opened from its card does not call again from the next page, without a place along the top either', { tag: '@flow' }, async ({ page }) => {
  const asks: NonNullable<Setup['asks']> = [];
  const { wait } = await busy(page, { asks });
  asks.push(filters);
  await wait();
  await expect(call(page)).toHaveText('Filtres de recherche Une question Ouvrir', { useInnerText: true });
  await opens(page).press('Enter');
  await expect(request(page)).toBeInViewport({ ratio: 1 });
  await place(page, 'Thème sombre').click();
  await expect(lit(page)).toContainText('Thème sombre');
  await expect(call(page)).toHaveCount(0);
});

test('Several works call on one card: the first one first, the others counted, and « Plus tard » leaves the mark of each', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page);
  const said = await heard(page);
  await wait('mail');
  await expect(call(page)).toHaveAccessibleName('Notifications par mail t’attend');
  /** It has no place along the top: no figure leads there. */
  await expect(call(page)).toHaveText('Notifications par mail Prêt à fusionner Ouvrir', { useInnerText: true });
  await wait('csv');
  await expect(call(page)).toHaveText('Notifications par mail Prêt à fusionner, et 1 autre Ouvrir', { useInnerText: true });
  await wait('contacts');
  await expect(call(page)).toHaveCount(1);
  await expect(call(page)).toHaveText('Notifications par mail Prêt à fusionner, et 2 autres Ouvrir', { useInnerText: true });
  expect(await washed(page)).toEqual(['Aujourd’hui', 'Exporter les factures en CSV']);
  expect(await said()).toEqual([
    'Notifications par mail t’attend. Il ne manque que ta fusion.',
    'Exporter les factures en CSV t’attend. Il ne manque que ta fusion. Et 1 autre.',
    'Importer les contacts t’attend. Il ne manque que ta fusion. Et 2 autres.',
  ]);
  await later(page).press('Enter');
  await expect(call(page)).toHaveText(`Exporter les factures en CSV Prêt à fusionner, et 1 autre Ouvrir ${first}`, { useInnerText: true });
  await later(page).press('Enter');
  await expect(call(page)).toHaveAccessibleName('Importer les contacts t’attend');
  expect(await washed(page)).toEqual(['Aujourd’hui']);
  await expect(place(page, 'Exporter les factures')).toContainText('Prêt à fusionner');
  await expect(place(page, 'Exporter les factures').locator('[data-part=ring]')).toHaveAttribute('data-tone', 'attention');
  await later(page).press('Enter');
  await expect(call(page)).toHaveCount(0);
  expect(await washed(page)).toEqual([]);

  // Put off, it calls again only once it has stopped waiting.
  await poll(page);
  await expect(call(page)).toHaveCount(0);
  await go('csv');
  await expect(place(page, 'Exporter les factures')).toContainText('En relecture');
  await wait('csv');
  await expect(call(page)).toHaveAccessibleName('Exporter les factures en CSV t’attend');
  expect((await said()).slice(3)).toEqual(['Exporter les factures en CSV t’attend. Il ne manque que ta fusion.']);
  // It goes on by itself: nothing calls any more.
  await go('csv');
  await expect(call(page)).toHaveCount(0);
});

test('The work under the eyes of its owner needs no card, nor does the day, nor what waited as the window opened', { tag: '@flow' }, async ({ page }) => {
  const { wait } = await busy(page);
  const said = await heard(page);
  await wait('dark');
  await expect(lit(page)).toContainText('Prêt à fusionner');
  await expect(call(page)).toHaveCount(0);
  await place(page, 'Aujourd’hui').click();
  await wait('csv');
  await expect(row(page, 'Exporter les factures').first()).toContainText('Il ne manque que ta fusion.');
  await expect(call(page)).toHaveCount(0);
  await place(page, 'Thème sombre').click();
  await expect(lit(page)).toContainText('Thème sombre');
  await expect(call(page)).toHaveCount(0);
  expect(await said()).toEqual([]);
  await page.reload();
  await place(page, 'Thème sombre').click();
  await expect(place(page, 'Exporter les factures')).toContainText('Prêt à fusionner');
  await expect(call(page)).toHaveCount(0);
  await wait('mail');
  await expect(call(page)).toHaveAccessibleName('Notifications par mail t’attend');
  await place(page, 'Aujourd’hui').click();
  await expect(call(page)).toHaveCount(0);
});

/** What the card stands on: words, acts and pictures of the window that show there, whatever holds them. */
const covered = (page: Page) =>
  call(page).evaluate((card) => {
    const box = card.getBoundingClientRect();
    const words = (el: Element) => [...el.childNodes].some(({ nodeType, textContent }) => nodeType === 3 && textContent!.trim());
    return [...document.querySelectorAll<HTMLElement>('body *')]
      .filter((el) => !card.contains(el) && !el.contains(card) && el.checkVisibility({ visibilityProperty: true }))
      .filter((el) => el.matches('button, a, summary, input, textarea, img, svg') || words(el))
      .filter((el) => {
        const { left, right, ...own } = el.getBoundingClientRect();
        const scroller = el.closest('main, [data-part=subject], .scroller');
        const foot = el.closest('.foot') ? undefined : scroller?.querySelector('.foot')?.getBoundingClientRect().top;
        const top = Math.max(own.top, scroller?.getBoundingClientRect().top ?? 0);
        const bottom = Math.min(own.bottom, foot ?? innerHeight, scroller?.getBoundingClientRect().bottom ?? innerHeight);
        return bottom - top > 0.5 && Math.min(bottom, box.bottom) - Math.max(top, box.top) > 0.5 && Math.min(right, box.right) - Math.max(left, box.left) > 0.5;
      })
      .map((el) => el.getAttribute('aria-label') ?? el.textContent!.slice(0, 40));
  });

/** An answer of so many lines. */
const lined = (count: number) => Array.from({ length: count }, (_, i) => `Ligne ${i}.`).join('\n\n');

/** How many times the card goes from a free place to the foot, or back, since this was called and until ten more frames are drawn. */
async function hops(page: Page) {
  await page.evaluate(() => {
    const free: boolean[] = [];
    Object.assign(window, { free });
    new MutationObserver((all) => {
      for (const { oldValue } of all) free.push(oldValue !== null);
      free.push((all.at(-1)!.target as Element).hasAttribute('data-free'));
    }).observe(document.body, { subtree: true, attributeFilter: ['data-free'], attributeOldValue: true });
  });
  return () =>
    page.evaluate(async () => {
      for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
      return (window as unknown as { free: boolean[] }).free.filter((one, i, all) => i && one !== all[i - 1]).length;
    });
}

test('Its card takes a free place of the conversation and covers nothing, whatever its height. Without any it stands in the foot', { tag: '@flow' }, async ({ page }) => {
  const { wait, chat } = await busy(page, { talks: true });
  await wait('csv');
  await expect(call(page)).toHaveAttribute('data-free', '');
  const seats = new Set<string>();
  for (let n = 1; n <= 5; n++) {
    seedMessages(chat, n);
    await poll(page);
    await expect(page.locator('main [data-part=message]')).toHaveCount(n);
    for (const height of [900, 620, 760]) {
      await page.setViewportSize({ width: 1440, height });
      await expect.poll(() => covered(page), `${n} messages, ${height}`).toEqual([]);
      await expect(call(page)).toBeInViewport({ ratio: 1 });
      seats.add((await call(page).getAttribute('data-free')) === null ? 'foot' : 'free');
    }
  }
  expect([...seats].sort()).toEqual(['foot', 'free']);
});

test('As it comes it takes the free place that a card already there would keep', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page, { talks: true, prepare: (chat) => seedMessages(chat, 2) });
  await wait('csv');
  const free = async (height: number) => {
    await page.setViewportSize({ width: 1440, height });
    await expect.poll(() => covered(page)).toEqual([]);
    return (await call(page).getAttribute('data-free')) !== null;
  };
  let height = 900;
  expect(await free(height)).toBe(true);
  while (await free(height)) height -= 20;
  expect(height).toBeGreaterThan(480);
  expect(height).toBeLessThan(900);
  await free(height + 20);
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  await wait('csv');
  await expect(call(page)).toHaveAttribute('data-free', '');
  await expect.poll(() => covered(page)).toEqual([]);
});

for (const width of [1440, 1024, 800])
  test(`On a sheet it takes a free place over the foot of its margin, else its room there, and covers nothing, ${width} px wide`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { wait, chat } = await busy(page, crew);
    await wait('csv');
    const seats = new Set<string>();
    for (const long of [false, true]) {
      if (long) {
        chat.stream.push({ thread: nora.id, id: 'long', source: 'agent', at: now, text: lined(30) });
        await poll(page);
        await expect(margin(page)).toContainText('Ligne 3.');
      }
      for (const height of [900, 620, 420]) {
        await page.setViewportSize({ width, height });
        for (const to of [0, 200, 1e4]) {
          await sheet(page).evaluate((el, to) => el.scrollTo(0, to), to);
          await expect.poll(() => covered(page), `${height} px high, ${to} px down`).toEqual([]);
          await expect(margin(page).locator('.foot').locator(call(page))).toBeInViewport({ ratio: 1 });
          expect(await sides(call(page)), 'as wide as the field under it').toEqual(await sides(margin(page).locator('.composer-box')));
        }
        seats.add((await call(page).getAttribute('data-free')) === null ? 'foot' : 'free');
      }
    }
    expect([...seats].sort()).toEqual(['foot', 'free']);
  });

test('Beside a sheet the whole talk makes room for the card: read to its end it still is, read above it stays, and the sheet too', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 700 });
  const { wait, go } = await busy(page, { subjects: [{ ...search }, { ...nora, said: lined(30) }] });
  await margin(page).getByRole('button', { name: 'Échange' }).click();
  const talk = margin(page).getByRole('region', { name: /^Échange avec/ });
  const left = () => talk.evaluate((el) => Math.round(el.scrollHeight - el.clientHeight - el.scrollTop));
  await expect(talk).toContainText('Ligne 29.');
  await expect.poll(left).toBe(0);
  const page0 = await stand(sheet(page).locator('h1, h2, h3, nav button'));
  const hopped = await hops(page);
  await wait('csv');
  await expect(margin(page).locator('.foot').locator(call(page))).toHaveCount(1);
  await expect.poll(left).toBe(0);
  expect(await hopped(), 'it goes to the foot once').toBe(1);
  await expect.poll(() => covered(page)).toEqual([]);
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  await scrolls(talk, 100);
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  expect(await talk.evaluate((el) => el.scrollTop)).toBe(100);
  await expect.poll(() => covered(page)).toEqual([]);
  expect(await stand(sheet(page).locator('h1, h2, h3, nav button'))).toEqual(page0);
});

test('In the foot it takes its room there: read above or to its end, the conversation shows the same lines as it comes and as it leaves', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page, { talks: true, prepare: (chat) => seedMessages(chat, 12) });
  const main = page.getByRole('main');
  const messages = main.locator('[data-part=message]');
  await expect(messages).toHaveCount(12);
  const field = await stand(composer(page));
  const last = () => messages.last().evaluate((el) => el.getBoundingClientRect().bottom - document.querySelector('main .foot')!.getBoundingClientRect().top);
  await expect.poll(last).toBeLessThanOrEqual(0);

  await wait('csv');
  await expect(call(page)).not.toHaveAttribute('data-free');
  await expect.poll(last, 'read to its end').toBeLessThanOrEqual(0);
  expect(await stand(composer(page))).toEqual(field);
  await later(page).press('Enter');
  await expect(call(page)).toHaveCount(0);
  await expect.poll(last).toBeLessThanOrEqual(0);

  await go('csv');
  await expect(place(page, 'Exporter les factures')).toContainText('En relecture');
  await scrolls(main, 300);
  const lines = await stand(messages);
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  expect(await stand(messages), 'read above').toEqual(lines);
  await expect(page.getByRole('button', { name: 'Dernier message' })).toBeVisible();
  await expect.poll(() => covered(page)).toEqual([]);
  expect(await stand(composer(page))).toEqual(field);
  await later(page).press('Enter');
  await expect(call(page)).toHaveCount(0);
  expect(await stand(messages)).toEqual(lines);
});

test('At the end of a long page it stays in the foot: the room that it has there is no free place', { tag: '@flow' }, async ({ page }) => {
  const { wait, go, chat } = await busy(page, { talks: true, subjects: [{ ...search, said: lined(30) }], prepare: (chat) => seedMessages(chat, 2) });
  await wait('csv');
  await expect(call(page)).toHaveAttribute('data-free', '');
  const hopped = await hops(page);
  seedMessages(chat, 12);
  await poll(page);
  await expect(page.locator('main [data-part=message]')).toHaveCount(12);
  await expect(call(page)).not.toHaveAttribute('data-free');
  expect(await hopped(), 'it went there once').toBe(1);
  await composer(page).press('Shift+Enter');
  expect(await hopped(), 'the field takes one more line').toBe(1);
  await go('csv');
  await place(page, 'Aujourd’hui').click();
  await row(page, 'Filtres de recherche').click();
  const column = page.locator('[data-part=subject]:visible');
  await expect(column).toContainText('Ligne 29.');
  await scrolls(column, 1e4);
  const came = await hops(page);
  await wait('csv');
  await expect(column.locator('.foot').locator(call(page))).toHaveCount(1);
  expect(await came(), 'at the end of the page of an agent').toBe(1);
});

/** What has the keyboard, and how much of it hides in this frame: over its page, under its foot or under the card. */
const hides = (page: Page) =>
  page.evaluate(() => new Promise<[string, number]>((tell) => requestAnimationFrame(() => {
    const el = document.activeElement as HTMLElement;
    const box = el.getBoundingClientRect();
    const main = el.closest('main, [data-part=subject], .order-notes[data-whole]');
    const name = el.getAttribute('aria-label') ?? el.textContent!.slice(0, 40);
    if (!main || el.closest('.foot, [data-part=head]')) return tell([name, 0]);
    const foot = (main.querySelector('.foot') ?? main.parentElement!.querySelector('.foot'))!.getBoundingClientRect().top;
    const card = document.querySelector('[data-part=call]')?.getBoundingClientRect();
    const under = card && card.top < box.bottom && card.bottom > box.top ? box.bottom - card.top : 0;
    tell([name, Math.round(Math.max(0, main.getBoundingClientRect().top - box.top, box.bottom - foot, under))]);
  })));

test('What Tab reaches shows whole beside the card, in the same frame, and so does what had the keyboard as it comes', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page, {
    talks: true,
    prepare(chat) {
      seedMessages(chat, 12);
      for (const [i, turn] of chat.turns.entries()) Object.assign(turn, { reply: `https://github.com/atelier/portail/pull/${i + 1}` });
    },
  });
  const main = page.getByRole('main');
  const links = main.locator('[data-part=message]').getByRole('link');
  await expect(links).toHaveCount(12);
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  await links.first().focus();
  const met = new Set<string>();
  for (let i = 0; i < 12; i++) {
    const [name, hidden] = await hides(page);
    met.add(name);
    expect(hidden, name).toBe(0);
    await page.keyboard.press('Tab');
  }
  expect(met.size).toBe(12);

  // Its last line stands right over the foot when the card comes: it goes up with it.
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  await links.nth(6).focus();
  const over = await links.nth(6).evaluate((el) => el.getBoundingClientRect().bottom - document.querySelector('main .foot')!.getBoundingClientRect().top);
  await scrolls(main, Math.round((await main.evaluate((el) => el.scrollTop)) + over + 6));
  expect((await hides(page))[1]).toBe(0);
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  expect((await hides(page))[1]).toBe(0);
  await expect(links.nth(6)).toBeFocused();

  // Its owner reads further up, line by line: nothing takes them back to it.
  const at = () => main.evaluate((el) => el.scrollTop);
  const from = await at();
  for (let i = 0; i < 20; i++) await scrolls(main, (await at()) - 8);
  expect(await at()).toBe(from - 160);
});

test('In the whole talk of an order what had the keyboard shows whole as the card comes, and nothing of its sheet moves for it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 700 });
  const links = Array.from({ length: 40 }, (_, i) => `Voir https://github.com/atelier/portail/pull/${i + 1}`).join('\n\n');
  const { wait, go } = await busy(page, { subjects: [{ ...search }, { ...nora, said: links }] });
  await margin(page).getByRole('button', { name: 'Échange' }).click();
  const talk = margin(page).getByRole('region', { name: /^Échange avec/ });
  const link = talk.getByRole('link').nth(20);
  await link.focus();
  const over = await link.evaluate((el) => el.getBoundingClientRect().bottom - el.closest('[data-whole]')!.getBoundingClientRect().bottom);
  await scrolls(talk, Math.round((await talk.evaluate((el) => el.scrollTop)) + over + 6));
  expect((await hides(page))[1]).toBe(0);
  await wait('csv');
  await expect(call(page)).not.toHaveAttribute('data-free');
  await expect.poll(async () => (await hides(page))[1]).toBe(0);
  await expect(link).toBeFocused();

  // Its sheet has another column: what has the keyboard there stands beside the card.
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  const last = sheet(page).locator('.order-sheet button').last();
  await last.focus();
  await last.evaluate((el) => el.scrollIntoView({ block: 'end' }));
  const lines = await stand(sheet(page).locator('h1, h2, h3'));
  await wait('csv');
  await expect(call(page)).toHaveCount(1);
  expect(await stand(sheet(page).locator('h1, h2, h3'))).toEqual(lines);
});

test('A press that was meant for something else falls on the card that has just come. The keyboard opens it at once', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page, { prepare: (chat) => seedMessages(chat, 12) });
  /** What a finger or a mouse presses as it comes: the button is there, and nobody has read it. */
  const presses = (button: string, detail: number) =>
    page.evaluate(([button, detail]) => {
      new MutationObserver((_, seen) => {
        const el = document.querySelector<HTMLElement>(`[data-part=${button}]`);
        if (!el) return;
        seen.disconnect();
        el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail }));
      }).observe(document.body, { childList: true, subtree: true });
    }, [button, detail] as const);
  for (const button of ['call-open', 'call-later']) {
    await presses(button, 1);
    await wait('csv');
    await expect(call(page), button).toHaveCount(1);
    await expect(lit(page)).toContainText('Thème sombre');
    await go('csv');
    await expect(call(page)).toHaveCount(0);
  }
  await presses('call-open', 0);
  await wait('csv');
  await expect(lit(page)).toContainText('Exporter les factures en CSV');
});

test('A press falls too where the card has just come by itself. Where it stood already, it was meant for it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { wait, chat } = await busy(page, { talks: true, prepare: (chat) => seedMessages(chat, 2) });
  await wait('csv', 'mail');
  await expect(call(page)).toHaveAttribute('data-free', '');
  /** Presses « Plus tard » a frame after the card has moved: beside where it stood, or on what it still covers of it. */
  const presses = (beside: boolean) =>
    page.evaluate((beside) => {
      Object.assign(window, { pressed: false });
      const card = document.querySelector('[data-part=call]')!;
      const from = card.getBoundingClientRect();
      const press = () => {
        const { top, bottom } = card.getBoundingClientRect();
        const clientY = beside ? (top + bottom) / 2 : (Math.max(top, from.top) + Math.min(bottom, from.bottom)) / 2;
        card.querySelector('[data-part=call-later]')!.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1, clientY }));
        Object.assign(window, { pressed: true });
      };
      const look = () => {
        const by = Math.abs(card.getBoundingClientRect().top - from.top);
        requestAnimationFrame(by > (beside ? from.height : 4) ? press : look);
      };
      look();
    }, beside);
  const pressed = () => expect.poll(() => page.evaluate(() => Reflect.get(window, 'pressed') as unknown)).toBe(true);
  /** Its owner has had the time to read it. */
  await page.clock.fastForward(1000);
  await presses(true);
  seedMessages(chat, 12);
  await poll(page);
  await pressed();
  await expect(call(page)).not.toHaveAttribute('data-free');
  await expect(call(page)).toHaveAccessibleName(/^Exporter/);

  await page.clock.fastForward(1000);
  await presses(false);
  await composer(page).press('Shift+Enter');
  await pressed();
  await expect(call(page)).toHaveAccessibleName(/^Notifications/);
});

test('A press of the mouse on the card leaves the caret where one writes', { tag: '@flow' }, async ({ page }) => {
  const { wait } = await busy(page, crew);
  const field = margin(page).getByRole('textbox');
  await field.fill('Une idée');
  await caretAt(field, 3);
  await wait('csv', 'mail');
  await press(later(page), () => expect(call(page)).toHaveAccessibleName(/^Notifications/, { timeout: 500 }));
  await press(later(page), () => expect(call(page)).toHaveCount(0, { timeout: 500 }));
  await expect(field).toBeFocused();
  await page.keyboard.type(' autre');
  await expect(field).toHaveValue('Une autre idée');
});

test('What had the keyboard on the card stands on nothing that Enter presses once it changes, and once it leaves', { tag: '@flow' }, async ({ page }) => {
  const { wait, go } = await busy(page);
  await wait('csv', 'mail');
  await later(page).focus();
  await page.keyboard.press('Enter');
  await expect(call(page)).toHaveAccessibleName(/^Notifications/);
  await expect(call(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(call(page)).toHaveCount(1);
  await page.keyboard.press('Tab');
  await expect(opens(page)).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(later(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(call(page)).toHaveCount(0);
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(lit(page)).toContainText('Thème sombre');

  // It goes on by itself while the keyboard is there.
  await go('csv');
  await expect(place(page, 'Exporter les factures')).toContainText('En relecture');
  await wait('csv');
  await opens(page).focus();
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  await expect(title(page)).toBeFocused();
});

test('Who comes back to the page where one opened the card finds the keyboard where it was on that page', { tag: '@flow' }, async ({ page }) => {
  const { wait } = await busy(page);
  const part = step(page, 'Contrôles');
  await part.focus();
  await wait('csv');
  await opens(page).press('Enter');
  await expect(lit(page)).toContainText('Exporter les factures en CSV');
  await place(page, 'Thème sombre').click();
  await expect(part).toBeFocused();
});

/** Where the page ends, how high the row of the card is, and what is under the row. */
const under = (page: Page) =>
  page.evaluate(() => {
    const row = document.querySelector('.call-row')!.getBoundingClientRect();
    const split = document.querySelector('[data-part=split]')!.getBoundingClientRect();
    return { apart: Math.round(row.top - split.bottom), end: Math.round(innerHeight - row.bottom), high: row.height };
  });

/** An order in hand since another day, that nothing reads any more. */
const old = { id: 'order:old', order: 'old', name: 'Retirer l’ancien menu', page: { to: 'order' } };
for (const [name, size, goes] of [
  ['Usine in one column', { width: 1024, height: 768 }, (page: Page) => visit(page, 'Usine')],
  ['Mes PR', { width: 1440, height: 900 }, (page: Page) => visit(page, 'Mes PR')],
  ['Reviews', { width: 1440, height: 900 }, (page: Page) => visit(page, 'Reviews')],
  ['the conversation in a low window', { width: 1440, height: 460 }, (page: Page) => visit(page, 'Fleet')],
  ['an order that cannot be read', { width: 1440, height: 900 }, async (page: Page) => {
    await place(page, old.name).click();
    await expect(sheet(page).getByRole('button', { name: 'Lire à nouveau' })).toBeVisible();
  }],
] as const)
  test(`Under ${name} the card has a row of its own: the page ends over it, and does not move`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(size);
    await page.addInitScript((tab) => localStorage.setItem('fleet:in-hand:local', JSON.stringify([tab])), old);
    const { wait } = await busy(page, { prepare: ({ factory }) => void (factory.lost = old.order) });
    await goes(page);
    /** Their words can change: the page counts what waits. */
    const lines = async () => (await stand(page.locator('[data-part=split] :is(h1, h2, h3):visible'))).map(([x, y]) => [x, y]);
    const before = await lines();
    expect(before.length).toBeGreaterThan(0);
    await wait('csv');
    await expect(page.locator('.call-row').locator(call(page))).toHaveCount(1);
    expect(await under(page)).toMatchObject({ apart: 0, end: 0 });
    expect(await covered(page)).toEqual([]);
    expect(await lines()).toEqual(before);
    const { width } = (await call(page).boundingBox())!;
    expect(width).toBeLessThanOrEqual(26 * 16);
    await later(page).press('Enter');
    await expect(page.locator('.call-row')).toHaveCount(0);
    expect(await lines()).toEqual(before);
  });

test('Under Usine in one column the card ends where the lines of the page end', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  const { wait } = await busy(page);
  await visit(page, 'Usine');
  await wait('csv');
  const end = async (what: Locator) => { const { x, width } = (await what.boundingBox())!; return x + width; };
  expect(await end(call(page))).toBeCloseTo(await end(page.locator('[data-part=factory-head] > button')), 0);
});

for (const [name, size, view, held] of [
  ['A button of Usine', { width: 1024, height: 768 }, 'Usine', '#factory-pane button:visible'],
  ['A button of the message in a low window', { width: 1440, height: 460 }, 'Fleet', 'main .foot button:enabled'],
] as const)
  test(`${name} that had the keyboard at the bottom of its page shows whole over the row of the card`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(size);
    const { wait } = await busy(page);
    await visit(page, view);
    const control = page.locator(held).last();
    const over = () => control.evaluate((el) => Math.round(innerHeight - el.getBoundingClientRect().bottom));
    await control.focus();
    await control.evaluate((el) => el.scrollIntoView({ block: 'end' }));
    /** The page is shorter than this window. */
    const free = (await over()) - 10;
    if (free > 30) await page.setViewportSize({ ...size, height: size.height - free });
    await expect.poll(over).toBeLessThan(40);
    await expect(control).toBeInViewport({ ratio: 1 });
    await wait('csv');
    await expect(page.locator('.call-row')).toHaveCount(1);
    await expect(control).toBeFocused();
    await expect(control).toBeInViewport({ ratio: 1 });
    expect(await over()).toBeGreaterThan(50);
  });

for (const width of [1440, 1024])
  test(`Beside an agent the card stands in the column of that agent, and covers nothing it says, ${width} px wide`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const agent = { ...search, said: 'Les trois corrections sont faites.' };
    const { wait, chat } = await busy(page, { subjects: [agent] });
    await place(page, 'Aujourd’hui').click();
    await row(page, 'Filtres de recherche').click();
    const column = page.locator('[data-part=subject]:visible');
    await expect(column).toContainText('Les trois corrections sont faites.');
    await wait('csv');
    await expect(column.locator(call(page))).toHaveCount(1);
    await expect(call(page)).toHaveAttribute('data-free', '');
    await expect.poll(() => covered(page)).toEqual([]);
    chat.stream.push({ thread: agent.id, id: 'long', source: 'agent', at: now, text: lined(30) });
    await poll(page);
    await expect(column).toContainText('Ligne 29.');
    await expect(call(page)).not.toHaveAttribute('data-free');
    for (const to of [0, 200, 1e4]) {
      await column.evaluate((el, to) => el.scrollTo(0, to), to);
      await expect.poll(() => covered(page)).toEqual([]);
      await expect(call(page)).toBeInViewport({ ratio: 1 });
    }
  });

for (const [where, width] of [['beside', 1440], ['under', 800]] as const)
  test(`On the page of a machine the card stands over the field for the Chief, ${where} it`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    const { wait } = await busy(page);
    await machine(page);
    await wait('csv');
    await expect(page.locator('main .foot').locator(call(page))).toHaveCount(1);
    await expect.poll(() => covered(page)).toEqual([]);
    for (const shown of [call(page), composer(page)]) await expect(shown).toBeInViewport({ ratio: 1 });
    await page.keyboard.press('Alt+1');
    await expect(lit(page)).toContainText('Exporter les factures en CSV');
    await expect(call(page)).toHaveCount(0);
  });

test('Where only the field shows under a machine, the card stays in the foot at larger text sizes', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  const { wait } = await busy(page);
  await machine(page);
  await page.addStyleTag({ content: ':root { font-size: 125% !important }' });
  await wait('csv');
  await expect(call(page)).toBeInViewport({ ratio: 1 });
  const changes = await hops(page);
  expect(await changes()).toBe(0);
  await expect(call(page)).not.toHaveAttribute('data-free');
});

test('The page of an agent that was read to its end still is as the card comes at its foot, and goes on to follow it once it is put off', { tag: '@flow' }, async ({ page }) => {
  const agent = { ...search, said: lined(30) };
  const { wait, go, chat } = await busy(page, { subjects: [agent] });
  await place(page, 'Aujourd’hui').click();
  await row(page, 'Filtres de recherche').click();
  const column = page.locator('[data-part=subject]:visible');
  await expect(column).toContainText('Ligne 29.');
  const left = () => column.evaluate((el) => Math.round(el.scrollHeight - el.clientHeight - el.scrollTop));
  const comes = async () => {
    await wait('csv');
    await expect(column.locator('.foot').locator(call(page))).toHaveCount(1);
  };
  await scrolls(column, 1e4);
  await comes();
  await expect.poll(left, 'read to its end').toBe(0);
  await go('csv');
  await expect(call(page)).toHaveCount(0);
  await scrolls(column, 100);
  await comes();
  expect(await column.evaluate((el) => el.scrollTop), 'read above').toBe(100);
  await go('csv');
  await expect(call(page)).toHaveCount(0);

  // It follows its end once its owner has sent it something.
  await column.getByRole('button', { name: /^Écrire à l’agent/ }).click();
  await column.getByRole('textbox').fill('Continue');
  await column.getByRole('button', { name: /^Envoyer/ }).click();
  await expect(column.locator('.foot')).not.toContainText('Continue');
  await expect.poll(left).toBe(0);
  await comes();
  await press(later(page), () => expect(call(page)).toHaveCount(0, { timeout: 500 }));
  chat.stream.push({ thread: agent.id, id: 'next', source: 'agent', at: now, text: `${lined(30)}\n\nLa suite.` });
  await poll(page);
  await expect(column).toContainText('La suite.');
  await expect.poll(left).toBe(0);
});

test('The page of an agent and the sheet of an order that are kept out of sight are not drawn again by a card', { tag: '@flow' }, async ({ page }) => {
  /** Counts the components that React draws in such a page, as its own tools do. */
  await page.addInitScript(() => {
    interface Fiber { tag: number; flags: number; stateNode: unknown; child: Fiber | null; sibling: Fiber | null; alternate: Fiber | null }
    const drawn: string[] = [];
    const within = (fiber: Fiber | null): Element | undefined => (fiber?.stateNode instanceof Element ? fiber.stateNode : fiber ? within(fiber.child) : undefined);
    const visit = (fiber: Fiber) => {
      const first = [0, 11, 15].includes(fiber.tag) && fiber.flags & 1 && within(fiber);
      const kept = first && first.parentElement?.closest<HTMLElement>('[data-part=subject], [data-part=sheet]');
      if (kept && !kept.getClientRects().length) drawn.push(`${kept.dataset.part}: ${first.textContent!.slice(0, 40)}`);
      if (fiber.alternate?.child !== fiber.child) for (let one = fiber.child; one; one = one.sibling) visit(one);
    };
    const onCommitFiberRoot = (_: number, root: { current: Fiber }) => visit(root.current);
    const tools = { supportsFiber: true, inject: () => 1, checkDCE() {}, onCommitFiberRoot, onCommitFiberUnmount() {}, onPostCommitFiberRoot() {} };
    Object.assign(window, { drawn, __REACT_DEVTOOLS_GLOBAL_HOOK__: tools });
  });
  /** What is out of sight is drawn after all the rest. */
  const drawn = (kept: string) =>
    page.evaluate(async (kept) => {
      for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
      return (window as unknown as { drawn: string[] }).drawn.filter((one) => one.startsWith(kept));
    }, kept);
  const { wait } = await busy(page, { subjects: [{ ...search }, nora, { ...search, id: 't5', agent: 'Lou', slug: 'page-des-tarifs', pr: null }] });
  await expect(page.locator('[data-part=sheet]')).toHaveCount(2);
  const calls = async (kept: string) => {
    const before = (await drawn(kept)).length;
    expect(before, 'the hidden one was drawn when it left').toBeGreaterThan(0);
    await later(page).press('Enter');
    await expect(call(page)).toHaveCount(0);
    expect((await drawn(kept)).slice(before)).toEqual([]);
  };
  await wait('mail');
  await expect(sheet(page).locator(call(page))).toHaveCount(1);
  await expect(call(page), 'only one of them has it').toHaveCount(1);
  await calls('sheet');
  for (const name of ['Filtres de recherche', 'Page des tarifs']) {
    await place(page, 'Aujourd’hui').click();
    await row(page, name).click();
    await expect(lit(page)).toContainText(name);
  }
  await expect(page.locator('[data-part=subject]')).toHaveCount(2);
  await wait('csv');
  await expect(page.locator('[data-part=subject]:visible').locator(call(page))).toHaveCount(1);
  await calls('subject');
});

/** What moves the card, and the picture of it that leaves: from where, to where, for how long and on which curve. */
const moves = async (page: Page) => {
  await page.addInitScript(() => {
    const moves: unknown[] = [];
    Object.assign(window, { moves });
    const { animate } = Element.prototype;
    Element.prototype.animate = function (frames, how) {
      const move = animate.call(this, frames, how);
      if (this.matches('[data-part=call]')) {
        const { duration, easing } = move.effect!.getTiming();
        moves.push({ frames, duration, easing, picture: (this as HTMLElement).inert, clear: getComputedStyle(this).opacity });
      }
      return move;
    };
  });
  return () => page.evaluate(() => (window as unknown as { moves: unknown[] }).moves);
};
for (const reducedMotion of ['no-preference', 'reduce'] as const)
  test(reducedMotion === 'reduce' ? 'With less motion the card is there at once, and leaves at once' : 'The card rises once, opaque, and fades as one puts it off. The one after it takes its place as it stands', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    const read = await moves(page);
    const { wait } = await busy(page);
    await wait('csv');
    await expect(call(page)).toHaveCount(1);
    const rises = { frames: [{ translate: '0 0.5rem' }, {}], duration: 180, easing: 'cubic-bezier(0.2, 0.7, 0.2, 1)', picture: false, clear: '1' };
    expect(await read()).toEqual(reducedMotion === 'reduce' ? [] : [rises]);
    await wait('mail');
    await expect(call(page)).toContainText('et 1 autre');
    await visit(page, 'Mes PR');
    await expect(page.locator('.call-row').locator(call(page))).toHaveCount(1);
    await later(page).press('Enter');
    await expect(call(page)).toHaveAccessibleName(/^Notifications/);
    expect(await read()).toHaveLength(reducedMotion === 'reduce' ? 0 : 1);
    await later(page).press('Enter');
    await expect(page.locator('.call-row')).toHaveCount(0);
    await expect(call(page)).toHaveCount(0);
    expect((await read()).slice(1)).toEqual(reducedMotion === 'reduce' ? [] : [{ frames: { opacity: [1, 0] }, duration: 120, easing: 'cubic-bezier(0.4, 0, 1, 1)', picture: true, clear: '1' }]);
  });

for (const colorScheme of ['light', 'dark'] as const)
  test(`Every word and every mark of the card stands out from its ground in ${colorScheme}, and it keeps the shapes of the app`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const { wait } = await busy(page);
    await visit(page, 'Fleet');
    await wait('csv', 'mail');
    await expect(call(page)).toHaveCount(1);
    expect(await shapes(page)).toEqual([]);
    const read = () => call(page).evaluate((card) => {
      const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
      const probe = card.appendChild(document.createElement('i'));
      const colorOf = (color: string) => ((probe.style.color = color), getComputedStyle(probe).color);
      const paint = (...colors: string[]) => {
        for (const color of colors) {
          canvas.fillStyle = color;
          canvas.fillRect(0, 0, 1, 1);
        }
        return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
      };
      const light = (rgb: number[]) =>
        rgb.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
      const ratio = (a: number[], b: number[]) => {
        const [low, high] = [light(a), light(b)].sort((x, y) => x - y);
        return (high + 0.05) / (low + 0.05);
      };
      const ground = [card, card.querySelector('[data-part=call-open]')!].map((el) => getComputedStyle(el).backgroundColor);
      const toCome = colorOf('var(--rest)');
      const words = [...card.querySelectorAll('span')].filter((el) => el.getClientRects().length && [...el.childNodes].some(({ nodeType }) => nodeType === 3));
      const marks = [...card.querySelectorAll('svg *')].flatMap((el) => [getComputedStyle(el).fill, getComputedStyle(el).stroke]).filter((color) => color !== 'none' && color !== toCome);
      probe.remove();
      return {
        opaque: !/^rgba|\//.test(ground[0]),
        ground: paint(...ground),
        words: Math.min(...words.map((el) => ratio(paint(...ground), paint(...ground, getComputedStyle(el).color)))),
        marks: Math.min(...marks.map((color) => ratio(paint(...ground), paint(...ground, color)))),
      };
    });
    const rest = await read();
    await opens(page).hover();
    const pointed = await read();
    expect(rest.opaque).toBe(true);
    expect(pointed.ground).not.toEqual(rest.ground);
    for (const { words, marks } of [rest, pointed]) {
      expect(words).toBeGreaterThanOrEqual(4.5);
      expect(marks).toBeGreaterThanOrEqual(3);
    }
  });

test('Two agents waiting on the pull request on screen neither call with a card', { tag: '@flow' }, async ({ page }) => {
  const shared = { number: 42, url: 'https://github.com/atelier/portail/pull/42', state: 'OPEN' as const, title: 'Affiner les droits', repo: 'atelier/portail', head: '1eea25e8'.repeat(5) };
  let blocked = false;
  await day(page, {
    today: true,
    subjects: [
      { ...search, id: 't1', agent: 'Nora', slug: 'filtres-1', pr: shared, pane: { agent: 'Nora', state: 'working', harness: 'Claude' } },
      { ...search, id: 't2', agent: 'Iris', slug: 'filtres-2', pr: shared, pane: { agent: 'Iris', state: 'working', harness: 'Claude' } },
    ],
    adjust(board) {
      board.desktop.personalDetail = true;
      if (!blocked) return;
      for (const m of board.desktop.missions[0].members) {
        if (m.id === 't1' || m.id === 't2') m.pane = { ...m.pane!, state: 'blocked' };
      }
    },
  });
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk] [data-pull="atelier/portail#42"]').first().click();
  await expect(page.getByRole('region', { name: 'Détail GitHub' })).toBeVisible();
  // Both agents begin to wait while their shared PR is on screen.
  blocked = true;
  await poll(page);
  await expect(call(page), 'neither agent on the visible PR calls with a card').toHaveCount(0);
});

test('Opening a machine from the menu waits for its page before an order turns ready', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await pocket(page);
  const orders = [
    one('dark', 'building', 'Thème sombre', { threadId: nora.id }),
    one('csv', 'reviewing', 'Exporter les factures en CSV', goes),
  ];
  const rig = await day(page, {
    subjects: [{ ...search }, nora],
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders }),
  });
  await expect.poll(() => rig.chat.factory.calls.some((q) => 'after' in q)).toBe(true);
  // Slow animation frames mimic a busy runner where the menu closes after the next poll arrives.
  await page.evaluate(() => {
    const raf = window.requestAnimationFrame.bind(window);
    const caf = window.cancelAnimationFrame.bind(window);
    const pending = new Set<number>();
    window.requestAnimationFrame = (cb) => {
      const id = window.setTimeout(() => {
        pending.delete(id);
        raf(cb);
      }, 250);
      pending.add(id);
      return id;
    };
    window.cancelAnimationFrame = (id) => (pending.delete(id) ? clearTimeout(id) : caf(id));
  });
  await machine(page, 'atelier');
  rig.chat.factory.orders = orders.map((order) => (order.id === 'csv' ? { ...order, ...waits } : order));
  await poll(page);
  await expect(call(page)).toHaveCount(1);
});
