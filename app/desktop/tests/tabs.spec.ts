import { expect, test, type Locator, type Page } from '@playwright/test';
import type { FullOrder, OrderPhase } from '../src/factory';
import { beside, day, every, guests, list as third, name, night, now, portal, search, subjects } from './beside';
import { blocks, evidence, order } from './factory';
import { bars, enlarge, goBack, pocket, small, unfit } from './phone';
import { choose, find, here as lit, otherViews, places as bar, poll, shapes, source, visit } from './rig';
import { act, agent, look, other, part, pr, sheet, step, steps, title, worker, works } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

type Setup = Partial<Parameters<typeof day>[1]>;
/** The window as it opens, on the day, with these orders. */
const start = (page: Page, orders: FullOrder[], { prepare, subjects = [], ...setup }: Setup = {}) =>
  day(page, {
    ...setup, subjects, today: true,
    prepare(chat) {
      Object.assign(chat.factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders });
      prepare?.(chat);
    },
  });
const one = (id: string, phase: OrderPhase, title: string, own: Partial<FullOrder> = {}) => order(id, phase, now, { title, project: 'portail', ...own });
const pull = (number: number) => ({ number, url: `https://github.com/atelier/portail/pull/${number}`, weakened: [] });
const stalled = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry <id>`';
/** One that waits for its owner to start it again. */
const halted: Partial<FullOrder> = { who: 'owner', action: stalled, hold: stalled, acts: ['retry'] };

const pane = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui', exact: true });
const row = (page: Page, words: string) => pane(page).locator('[data-item]').filter({ hasText: words });

/** The colour that a ring has at the middle of each of its fifths, from the top: the token which gives it. */
async function fifths(page: Page, ring: Locator) {
  const png = (await ring.screenshot({ scale: 'device' })).toString('base64');
  return page.evaluate(async (png) => {
    const names = ['past', 'rest', 'running', 'attention', 'destructive', 'success', 'input', 'background'];
    const probe = document.body.appendChild(document.createElement('i'));
    const known = names.map((name) => {
      probe.style.color = `var(--${name})`;
      return getComputedStyle(probe).color.match(/\d+/g)!.map(Number);
    });
    probe.remove();
    const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
    const canvas = new OffscreenCanvas(image.width, image.height).getContext('2d')!;
    canvas.drawImage(image, 0, 0);
    const unit = Math.min(image.width, image.height) / 18;
    return Array.from({ length: 5 }, (_, i) => {
      const turn = ((i + 0.5) / 5) * 2 * Math.PI;
      const [x, y] = [image.width / 2 + 7 * unit * Math.sin(turn), image.height / 2 - 7 * unit * Math.cos(turn)];
      const { data } = canvas.getImageData(Math.round(x), Math.round(y), 1, 1);
      const far = known.map((color) => Math.hypot(...color.map((v, i) => v - data[i])));
      return names[far.indexOf(Math.min(...far))];
    });
  }, png);
}

test.describe('ring', () => {
  test.use({ deviceScaleFactor: 4 });

  test('A row of the day shows how far its order is, and whose turn it is', { tag: '@flow' }, async ({ page }) => {
    await start(page, [
      one('plan', 'planning', 'Écrire le plan'),
      one('code', 'building', 'Thème sombre'),
      one('checks', 'checking', 'Importer les contacts', { who: 'github', action: 'checks.required: Tests runs', evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' } }), pr: pull(88) }),
      one('stuck', 'checking', 'Exporter en CSV', { who: 'owner', action: stalled, hold: stalled, pr: pull(93) }),
      one('review', 'reviewing', 'Garder la session', { who: 'fleet', action: 'review.logic: round 1 runs', pr: pull(94) }),
      one('back', 'reviewing', 'Droits des invités', { action: 'its agent mends the change', evidence: evidence({ 'review.logic': blocks('logic', 1) }), pr: pull(95) }),
      one('first', 'ready', 'Corriger la redirection', { who: 'owner', action: 'merge https://github.com/atelier/portail/pull/96 on GitHub', waitsSince: now - 60 * 60_000, pr: pull(96) }),
      one('ready', 'ready', 'Notifications par mail', { who: 'owner', action: 'merge https://github.com/atelier/portail/pull/97 on GitHub', pr: pull(97) }),
    ]);
    const rings: [string, string[]][] = [
      ['Écrire le plan', ['running', 'rest', 'rest', 'rest', 'rest']],
      ['Thème sombre', ['past', 'running', 'rest', 'rest', 'rest']],
      ['Importer les contacts', ['past', 'past', 'input', 'rest', 'rest']],
      ['Exporter en CSV', ['past', 'destructive', 'rest', 'rest', 'rest']],
      ['Garder la session', ['past', 'past', 'past', 'running', 'rest']],
      ['Droits des invités', ['past', 'running', 'rest', 'rest', 'rest']],
      ['Notifications par mail', ['past', 'past', 'past', 'past', 'attention']],
    ];
    for (const colorScheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme });
      for (const [name, drawn] of rings) expect(await fifths(page, row(page, name).locator('> svg')), `${name}, ${colorScheme}`).toEqual(drawn);
      expect(await fifths(page, pane(page).locator('[data-part=lead] svg').first()), colorScheme).toEqual(['past', 'past', 'past', 'past', 'attention']);
    }
  });

  test('A work without an order keeps the mark of its state', { tag: '@flow' }, async ({ page }) => {
    await start(page, [one('code', 'building', 'Thème sombre')], { subjects: [{ ...search }] });
    await expect(row(page, 'Thème sombre').locator('[data-part=ring]')).toHaveCount(1);
    await expect(row(page, 'Filtres de recherche').locator('> svg')).toHaveCount(1);
    await expect(row(page, 'Filtres de recherche').locator('[data-part=ring]')).toHaveCount(0);
  });
});

/** A place of the bar, by its name: the day, a work in hand, or the view that shows. */
const place = (page: Page, name: string) => bar(page).locator('[data-tab]').filter({ hasText: name });
/** The names of the works in hand, in the order of the bar. */
const names = (page: Page) => bar(page).locator('[data-part=tabs] [data-part=tab-name]').allTextContents();
/** Takes these works of the day in hand, and stays on the day. */
async function hold(page: Page, ...works: string[]) {
  for (const work of works) {
    await row(page, work).click();
    await expect(lit(page)).toContainText(work);
    await place(page, 'Aujourd’hui').click();
    await expect(pane(page)).toBeVisible();
  }
}
interface Kept { id: string; name: string; to?: 'order' | 'agent' | 'pull'; thread?: string }
/** Works in hand since another day: what this device kept of them. */
const record = (works: Kept[]) => JSON.stringify(works.map(({ id, name, to = 'order', thread }) => ({
  id: `${to}:${id}`, name,
  ...(to === 'order' ? { order: id, thread, page: { to } }
    : to === 'agent' ? { thread: id, page: { to } }
    : { pr: id.replace(/^\w+/, 'personal'), page: { to, space: id.split(':')[0] } }),
})));
const kept = (page: Page, works: Kept[], on = 'local') =>
  page.addInitScript(([key, text]) => localStorage.setItem(key, text), [`fleet:in-hand:${on}`, record(works)]);
const several = () => [
  one('dark', 'building', 'Thème sombre'),
  one('contacts', 'checking', 'Importer les contacts', { who: 'github', action: 'checks.required: Tests runs', evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' } }), pr: pull(88) }),
  one('session', 'reviewing', 'Garder la session', { who: 'fleet', action: 'review.logic: round 1 runs', pr: pull(94) }),
  one('csv', 'planning', 'Exporter les factures en CSV'),
];
const inUsine = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });
const merge = (number = 97) => one('mail', 'ready', 'Notifications par mail', { who: 'owner', action: `merge https://github.com/atelier/portail/pull/${number} on GitHub`, pr: pull(number) });
/** The cross of a work in hand. */
const cross = (page: Page, name: string) => bar(page).getByRole('button', { name: `Fermer l’onglet ${name}` });
/** What was just closed, and the act that takes it back. */
const told = (page: Page) => page.getByRole('status').filter({ hasText: /onglet fermé|Remis comme avant/ });
const takeBack = (page: Page) => told(page).getByRole('button', { name: 'Annuler' });
/** What this notice hides of the foot of the page and of the bar, or that the window does not show it whole. */
const hides = (page: Page) =>
  told(page).evaluate((el) => {
    const { left, top, right, bottom } = el.firstElementChild!.getBoundingClientRect();
    const under = [...document.querySelectorAll('header, .foot, .foot :is(button, textarea)')].filter((one) => {
      const box = one.getBoundingClientRect();
      return one.checkVisibility({ visibilityProperty: true }) && box.height > 0 && box.left < right && box.right > left && box.top < bottom && box.bottom > top;
    });
    return [...(left < 0 || top < 0 || right > innerWidth || bottom > innerHeight ? ['outside'] : []), ...under.map((one) => one.className)];
  });
/** The names of the places that call their owner. */
const calls = (page: Page) => bar(page).locator('.tab[data-calls] [data-part=tab-name]').allTextContents();

/** How the places of the bar stand, in pixels at the usual size of the text, and what goes wrong with them. */
const shares = (page: Page) =>
  page.getByRole('banner').evaluate((header) => {
    const scale = parseFloat(getComputedStyle(document.documentElement).fontSize) / 16;
    const box = (el: Element) => {
      const { left, right, width } = el.getBoundingClientRect();
      return { name: el.textContent!, left, right, width: width / scale };
    };
    const list = header.querySelector('[data-part=tabs]')!;
    const tabs = [...list.children].map(box);
    const open = header.querySelector('.tab[data-lit]')!;
    const lit = box(open);
    const view = box(list);
    const [day, ...others] = [header.querySelector('.tab')!, list, ...header.querySelectorAll('[data-part=hands] > .tab, [data-part=new-work], [data-part=views], [data-part=find], [data-part=machines]')].map(box);
    /** Whether the words of a button show whole, not at all, or cut. */
    const worded = (part: string) => {
      const button = header.querySelector(`[data-part=${part}]`)!;
      const [words, own] = [button.querySelector('span')!, button].map((el) => el.getBoundingClientRect());
      return words.width > 0 && (words.right <= own.right ? true : words.left < own.right - 12 ? 'cut' : false);
    };
    const [words, views] = [worded('new-work'), worded('views')];
    const names = (all: typeof tabs) => all.map(({ name, width }) => `${name} ${Math.round(width)}`);
    return {
      smallest: Math.min(...tabs.map(({ width }) => width)),
      largest: Math.max(...tabs.filter(({ left }) => left !== lit.left).map(({ width }) => width)),
      narrow: names([...tabs.filter(({ width }) => width < 135.9), ...(lit.width < 183.9 ? [lit] : [])]),
      wide: names(tabs.filter(({ width }) => width > 340.1)),
      over: [...names(tabs.slice(1).filter(({ left }, i) => left < tabs[i].right - 0.5)), ...names(others.filter(({ left }, i) => left < (others[i - 1] ?? day).right - 0.5))],
      outside: names([...others.filter(({ right }) => right > innerWidth), ...(list.contains(open) && (lit.left < view.left - 0.5 || lit.right > view.right + 0.5) ? [lit] : [])]),
      cut: [words, views].filter((shows) => shows === 'cut'),
      words,
      views,
      scrolls: list.scrollWidth > list.clientWidth + 1,
    };
  });

/** The marks under 3:1 on the ground of their place, and the words under 4.5:1, as they are drawn. The line to come never stands without its bead. */
const faded = (page: Page) =>
  bar(page).evaluate((nav) => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    const paint = (colors: string[]) => {
      canvas.clearRect(0, 0, 1, 1);
      for (const color of colors) {
        canvas.fillStyle = color;
        canvas.fillRect(0, 0, 1, 1);
      }
      return [...canvas.getImageData(0, 0, 1, 1).data].slice(0, 3);
    };
    const light = (rgb: number[]) =>
      rgb.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
    const rest = document.body.appendChild(document.createElement('i'));
    rest.style.color = 'var(--rest)';
    const toCome = getComputedStyle(rest).color;
    rest.remove();
    return [...nav.querySelectorAll<HTMLElement>('.tab')].flatMap((tab) => {
      const under: string[] = [];
      for (let el: Element | null = tab; el; el = el.parentElement) under.unshift(getComputedStyle(el).backgroundColor);
      const ground = light(paint(under));
      const shapes = [...tab.querySelectorAll('svg *')].flatMap((el) => {
        const { fill, stroke } = getComputedStyle(el);
        return [fill, stroke].filter((color) => color !== 'none' && color !== toCome).map((color) => ({ what: `${el.tagName} ${color}`, color, least: 3 }));
      });
      const words = [...tab.querySelectorAll('span')].map((el) => ({ what: el.textContent!, color: getComputedStyle(el).color, least: 4.5 }));
      return [...shapes, ...words].flatMap(({ what, color, least }) => {
        const [low, high] = [ground, light(paint([...under, color]))].sort((a, b) => a - b);
        const ratio = (high + 0.05) / (low + 0.05);
        return ratio < least ? [`${tab.textContent}: ${what} ${ratio.toFixed(2)}`] : [];
      });
    });
  });

test('A launch read in the background leaves the active agent tab alone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { chat } = await start(page, [], { subjects: [{ ...search }], prepare: ({ factory }) => void (factory.expects = true) });
  await row(page, 'Filtres de recherche').click();
  await expect(name(page)).toHaveText('Nora');
  let read = () => {};
  const held = new Promise<void>((done) => (read = done));
  const { handle } = chat.factory;
  chat.factory.handle = async (q) => {
    await held;
    return handle(q);
  };
  await page.keyboard.press('n');
  await page.getByRole('textbox', { name: 'Demande' }).fill('Trier la liste de portail');
  await page.keyboard.press('Control+Enter');
  await expect(page.getByText('Lecture de l’ordre…')).toBeVisible();
  await place(page, 'Filtres de recherche').click();
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.fill('La suite');
  await expect(field).toBeFocused();
  await expect(lit(page)).toContainText('Filtres de recherche');
  read();
  await expect(page.locator('[data-part=factory] [data-order]')).toHaveCount(1);
  await expect(lit(page)).toContainText('Filtres de recherche');
  await expect(field).toBeFocused();
});

/** The page that one left is drawn again once the browser has the time: what it reads meanwhile moves nobody. */
test('A launch read before the page that was left is drawn again leaves the work where one writes', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() => {
    const post = MessagePort.prototype.postMessage;
    const held: (() => void)[] = [];
    let holds = false;
    MessagePort.prototype.postMessage = function (...args: unknown[]) {
      const goes = () => Reflect.apply(post, this, args);
      if (holds) held.push(goes);
      else goes();
    };
    addEventListener('test:hold', () => (holds = true));
    addEventListener('test:free', () => {
      holds = false;
      for (const goes of held.splice(0)) goes();
    });
  });
  const { chat } = await start(page, [], { subjects: [{ ...search }], prepare: ({ factory }) => void (factory.expects = true) });
  await row(page, 'Filtres de recherche').click();
  await expect(name(page)).toHaveText('Nora');
  let read = () => {};
  const held = new Promise<void>((done) => (read = done));
  let answered = 0;
  const { handle } = chat.factory;
  chat.factory.handle = async (q) => {
    await held;
    answered += 1;
    return handle(q);
  };
  await page.keyboard.press('n');
  await page.getByRole('textbox', { name: 'Demande' }).fill('Trier la liste de portail');
  await page.keyboard.press('Control+Enter');
  await expect(page.getByText('Lecture de l’ordre…')).toBeVisible();
  await page.evaluate(() => void dispatchEvent(new Event('test:hold')));
  await place(page, 'Filtres de recherche').evaluate((tab: HTMLElement) => tab.click());
  await expect(lit(page)).toContainText('Filtres de recherche');
  const field = page.getByRole('textbox', { name: 'Message à Fleet' });
  await field.evaluate((box: HTMLElement) => box.focus());
  read();
  await expect.poll(() => answered).toBeGreaterThan(0);
  await page.evaluate(() => new Promise((done) => setTimeout(done, 200)));
  await page.evaluate(() => void dispatchEvent(new Event('test:free')));
  await expect(page.locator('[data-part=factory] [data-order]')).toHaveCount(1);
  await expect(lit(page)).toContainText('Filtres de recherche');
  await expect(field).toBeFocused();
});

test.describe('bar', () => {
  test('A work that one opens stays in hand, where it was opened', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await expect(lit(page)).toHaveText('Aujourd’hui4 pour toi');
    await row(page, 'Thème sombre').click();
    await expect(lit(page)).toHaveText('Thème sombreÉcrit le code');
    await expect(sheet(page).getByRole('article', { name: 'Thème sombre' })).toBeVisible();

    await place(page, 'Aujourd’hui').click();
    await expect(lit(page)).toHaveText('Aujourd’hui4 pour toi');
    await expect(pane(page)).toBeVisible();
    await hold(page, 'Garder la session', 'Importer les contacts');
    expect(await names(page)).toEqual(['Thème sombre', 'Garder la session', 'Importer les contacts']);

    await place(page, 'Garder la session').click();
    await expect(lit(page)).toHaveText('Garder la sessionEn relecture');
    await expect(sheet(page).getByRole('article', { name: 'Garder la session' })).toBeVisible();
    await place(page, 'Thème sombre').click();
    await expect(sheet(page).getByRole('article', { name: 'Thème sombre' })).toBeVisible();
    // Opened again from the day, it has the tab that it had.
    await place(page, 'Aujourd’hui').click();
    await hold(page, 'Garder la session');
    expect(await names(page)).toEqual(['Thème sombre', 'Garder la session', 'Importer les contacts']);
  });

  test('It is still in hand the next time that the window opens, on the day', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    await row(page, 'Importer les contacts').click();
    await page.reload();
    await expect(lit(page)).toContainText('Aujourd’hui');
    await expect.poll(() => names(page)).toEqual(['Thème sombre', 'Garder la session', 'Importer les contacts']);
    await expect(place(page, 'Garder la session')).toHaveText('Garder la sessionEn relecture');
  });

  test('A place never changes by itself', { tag: '@flow' }, async ({ page }) => {
    // The bar is full: a place that took its width from its words would push the others.
    await page.setViewportSize({ width: 1280, height: 800 });
    const { chat } = await start(page, [...several(), one('guide', 'building', 'Guide')]);
    await hold(page, 'Thème sombre', 'Importer les contacts', 'Garder la session', 'Exporter les factures', 'Guide');
    await place(page, 'Importer les contacts').click();
    await page.evaluate(() => document.fonts.ready);
    const places = () => bar(page).locator('.tab').evaluateAll((all) => all.map((el) => [el.getBoundingClientRect().left, el.getBoundingClientRect().width]));
    const before = await places();

    chat.factory.orders = [
      one('session', 'ready', 'Garder la session', { who: 'owner', action: 'merge https://github.com/atelier/portail/pull/94 on GitHub', pr: pull(94) }),
      one('csv', 'building', 'Exporter les factures en CSV'),
      one('contacts', 'reviewing', 'Importer les contacts', { who: 'fleet', action: 'review.logic: round 1 runs', pr: pull(88) }),
      one('dark', 'checking', 'Thème sombre', { who: 'owner', action: stalled, hold: stalled, pr: pull(93) }),
      { ...merge(), id: 'guide', title: 'Guide' },
    ];
    await expect(place(page, 'Guide')).toContainText('Prêt à fusionner');
    await expect(place(page, 'Garder la session')).toContainText('Prêt');
    await expect(place(page, 'Thème sombre')).toContainText('Bloqué');
    await expect(place(page, 'Importer les contacts')).toContainText('En relecture');
    expect(await names(page)).toEqual(['Thème sombre', 'Importer les contacts', 'Garder la session', 'Exporter les factures en CSV', 'Guide']);
    expect(await places()).toEqual(before);
  });

  test('Its width comes from its name, however long the words that Fleet gives of it', { tag: '@flow' }, async ({ page }) => {
    const { subjects } = await start(page, several(), { subjects: [{ ...search }] });
    await hold(page, 'Filtres de recherche', 'Thème sombre');
    await page.evaluate(() => document.fonts.ready);
    const width = () => bar(page).locator('.tab').nth(1).evaluate((el) => el.getBoundingClientRect().width);
    const before = await width();
    subjects[0].base = '#240 · Waiting for the whole design team to look at it again';
    await poll(page);
    await expect(place(page, 'Filtres de recherche')).toContainText('design team');
    expect(await width()).toBe(before);
  });

  for (const width of [2200, 1440, 1280, 1024])
    test(`At ${width} px the works share the room that the day and the tools leave`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      const works = Array.from({ length: 40 }, (_, i) => one(`w${i}`, 'building', i % 4 === 1 ? `Reprendre la page des factures et tous ses filtres ${i}` : `Travail ${i}`));
      await start(page, works);
      for (const n of [1, 3, 6, 40]) {
        const own = works.slice(0, n).map(({ id, title }) => ({ id, name: title! }));
        await page.evaluate((text) => localStorage.setItem('fleet:in-hand:local', text), record(own));
        await page.reload();
        await expect.poll(() => names(page)).toEqual(own.map(({ name }) => name));
        const at = own[Math.floor(n / 2)].name;
        // A press by hand would bring it into view first.
        await place(page, at).last().dispatchEvent('click');
        await expect(lit(page)).toContainText(at);
        await page.evaluate(() => document.fonts.ready);
        /** The other views give their words up before a work loses any width, then a new work does, then the list scrolls. */
        const fair = async (said: string) => {
          await expect.poll(() => shares(page), said).toMatchObject({ narrow: [], wide: [], over: [], outside: [], cut: [] });
          const { smallest, largest, words, views, scrolls } = await shares(page);
          if (views) expect(smallest, said).toBeGreaterThanOrEqual(223.9);
          if (words) expect(smallest, said).toBeGreaterThanOrEqual(175.9);
          if (scrolls) expect(largest, said).toBeCloseTo(136, 0);
          return { words, scrolls };
        };
        const { words, scrolls } = await fair(`${n} at ${width} px`);
        if (n < 4) expect(words, `${n} at ${width} px`).toBe(true);
        expect(scrolls, `${n} at ${width} px`).toBe(n === 40 || (n === 6 && width < 1440));
        await page.keyboard.press('p');
        await expect(lit(page)).toContainText('Mes PR');
        expect((await fair(`${n} and a view at ${width} px`)).scrolls, `${n} and a view at ${width} px`).toBe(n === 40 || (n === 6 && width < 2200));
      }
    });

  test('The work that opens stands in the middle of a list that goes on', { tag: '@flow' }, async ({ page }) => {
    const works = Array.from({ length: 40 }, (_, i) => one(`w${i}`, 'building', `Travail ${i}`));
    await kept(page, works.map(({ id, title }) => ({ id, name: title! })));
    await start(page, works);
    const off = () =>
      lit(page).evaluate((el) => {
        const [tab, list] = [el, el.closest('[data-part=tabs]')!].map((el) => el.getBoundingClientRect());
        return Math.abs(tab.left + tab.width / 2 - list.left - list.width / 2);
      });
    for (const name of ['Travail 20', 'Travail 12']) {
      // A press by hand would bring it into view first.
      await place(page, name).dispatchEvent('click');
      await expect(lit(page)).toContainText(name);
      await expect.poll(off, name).toBeLessThanOrEqual(1);
    }
  });

  test('A work that leaves the reading stays in hand until one closes it, and says so', { tag: '@flow' }, async ({ page }) => {
    const [dark, contacts, session, csv] = several();
    const { chat } = await start(page, [dark, contacts, session, csv]);
    await hold(page, 'Thème sombre', 'Garder la session', 'Exporter les factures');
    chat.factory.orders = [contacts, one('session', 'delivered', 'Garder la session'), csv];
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombreIntrouvable');
    await expect(place(page, 'Garder la session')).toHaveText('Garder la sessionFusionné');
    // Later the daemon no longer gives an order that was merged. It is not lost.
    chat.factory.orders = [contacts, csv];
    await poll(page);
    await page.reload();
    await expect(place(page, 'Exporter les factures')).toContainText('Écrit le plan');
    await expect(place(page, 'Garder la session')).toHaveText('Garder la sessionFusionné');
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombreIntrouvable');
    expect(await names(page)).toEqual(['Thème sombre', 'Garder la session', 'Exporter les factures en CSV']);
    await cross(page, 'Thème sombre').click();
    expect(await names(page)).toEqual(['Garder la session', 'Exporter les factures en CSV']);
    await expect(pane(page)).toBeVisible();
  });

  test('While the orders are read a work in hand is not lost, and its agent does not speak for it', { tag: '@flow' }, async ({ page }) => {
    const { holdRequest } = await start(page, [one('dark', 'building', 'Thème sombre', { threadId: search.id })], { subjects: [{ ...search }] });
    await hold(page, 'Thème sombre');
    const orders = holdRequest('orders');
    await page.reload();
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombrelecture…');
    await expect(place(page, 'Aujourd’hui')).toHaveText('Aujourd’huilecture…');
    orders.pass();
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombreÉcrit le code');
  });

  test('Once nothing is read any more each place says the hour of what it knew', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'dark', name: 'Thème sombre' }, { id: 'mail', name: 'Notifications par mail' }]);
    const { state } = await start(page, [...several(), merge()]);
    await expect(place(page, 'Aujourd’hui')).toHaveText('Aujourd’hui5 pour toi');
    state.offline = true;
    await poll(page);
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombreétat de 08:45');
    await expect(place(page, 'Notifications par mail')).toHaveText('Notifications par mailPrêt à 08:45');
    await expect(place(page, 'Aujourd’hui')).toHaveText('Aujourd’huiétat de 08:45');
    await expect(place(page, 'Thème sombre').locator('[data-part=ring]')).toHaveAttribute('data-tone', 'resting');
    state.offline = false;
    await poll(page);
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombreÉcrit le code');
  });

  test('Orders that are read no more say the hour of what they knew, and speak for no other work', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'mail', name: 'Notifications par mail' }, { id: search.id, name: 'Filtres de recherche', to: 'agent' }]);
    const { chat } = await start(page, [...several(), merge()], { subjects: [{ ...search }] });
    await expect(place(page, 'Notifications par mail')).toHaveText('Notifications par mailPrêt à fusionner');
    const agent = (await place(page, 'Filtres de recherche').textContent())!;
    Object.assign(chat.factory, { failure: 'timeout', orders: several() });
    await expect(place(page, 'Notifications par mail')).toHaveText('Notifications par mailPrêt à 08:45');
    await expect(place(page, 'Filtres de recherche')).toHaveText(agent);
  });

  test('A message that one wrote and did not send is told on its tab while one is elsewhere', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), { subjects: [{ ...search }] });
    await row(page, 'Filtres de recherche').click();
    const own = place(page, 'Filtres de recherche').locator('[data-part=tab-word]');
    const usual = await own.textContent();
    const field = beside(page).getByRole('textbox');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await field.fill('Une moitié de phrase');
    await expect(own).toHaveText(usual!);
    await place(page, 'Aujourd’hui').click();
    await expect(own).toHaveText('Brouillon');
    await expect(place(page, 'Filtres de recherche')).toHaveAttribute('title', /Ton message n’est pas encore envoyé/);
    await page.reload();
    await expect(own).toHaveText('Brouillon');
    await place(page, 'Filtres de recherche').click();
    await expect(own).toHaveText(usual!);
    await beside(page).getByRole('button', { name: 'Écrire à l’agent : Une moitié de phrase' }).click();
    await expect(field).toHaveValue('Une moitié de phrase');
    await field.fill('');
    await place(page, 'Aujourd’hui').click();
    await expect(own).toHaveText(usual!);
  });

  test('When Fleet shows the same agent the field speaks for its own draft', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: search.id, name: 'Filtres de recherche', to: 'agent' }]);
    await start(page, several(), { subjects: [{ ...search }] });
    await visit(page, 'Fleet');
    await expect(name(page)).toHaveText('Nora');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await beside(page).getByRole('textbox').fill('Pense aussi au tri.');
    await poll(page);
    const tab = place(page, 'Filtres de recherche');
    await expect(tab).toContainText('Attend une relecture');
    await place(page, 'Aujourd’hui').click();
    await expect(tab).toContainText('Brouillon');
    await visit(page, 'Fleet');
    await expect(name(page)).toHaveText('Nora');
    await expect(tab).toContainText('Attend une relecture');
  });

  test('Only what follows a message on its way is a draft', { tag: '@flow' }, async ({ page }) => {
    const rig = await start(page, several(), { subjects: [{ ...search }] });
    const tab = place(page, 'Filtres de recherche');
    await row(page, 'Filtres de recherche').click();
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    const field = beside(page).getByRole('textbox');
    await field.fill('Vérifie les filtres');
    const pending = rig.holdRequest('agent-message');
    await field.press('Enter');
    await expect(field).toHaveValue('');
    await place(page, 'Aujourd’hui').click();
    await expect(tab).toContainText('Attend une relecture');
    await tab.click();
    await field.fill('Et le tri');
    await place(page, 'Aujourd’hui').click();
    await expect(tab).toContainText('Brouillon');
    pending.pass();
  });

  test('A hidden order keeps its next draft when the receipt arrives', { tag: '@flow' }, async ({ page }) => {
    const orders = [one('dark', 'building', 'Thème sombre'), one('filters', 'building', 'Filtres', { threadId: search.id })];
    const rig = await start(page, orders, { subjects: [{ ...search }] });
    await hold(page, 'Thème sombre');
    await row(page, 'Filtres').click();
    const field = agent(page).getByRole('textbox');
    await field.fill('Vérifie les filtres');
    const pending = rig.holdRequest('agent-message');
    await field.press('Enter');
    await expect.poll(pending.waiting).toBe(true);
    await expect(field).toHaveValue('');
    await field.fill('Et le tri');
    await place(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.endsWith(':next:draft')))).toBe(true);
    pending.pass();
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).some((key) => key.endsWith(':pending')))).toBe(false);
    await place(page, 'Aujourd’hui').click();
    await expect(pane(page)).toBeVisible();
    await expect(place(page, 'Filtres')).toContainText('Brouillon');
    await place(page, 'Filtres').click();
    await expect(field).toHaveValue('Et le tri');
  });

  test('Another computer has its own works in hand: nothing of this one is written there', { tag: '@flow' }, async ({ page }) => {
    // Here this pull request has an agent, and the name of what it works on.
    await kept(page, [{ id: 'personal:atelier/portail#240', name: 'Trier les résultats', to: 'pull' }], 'macbook-work');
    const { holdRequest } = await start(page, several(), { subjects: [{ ...search }] });
    await hold(page, 'Thème sombre');
    const there = () => page.evaluate(() => localStorage.getItem('fleet:in-hand:macbook-work'));
    const before = await there();
    const snapshot = holdRequest('snapshot');
    await choose(page, 'macbook-work');
    // Both the day and the Chief can still be present while the source changes.
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(['Connexion à macbook-work…']);
    expect(await there()).toBe(before);
    snapshot.pass();
    await expect.poll(() => names(page)).toEqual(['Filtres de recherche']);
  });

  test('A work that begins to wait elsewhere calls until one opens it, or comes back to the day', { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await start(page, several());
    const waits = (at: number) => (chat.factory.orders = chat.factory.orders.map((order, i) => (i === at ? { ...order, ...merge(), id: order.id, title: order.title } : order)));
    await hold(page, 'Thème sombre', 'Garder la session');
    await place(page, 'Thème sombre').click();
    expect(await calls(page)).toEqual([]);
    waits(2);
    await expect.poll(() => calls(page)).toEqual(['Garder la session']);
    await expect(place(page, 'Garder la session')).toHaveText('Garder la sessionPrêt à fusionner');
    await place(page, 'Garder la session').click();
    await expect.poll(() => calls(page)).toEqual([]);
    await place(page, 'Thème sombre').click();
    expect(await calls(page)).toEqual([]);

    // The one that shows is under the eyes of its owner. One without a place calls from the day.
    waits(0);
    await expect(place(page, 'Thème sombre')).toHaveText('Thème sombrePrêt à fusionner');
    expect(await calls(page)).toEqual([]);
    waits(3);
    await expect.poll(() => calls(page)).toEqual(['Aujourd’hui']);
    await place(page, 'Aujourd’hui').click();
    await expect.poll(() => calls(page)).toEqual([]);
    await place(page, 'Thème sombre').click();
    await expect(lit(page)).toContainText('Thème sombre');
    expect(await calls(page)).toEqual([]);

    // What waits when the window opens calls for nothing, even read once its owner is elsewhere.
    const orders = holdRequest('orders');
    await page.reload();
    await place(page, 'Thème sombre').click();
    await expect(lit(page)).toHaveText('Thème sombrelecture…');
    orders.pass();
    await expect(place(page, 'Garder la session')).toContainText('Prêt à fusionner');
    expect(await calls(page)).toEqual([]);
  });

  for (const colorScheme of ['light', 'dark'] as const)
    test(`Every mark and every word of the bar stands out from its ground in ${colorScheme}, the lit one and one that calls too`, { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      const works = [
        one('code', 'building', 'Thème sombre'),
        one('checks', 'checking', 'Importer les contacts', { who: 'github', action: 'checks.required: Tests runs', evidence: evidence({ 'checks.required': { state: 'waiting', why: 'Tests runs' } }), pr: pull(88) }),
        one('stuck', 'checking', 'Exporter en CSV', { who: 'owner', action: stalled, hold: stalled, pr: pull(93) }),
        merge(),
        one('over', 'delivered', 'Garder la session'),
      ];
      await kept(page, works.map(({ id, title }) => ({ id, name: title! })));
      const { chat } = await start(page, works, { subjects: [{ ...search }] });
      await row(page, 'Filtres de recherche').click();
      for (const { title } of works) {
        await place(page, title!).click();
        await expect(lit(page)).toContainText(title!);
        expect(await faded(page), title!).toEqual([]);
      }
      await place(page, 'Notifications par mail').click();
      chat.factory.orders = works.map((order) => (order.id === 'code' ? { ...order, ...merge(97), id: 'code', title: order.title } : order));
      await expect.poll(() => calls(page)).toEqual(['Thème sombre']);
      expect(await faded(page), 'calls').toEqual([]);
    });

  test('A page that is no work has its own place after them, and its cross leads back to the day', { tag: '@flow' }, async ({ page }) => {
    await start(page, [...several(), merge()]);
    await hold(page, 'Thème sombre', 'Garder la session');
    await visit(page, 'Usine');
    await expect(lit(page)).toHaveText('Usine1 pour toi');
    expect(await bar(page).locator('[data-part=tab-name]').allTextContents()).toEqual(['Aujourd’hui', 'Thème sombre', 'Garder la session', 'Usine']);
    await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
    await expect(lit(page)).toHaveText('Nouveau travailpas encore lancé');
    await expect(bar(page).getByRole('button', { name: 'Nouveau travail', exact: true })).toHaveCount(0);
    await bar(page).getByRole('button', { name: 'Fermer, revenir à la journée' }).click();
    await expect(pane(page)).toBeVisible();
    await expect(lit(page)).toContainText('Aujourd’hui');
    expect(await names(page)).toEqual(['Thème sombre', 'Garder la session']);
  });

  test('The keys that go over the orders of Usine take none in hand, the one that opens them does', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Garder la session');
    await visit(page, 'Usine');
    const rows = inUsine(page).locator('[data-order] [data-item]');
    await expect(rows.first()).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('j');
    await expect(rows.nth(2)).toBeFocused();
    await expect(lit(page)).toContainText('Usine');
    expect(await names(page)).toEqual(['Garder la session']);
    await inUsine(page).locator('[data-order=csv] [data-item]').press('ArrowRight');
    await expect(title(page)).toHaveText('Exporter les factures en CSV');
    await expect(lit(page)).toContainText('Exporter les factures en CSV');
    expect(await names(page)).toEqual(['Garder la session', 'Exporter les factures en CSV']);
    await place(page, 'Garder la session').click();
    await expect(title(page)).toHaveText('Garder la session');
    await expect(lit(page)).toContainText('Garder la session');
  });

  test('The step that one reads there is kept with the place of its order', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre');
    await row(page, 'Garder la session').click();
    await expect(step(page, 'Changement')).toHaveAttribute('aria-current', 'true');
    await step(page, 'Contrôles').click();
    await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
    await place(page, 'Thème sombre').click();
    await expect(step(page, 'Changement')).toHaveAttribute('aria-current', 'true');
    await place(page, 'Garder la session').click();
    await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
  });

  test('The part that one reads of an order waits while one reads its agent', { tag: '@flow' }, async ({ page }) => {
    const [dark, ...others] = several();
    await start(page, [{ ...dark, threadId: search.id }, ...others], { subjects: [{ ...search }] });
    await hold(page, 'Garder la session');
    await row(page, 'Thème sombre').click();
    const checks = step(page, 'Contrôles');
    await checks.click();
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await page.keyboard.press('Escape');
    await expect(checks).toHaveAttribute('aria-current', 'true');
    await place(page, 'Garder la session').click();
    await expect(checks).not.toHaveAttribute('aria-current');
    await place(page, 'Thème sombre').click();
    await expect(checks).toHaveAttribute('aria-current', 'true');
  });

  test('Two works that one launches before the next reading both start', { tag: '@flow' }, async ({ page }) => {
    const { holdRequest } = await start(page, several());
    holdRequest('orders');
    const asked = ['Relire le guide', 'Traduire la page'];
    for (const asks of asked) {
      await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
      const form = inUsine(page).getByRole('form', { name: 'Nouveau travail' });
      await form.getByLabel('Demande').fill(asks);
      await form.getByRole('button', { name: 'Lancer sur portail' }).click();
      await expect(lit(page)).toHaveText(`${asks}Démarre`);
    }
    for (const asks of asked) await expect(place(page, asks)).toHaveText(`${asks}Démarre`);
  });

  test('An order that one launches is in hand at once, under its name', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    const { holdRequest, chat } = await start(page, several());
    await hold(page, 'Thème sombre');
    await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
    const form = inUsine(page).getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Relire le guide de mise en route');
    const orders = holdRequest('orders');
    await form.getByRole('button', { name: 'Lancer sur portail' }).click();
    await expect(lit(page)).toHaveText('Relire le guide de mise en routeDémarre');
    await expect(lit(page).locator('svg')).toHaveCSS('animation-name', 'none');
    expect(await names(page)).toEqual(['Thème sombre', 'Relire le guide de mise en route']);
    orders.pass();
    await expect(title(page)).toHaveText('Relire le guide de mise en route');
    await expect(title(page)).toBeFocused();
    chat.factory.orders = several();
    await expect(place(page, 'Relire le guide')).toContainText('Introuvable');
  });

  for (const elsewhere of ['another view', 'another order'] as const)
    test(`An order that starts once one reads ${elsewhere} is in hand, and takes nobody away`, { tag: '@flow' }, async ({ page }) => {
      const { holdRequest } = await start(page, several());
      await hold(page, 'Thème sombre');
      await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
      const form = inUsine(page).getByRole('form', { name: 'Nouveau travail' });
      await form.getByLabel('Demande').fill('Relire le guide de mise en route');
      const act = holdRequest('order');
      await form.getByRole('button', { name: 'Lancer sur portail' }).click();
      await expect.poll(act.waiting).toBe(true);
      if (elsewhere === 'another view') await visit(page, 'Mes PR');
      else {
        await inUsine(page).getByRole('button', { name: 'En cours' }).click();
        await look(page, 'Garder la session');
      }
      const reads = elsewhere === 'another view' ? 'Mes PR' : 'Garder la session';
      act.pass();
      await expect(place(page, 'Relire le guide')).toBeVisible();
      expect(await names(page)).toEqual(['Thème sombre', ...(elsewhere === 'another view' ? [] : [reads]), 'Relire le guide de mise en route']);
      await expect(lit(page)).toContainText(reads);
      if (elsewhere === 'another order') return expect(title(page)).toHaveText(reads);
      await visit(page, 'Usine');
      await expect(inUsine(page).locator('[data-item]').filter({ hasText: 'Relire le guide de mise en route' })).toBeVisible();
    });

  /** Launches a work, and opens its order from the day before its launch is confirmed. Returns what confirms it. */
  async function unconfirmed(page: Page) {
    const { holdRequest, chat } = await start(page, several());
    await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
    const form = inUsine(page).getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Relire le guide');
    const act = holdRequest('order');
    await form.getByRole('button', { name: 'Lancer sur portail' }).click();
    await expect.poll(act.waiting).toBe(true);
    chat.factory.orders = [one('relire-le-guide', 'building', 'Relire le guide'), ...several()];
    await place(page, 'Aujourd’hui').click();
    await row(page, 'Relire le guide').click();
    await expect(lit(page)).toContainText('Relire le guide');
    return async () => {
      act.pass();
      // What was written leaves as soon as the answer is read.
      await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((key) => key.endsWith(':order:draft')))).toEqual([]);
    };
  }

  for (const next of ['the day', 'a new work'] as const)
    test(`An order that one closed before its launch was confirmed stays closed, over ${next}`, { tag: '@flow' }, async ({ page }) => {
      const confirm = await unconfirmed(page);
      await cross(page, 'Relire le guide').click();
      await expect.poll(() => names(page)).toEqual([]);
      if (next === 'a new work') {
        await bar(page).getByRole('button', { name: 'Nouveau travail' }).click();
        await expect(inUsine(page).getByRole('button', { name: 'Lancement…' })).toBeVisible();
      }
      await confirm();
      expect(await names(page)).toEqual([]);
      await expect(sheet(page)).toHaveCount(0);
    });

  test('An order that one reads before its launch is confirmed stays on its step', { tag: '@flow' }, async ({ page }) => {
    const confirm = await unconfirmed(page);
    await step(page, 'Contrôles').click();
    await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
    await confirm();
    await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
    await place(page, 'Aujourd’hui').click();
    await place(page, 'Relire le guide').click();
    await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
  });

  test('An agent and its order are one work, whichever of their pages one opens', { tag: '@flow' }, async ({ page }) => {
    await start(page, [one('dark', 'building', 'Thème sombre', { threadId: search.id })], { subjects: [{ ...search }, { ...portal, state: 'working' }] });
    await row(page, 'Thème sombre').click();
    await expect(lit(page)).toContainText('Thème sombre');
    await (await other(page, 'Voir son travail')).click();
    await expect(name(page)).toHaveText('Nora');
    await expect(lit(page)).toContainText('Thème sombre');
    expect(await names(page)).toEqual(['Thème sombre']);
    await page.keyboard.press('Escape');
    await expect(sheet(page)).toBeVisible();
    await expect(lit(page)).toContainText('Thème sombre');
  });

  test('A link to an order keeps the way back from an agent and from another order, while the bar leads to the day', { tag: '@flow' }, async ({ page }) => {
    const dark = one('dark', 'building', 'Thème sombre', { threadId: 't-dark' });
    const exporter = one('export', 'building', 'Exporter', { threadId: 't-export' });
    await start(page, [dark, exporter], {
      subjects: [
        { ...search, said: 'Regarde `dark` avant de fusionner.' },
        { ...portal, id: 't-export', agent: 'Iris', slug: 'export', state: 'working', said: 'Dépend de `dark`.' },
      ],
    });
    await row(page, 'Filtres de recherche').click();
    await expect(name(page)).toHaveText('Nora');
    await beside(page).getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).click();
    await expect(title(page)).toHaveText('Thème sombre');
    await page.keyboard.press('Escape');
    await expect(name(page)).toHaveText('Nora');
    await page.keyboard.press('Escape');
    await expect(lit(page)).toContainText('Aujourd’hui');

    await row(page, 'Exporter').click();
    await expect(title(page)).toHaveText('Exporter');
    await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
    await agent(page).getByRole('link', { name: 'Ouvrir l’ordre Thème sombre' }).click();
    await expect(title(page)).toHaveText('Thème sombre');
    await page.keyboard.press('Escape');
    await expect(title(page)).toHaveText('Exporter');
    await place(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');
    await page.keyboard.press('Escape');
    await expect(lit(page)).toContainText('Aujourd’hui');
  });

  test('A name of Fleet, a list and the search take their work in hand, and the keys that go over names do not', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), { subjects: [{ ...search }, { ...portal, state: 'working' }] });
    await visit(page, 'Fleet');
    await expect(lit(page)).toHaveText('Fleet');
    await every(page);
    await subjects(page).getByRole('button', { name: /^Nora/ }).focus();
    await page.keyboard.press('j');
    await page.keyboard.press('k');
    expect(await names(page)).toEqual([]);
    await subjects(page).getByRole('button', { name: /^Nora/ }).click();
    await expect(name(page)).toHaveText('Nora');
    await expect(lit(page)).toContainText('Filtres de recherche');
    await find(page, 'Iris');
    await expect(name(page)).toHaveText('Iris');
    await expect(lit(page)).toContainText('Reparer la ci');
    expect(await names(page)).toEqual(['Filtres de recherche', 'Reparer la ci']);
    await page.keyboard.press('Escape');
    await expect(lit(page)).toHaveText('Fleet');
  });

  test('Closing the work that shows leads to the day, closing another one moves nothing', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), { subjects: [{ ...search }] });
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await row(page, 'Filtres de recherche').click();
    await expect(name(page)).toHaveText('Nora');
    const field = beside(page).getByRole('textbox');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await field.fill('Une moitié de phrase');
    await place(page, 'Garder la session').hover();
    await cross(page, 'Garder la session').click();
    expect(await names(page)).toEqual(['Thème sombre', 'Importer les contacts', 'Filtres de recherche']);
    await expect(field).toBeFocused();
    await cross(page, 'Filtres de recherche').click();
    await expect(pane(page)).toBeVisible();
    await expect(lit(page)).toContainText('Aujourd’hui');
    expect(await names(page)).toEqual(['Thème sombre', 'Importer les contacts']);
    // In a window of one page its agent would still cover the conversation.
    await page.setViewportSize({ width: 1000, height: 800 });
    await visit(page, 'Fleet');
    await expect(lit(page)).toHaveText('Fleet');
    await expect(beside(page)).toHaveCount(0);
  });
});

test.describe('place', () => {
  const article = (page: Page, name: string) => sheet(page).getByRole('article', { name });
  /** The sheet of this order shows, and its title has the keyboard. */
  async function shows(page: Page, name: string) {
    await expect(title(page)).toHaveText(name);
    await expect(title(page)).toBeFocused();
  }
  /** Orders whose sheet is longer than the window. */
  const long = () => several().map((order): FullOrder => ({
    ...order, expectations: [{ name: 'expected', text: 'Le résultat attendu. '.repeat(120), state: 'unchecked', place: null }],
  }));
  /** Where the first line of a page stands in the window. */
  const stands = (el: Locator) => el.evaluate((el) => Math.round(el.getBoundingClientRect().top));
  /** Down to this line of a page, as its owner reads it. */
  const reads = (box: Locator, top: number) =>
    box.evaluate(async (el, top) => {
      el.scrollTop = top;
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      return el.scrollTop;
    }, top);
  /** The Chief said this before the window opened. */
  const said = (reply: string): Setup['prepare'] => ({ turns }) => void turns.push({
    ...{ seq: 1, operation: 'said', conversation: 'global', previous: 0, recipient: 'chief-of-staff', profileIdentity: null },
    ...{ message: 'Où en est le thème ?', sent: now - 60_000, state: 'answered' as const, reply, finished: now - 50_000 },
  });

  test('Half a sentence to an agent comes back with its caret, from another work, the day and a view', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), { subjects: [{ ...search }, { ...portal, state: 'working' }] });
    await hold(page, 'Thème sombre', 'Reparer la ci');
    await row(page, 'Filtres de recherche').click();
    const field = beside(page).getByRole('textbox');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await field.fill('Une moitié de phrase');
    await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(4, 10));
    for (const elsewhere of ['Thème sombre', 'Reparer la ci', 'Aujourd’hui', 'Usine'] as const) {
      if (elsewhere === 'Usine') await visit(page, elsewhere);
      else await place(page, elsewhere).click();
      await expect(field, elsewhere).toHaveCount(0);
      await place(page, 'Filtres de recherche').click();
      await expect(field, elsewhere).toBeFocused();
      expect(await field.evaluate((el: HTMLTextAreaElement) => [el.value, el.selectionStart, el.selectionEnd]), elsewhere).toEqual(['Une moitié de phrase', 4, 10]);
    }
    await place(page, 'Filtres de recherche').click();
    await expect(field, 'the lit place moves nothing').toHaveValue('Une moitié de phrase');
  });

  test('What one read of an agent comes back on its line, with what was unfolded and what had the keyboard', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await start(page, several(), {
      subjects: [{ ...search }, { ...portal, state: 'working' }],
      prepare: ({ stream }) => stream.push(...Array.from({ length: 24 }, (_, i) => ({ thread: search.id, id: `step-${i}`, source: 'terminal' as const, at: now - (50 - i) * 60_000, text: `Étape ${i}, une commande et ce qu’elle a répondu.` }))),
    });
    await hold(page, 'Reparer la ci');
    await row(page, 'Filtres de recherche').click();
    const [box, past] = [beside(page).locator('.scroller'), beside(page).locator('[data-target=fold]')];
    await past.click();
    await expect(past).toHaveAttribute('aria-expanded', 'true');
    const at = await reads(box, 120);
    expect(at).toBe(120);
    for (const elsewhere of ['Reparer la ci', 'Aujourd’hui']) {
      await place(page, elsewhere).click();
      // The row of the day is another door to the same place.
      await (elsewhere === 'Aujourd’hui' ? row : place)(page, 'Filtres de recherche').click();
      await expect(name(page)).toHaveText('Nora');
      await expect(past, elsewhere).toBeFocused();
      await expect(past, elsewhere).toHaveAttribute('aria-expanded', 'true');
      expect(await box.evaluate((el) => el.scrollTop), elsewhere).toBe(at);
    }
    // The cross went with the page: its lines come back, and the keyboard is on its name.
    await beside(page).getByRole('button', { name: 'Fermer Nora' }).click();
    await expect(pane(page)).toBeVisible();
    await place(page, 'Filtres de recherche').click();
    await expect(name(page)).toBeFocused();
    expect(await box.evaluate((el) => el.scrollTop)).toBe(at);
    await page.setViewportSize({ width: 1100, height: 560 });
    await beside(page).getByRole('button', { name: 'Retour' }).click();
    await expect(pane(page)).toBeVisible();
    await place(page, 'Filtres de recherche').click();
    await expect(name(page)).toBeFocused();
  });

  test('More agents in hand than Fleet keeps pages of are each where one left them', { tag: '@flow' }, async ({ page }) => {
    const agents = Array.from({ length: 14 }, (_, i) => ({ ...search, id: `a${i}`, agent: `Agent ${i}`, slug: `travail-${10 + i}`, pr: null, said: `Premier mot.\n\n${'Une ligne de plus.\n\n'.repeat(60)}` }));
    await page.setViewportSize({ width: 1440, height: 560 });
    await kept(page, agents.map(({ id }, i) => ({ id, name: `Travail ${10 + i}`, to: 'agent' })));
    await start(page, [], { subjects: agents });
    const at = [];
    for (const [i] of agents.entries()) {
      await place(page, `Travail ${10 + i}`).dispatchEvent('click');
      await expect(name(page)).toHaveText(`Agent ${i}`);
      at.push(await reads(beside(page).locator('.scroller'), 100 + 20 * i));
    }
    for (const [i] of agents.entries()) {
      await place(page, `Travail ${10 + i}`).dispatchEvent('click');
      await expect(name(page)).toHaveText(`Agent ${i}`);
      expect(await beside(page).locator('.scroller').evaluate((el) => el.scrollTop), `Agent ${i}`).toBe(at[i]);
    }
    expect(new Set(at).size).toBe(agents.length);
  });

  test('An agent closed after ten other pages stays mounted until undo expires', { tag: '@flow' }, async ({ page }) => {
    const agents = Array.from({ length: 14 }, (_, i) => ({ ...search, id: `a${i}`, agent: `Agent ${i}`, slug: `travail-${10 + i}`, pr: null }));
    await kept(page, agents.map(({ id }, i) => ({ id, name: `Travail ${10 + i}`, to: 'agent' })));
    await start(page, [], { subjects: agents });
    for (const [i] of agents.entries()) {
      await place(page, `Travail ${10 + i}`).dispatchEvent('click');
      await expect(name(page)).toHaveText(`Agent ${i}`);
      if (i === 1) await name(page).evaluate((el) => el.setAttribute('data-first', ''));
    }
    for (const i of [...Array.from({ length: 12 }, (_, i) => i + 2), 1]) {
      await cross(page, `Travail ${10 + i}`).dispatchEvent('click');
      await expect(place(page, `Travail ${10 + i}`)).toHaveCount(0);
    }
    await takeBack(page).click();
    await place(page, 'Travail 11').click();
    await expect(name(page)).toHaveText('Agent 1');
    await expect(name(page)).toHaveAttribute('data-first', '');
  });

  test('An order that cannot be read opens no other one in its place', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    const old = one('oabcdefgh1', 'abandoned', 'Retirer l’ancien menu', { closedAt: now - 9e6 });
    await kept(page, [{ id: old.id, name: 'Retirer l’ancien menu' }]);
    const recent = Array.from({ length: 8 }, (_, i) => one(`d${i}`, 'delivered', `Livré ${i}`, { closedAt: now - i * 60_000 }));
    const { chat, holdRequest } = await start(page, [...several(), ...recent, old], { prepare: ({ factory }) => void Object.assign(factory, { size: 5, lost: old.id }) });
    await place(page, 'Retirer l’ancien menu').click();
    /** What tells it comes under the name of its work with what can be done, and is all that shows of an order. */
    const missing = async () => {
      await shows(page, 'Retirer l’ancien menu');
      await expect(sheet(page).getByRole('article')).toHaveAccessibleName('Ordre introuvable');
      await expect(sheet(page).getByRole('article')).toContainText('Introuvable à la dernière lecture');
      for (const act of ['Lire à nouveau', 'Chercher dans les travaux finis']) await expect(sheet(page).getByRole('button', { name: act })).toBeInViewport({ ratio: 1 });
      await expect(inUsine(page)).toBeHidden();
      await expect(page.getByRole('textbox', { name: 'Message à Fleet' }), 'nor the Chief beside it').toBeHidden();
    };
    await missing();
    await expect(lit(page)).toHaveText('Retirer l’ancien menuIntrouvable');
    await visit(page, 'Usine');
    await expect(inUsine(page).locator('[data-order]')).toHaveCount(4);
    await expect(sheet(page)).toHaveCount(0);

    await look(page, 'Exporter les factures en CSV');
    await expect(sheet(page).getByRole('article')).toHaveAccessibleName('Exporter les factures en CSV');
    await place(page, 'Retirer l’ancien menu').click();
    await missing();
    await place(page, 'Aujourd’hui').click();
    await expect(pane(page)).toBeVisible();
    await expect(place(page, 'Retirer l’ancien menu')).toHaveText('Retirer l’ancien menuIntrouvable');
    const again = holdRequest('orders');
    await place(page, 'Retirer l’ancien menu').click();
    await expect.poll(again.waiting).toBe(true);
    await missing();
    again.pass();
    chat.factory.lost = undefined;
    await sheet(page).getByRole('button', { name: 'Lire à nouveau' }).click();
    await expect(article(page, 'Retirer l’ancien menu')).toBeVisible();
    await expect(lit(page)).toHaveText('Retirer l’ancien menuAbandonné');

    chat.factory.lost = old.id;
    await page.reload();
    await place(page, 'Retirer l’ancien menu').click();
    await sheet(page).getByRole('button', { name: 'Fermer l’onglet' }).click();
    await expect(pane(page)).toBeVisible();
    expect(await names(page)).toEqual([]);
  });

  test('With a daemon that has no orders the place of one leads to its agent, or says that it is gone', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'search', name: 'Filtres de recherche', thread: search.id }, { id: 'csv', name: 'Exporter les factures' }]);
    const { chat } = await start(page, [], { subjects: [{ ...search }], prepare: (chat) => void (chat.factory.enabled = false) });
    await place(page, 'Filtres de recherche').click();
    await expect(name(page)).toHaveText('Nora');
    await expect(lit(page)).toContainText('Filtres de recherche');
    await place(page, 'Exporter les factures').click();
    await expect(name(page)).toHaveText('Exporter les factures');
    await expect(beside(page)).toContainText('Introuvable à la dernière lecture');
    await expect(lit(page)).toContainText('Exporter les factures');
    await place(page, 'Aujourd’hui').click();
    Object.assign(chat.factory, { enabled: true, orders: several() });
    await poll(page);
    await place(page, 'Exporter les factures').click();
    await expect(article(page, 'Exporter les factures en CSV')).toBeVisible();
    const pages = await page.evaluate(() => JSON.parse(localStorage.getItem('fleet:in-hand:local')!).map(({ page }: { page: object }) => page));
    expect(pages, 'each one is still the page of its order').toEqual([{ to: 'order' }, { to: 'order' }]);
  });

  test('A missing order says so even when no other one goes on', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'oabcdefgh1', name: 'Retirer l’ancien menu' }]);
    await start(page, [], { prepare: ({ factory }) => void (factory.lost = 'oabcdefgh1') });
    await place(page, 'Retirer l’ancien menu').click();
    await expect(sheet(page).getByRole('article')).toHaveAccessibleName('Ordre introuvable');
    await shows(page, 'Retirer l’ancien menu');
    await sheet(page).getByRole('button', { name: 'Fermer l’onglet' }).click();
    await expect(pane(page)).toBeVisible();
    expect(await names(page)).toEqual([]);
  });

  test('An order that nothing reads any more shows as it was, without what one could do of it', { tag: '@flow' }, async ({ page }) => {
    const [dark, ...others] = several();
    const { chat, holdRequest } = await start(page, [{ ...dark, acts: ['suspend'] }, ...others]);
    const suspend = page.getByRole('menuitem', { name: 'Suspendre…' });
    await row(page, 'Thème sombre').click();
    await expect(await other(page, 'Suspendre…')).toBeVisible();
    await page.keyboard.press('Escape');
    await place(page, 'Aujourd’hui').click();
    Object.assign(chat.factory, { orders: others, lost: dark.id });
    await expect(place(page, 'Thème sombre')).toContainText('Introuvable');
    await place(page, 'Thème sombre').click();
    await expect(sheet(page)).toContainText('L’ordre dark n’a pas pu être lu');
    await expect(article(page, 'Thème sombre')).toBeVisible();
    await expect(await other(page, 'Temps et jetons')).toBeVisible();
    await expect(suspend).toHaveCount(0);

    // Its owner comes back to it from another one: nothing is known of it until it is read again.
    await page.keyboard.press('Escape');
    await look(page, 'Exporter les factures en CSV');
    await expect(article(page, 'Exporter les factures en CSV')).toBeVisible();
    const again = holdRequest('orders');
    await place(page, 'Thème sombre').click();
    await expect.poll(again.waiting).toBe(true);
    await expect(article(page, 'Thème sombre')).toBeVisible();
    await expect(await other(page, 'Temps et jetons')).toBeVisible();
    await expect(suspend).toHaveCount(0);
    Object.assign(chat.factory, { orders: [{ ...dark, acts: ['suspend'] }, ...others], lost: undefined });
    again.pass();
    await expect(suspend).toBeVisible();
  });

  test('An order that waited for its merge offers it again only once it is read again', { tag: '@flow' }, async ({ page }) => {
    const ready = merge(239);
    const others = several().slice(1);
    await kept(page, [{ id: ready.id, name: ready.title! }]);
    const { chat } = await start(page, [ready, ...others]);
    const merges = act(page).getByRole('link', { name: 'Fusionner #239' });
    await place(page, 'Notifications par mail').click();
    await expect(merges).toBeVisible();
    await place(page, 'Aujourd’hui').click();
    Object.assign(chat.factory, { orders: others, lost: ready.id });
    await expect(place(page, 'Notifications par mail')).toContainText('Introuvable');
    await place(page, 'Notifications par mail').click();
    await expect(sheet(page)).toContainText('L’ordre mail n’a pas pu être lu');
    await expect(act(page).getByRole('link', { name: 'Ouvrir #239' })).toBeVisible();
    await expect(merges).toHaveCount(0);
    Object.assign(chat.factory, { orders: [ready, ...others], lost: undefined });
    await expect(merges).toBeVisible();
  });

  test('An order that leaves the list while one reads it offers nothing more until it is read again', { tag: '@flow' }, async ({ page }) => {
    const ready = merge(239);
    const others = several().slice(1);
    await kept(page, [{ id: ready.id, name: ready.title! }]);
    const { chat } = await start(page, [ready, ...others]);
    const merges = act(page).getByRole('link', { name: 'Fusionner #239' });
    await place(page, 'Notifications par mail').click();
    await expect(merges).toBeVisible();
    // It was merged, and so many ended after it that the list has it no more.
    const { size } = chat.factory;
    Object.assign(chat.factory, {
      slow: ready.id,
      orders: [...others, ...Array.from({ length: size }, (_, i) => one(`past-${i}`, 'delivered', `Livraison ${i}`)), { ...one('mail', 'delivered', ready.title!), pr: ready.pr }],
    });
    await expect(place(page, 'Notifications par mail')).toContainText('Introuvable');
    await expect(article(page, 'Notifications par mail')).toBeVisible();
    await expect(merges).toHaveCount(0);
    chat.factory.slow = undefined;
    await expect(place(page, 'Notifications par mail')).toContainText('Fusionné');
    await expect(merges).toHaveCount(0);
  });

  test('A thread that two agents hold leads to neither of them', { tag: '@flow' }, async ({ page }) => {
    let twice = false;
    await start(page, [], {
      subjects: [{ ...search }],
      adjust({ desktop: { missions } }) {
        const [first] = missions;
        if (twice) missions.push({ ...first, id: 'thread:again', members: [{ ...first.members[0], generation: 'again' }] });
      },
    });
    await hold(page, 'Filtres de recherche');
    twice = true;
    await poll(page);
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page)).toContainText('Introuvable à la dernière lecture');
    twice = false;
    await poll(page);
    await expect(name(page)).toHaveText('Nora');
  });

  test('Two orders of one view keep each their lines, what one unfolded and what had the keyboard', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    const { chat } = await start(page, long());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    const box = sheet(page);
    const toggle = (name: string) => article(page, name).locator('.order-who button');
    await place(page, 'Thème sombre').click();
    await toggle('Thème sombre').click();
    await reads(box, 420);
    const dark = await stands(article(page, 'Thème sombre'));

    await place(page, 'Garder la session').click();
    await shows(page, 'Garder la session');
    await expect(toggle('Garder la session')).toBeVisible();
    await expect(article(page, 'Garder la session').locator('.order-notes[data-whole]')).toHaveCount(0);
    const checks = step(page, 'Contrôles');
    await checks.focus();
    await reads(box, 260);
    const session = await stands(article(page, 'Garder la session'));
    expect(session).not.toBe(dark);

    await place(page, 'Thème sombre').click();
    await expect(toggle('Thème sombre')).toBeFocused();
    await expect(article(page, 'Thème sombre').locator('.order-notes[data-whole]')).toHaveCount(1);
    await expect.poll(() => stands(article(page, 'Thème sombre'))).toBe(dark);

    // The list that they come from is longer by now: their own lines stay where they were.
    chat.factory.orders = [one('new', 'planning', 'Lire les traces'), one('other', 'planning', 'Relire le guide'), ...long()];
    await expect(page.locator('[data-part=factory] [data-order]')).toHaveCount(6);
    await place(page, 'Aujourd’hui').click();
    await place(page, 'Garder la session').click();
    await expect(checks).toBeFocused();
    await expect.poll(() => stands(article(page, 'Garder la session'))).toBe(session);
  });

  test('An order comes back whole however many others one read meanwhile', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    const others = [...'abcdefghijklmnopqrstu'].map((letter) => one(letter, 'planning', `Travail ${letter}`));
    await kept(page, [...long(), ...others].map(({ id, title }) => ({ id, name: title! })));
    const { chat } = await start(page, [...long(), ...others]);
    await place(page, 'Thème sombre').click();
    const toggle = article(page, 'Thème sombre').locator('.order-who button');
    await toggle.click();
    await reads(sheet(page), 420);
    const at = await stands(article(page, 'Thème sombre'));
    for (const { id, title } of others) {
      await place(page, title!).click();
      await expect(article(page, title!)).toBeVisible();
      await expect.poll(() => chat.factory.calls.some((q) => 'order' in q && q.order === id)).toBe(true);
    }
    await place(page, 'Thème sombre').click();
    await expect(toggle).toBeFocused();
    await expect(article(page, 'Thème sombre').locator('.order-notes[data-whole]')).toHaveCount(1);
    await expect.poll(() => stands(article(page, 'Thème sombre'))).toBe(at);
  });

  test('An order comes back on its lines after another row of its view', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await start(page, long());
    await row(page, 'Thème sombre').click();
    const checks = step(page, 'Contrôles');
    await checks.focus();
    await reads(sheet(page), 420);
    const at = await stands(article(page, 'Thème sombre'));
    await look(page, 'Exporter les factures en CSV');
    await shows(page, 'Exporter les factures en CSV');
    await place(page, 'Thème sombre').click();
    await expect(article(page, 'Thème sombre')).toBeVisible();
    await expect(checks).toBeFocused();
    expect(await stands(article(page, 'Thème sombre'))).toBe(at);
  });

  test('An order keeps the keyboard where one left it, whatever one presses in Usine meanwhile', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await row(page, 'Thème sombre').click();
    const button = (name: string) => inUsine(page).getByRole('button', { name, exact: true });
    for (const [what, press] of [['a view', button('Projets')], ['a new work', button('Nouveau travail')], ['another order', inUsine(page).locator('[data-order=csv] [data-item]')]] as const) {
      await expect(title(page), what).toHaveText('Thème sombre');
      await step(page, 'Contrôles').focus();
      await visit(page, 'Usine');
      if (what === 'another order') await button('En cours').click();
      await press.click();
      if (what === 'a view') {
        await page.getByRole('menuitem', { name: 'portail' }).click();
        await expect(lit(page)).toHaveText('portail');
        await page.locator('[data-part=project]').getByRole('button', { name: 'Usine' }).click();
      }
      await expect(lit(page), what).not.toContainText('Thème sombre');
      await place(page, 'Thème sombre').click();
      await expect(article(page, 'Thème sombre'), what).toBeVisible();
      await expect(step(page, 'Contrôles'), what).toBeFocused();
    }
  });

  test('An order that one closed and opens again starts from its first line', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await start(page, long());
    await row(page, 'Thème sombre').click();
    await shows(page, 'Thème sombre');
    const first = await stands(article(page, 'Thème sombre'));
    await reads(sheet(page), 420);
    await expect.poll(() => stands(article(page, 'Thème sombre'))).toBeLessThan(first);
    await cross(page, 'Thème sombre').click();
    await expect(pane(page)).toBeVisible();
    await row(page, 'Thème sombre').click();
    await shows(page, 'Thème sombre');
    await expect.poll(() => stands(article(page, 'Thème sombre'))).toBe(first);
  });

  test('An order that one takes back is at its place, on its lines, with what one unfolded', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await works(page, long().map((order) => (order.id === 'dark' ? { ...order, pr, threadId: worker.id } : order)), { today: true });
    await hold(page, 'Garder la session', 'Thème sombre', 'Importer les contacts');
    await place(page, 'Thème sombre').click();
    await shows(page, 'Thème sombre');
    const file = article(page, 'Thème sombre').locator('[data-row="src/routes.ts"]');
    const unfolded = () => file.locator('details').evaluate((el: HTMLDetailsElement) => el.open);
    const before = await unfolded();
    await file.locator('summary').click();
    await expect.poll(unfolded).toBe(!before);
    await reads(sheet(page), 420);
    const at = await stands(article(page, 'Thème sombre'));
    for (const how of ['keys', 'pointer']) {
      await cross(page, 'Thème sombre').click();
      await expect(pane(page)).toBeVisible();
      await expect(lit(page)).toContainText('Aujourd’hui');
      await expect.poll(() => names(page)).toEqual(['Garder la session', 'Importer les contacts']);
      await expect(told(page)).toContainText('Thème sombre\u00a0: onglet fermé, son agent continue');
      if (how === 'keys') await page.keyboard.press('ControlOrMeta+z');
      else await takeBack(page).click();
      await expect(lit(page), how).toContainText('Thème sombre');
      await expect.poll(() => names(page), how).toEqual(['Garder la session', 'Thème sombre', 'Importer les contacts']);
      await expect(file.locator('summary'), how).toBeFocused();
      await expect.poll(unfolded, how).toBe(!before);
      await expect.poll(() => stands(article(page, 'Thème sombre')), how).toBe(at);
      await expect(told(page), how).toHaveText('Remis comme avant');
    }
  });

  test('A control that has left meanwhile leaves the keyboard to its page, and not to another one', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await start(page, several().map((order) => ({ ...order, ...halted })));
    const restarts = sheet(page).getByRole('button', { name: 'Relancer' });
    await visit(page, 'Usine');
    await look(page, 'Garder la session');
    await look(page, 'Thème sombre');
    await expect(title(page)).toHaveText('Thème sombre');
    await restarts.focus();
    await place(page, 'Garder la session').click();
    await shows(page, 'Garder la session');
    chat.factory.orders = chat.factory.orders.map((order) => (order.id === 'dark' ? one('dark', 'reviewing', 'Thème sombre', { movedAt: now + 1 }) : order));
    await expect(place(page, 'Thème sombre')).toContainText('Complète la PR');
    await place(page, 'Thème sombre').click();
    await shows(page, 'Thème sombre');
    await expect(restarts).toHaveCount(0);
  });

  for (const from of ['Aujourd’hui', 'Usine'] as const)
    test(`A link that names a step leads to it, wherever one left its order, pressed from ${from}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 560 });
      await start(page, long(), { prepare: said('Regarde `dark:checking`.') });
      await row(page, 'Thème sombre').click();
      await reads(sheet(page), 9999);
      await visit(page, from);
      await page.getByRole('link', { name: 'Ouvrir l’ordre Thème sombre, Contrôles' }).click();
      await expect(title(page)).toHaveText('Thème sombre');
      await expect(step(page, 'Contrôles')).toHaveAttribute('aria-current', 'true');
      const head = part(page, 'Contrôles').getByRole('heading', { level: 2 });
      await expect(head).toBeFocused();
      await expect(head).toBeInViewport({ ratio: 1 });
    });

  test('A link pressed beside the list leaves nothing of the conversation, and its order has the keyboard once it is read', { tag: '@flow' }, async ({ page }) => {
    const old = one('oabcdefgh1', 'abandoned', 'Retirer l’ancien menu', { closedAt: now - 9e6 });
    const recent = Array.from({ length: 8 }, (_, i) => one(`d${i}`, 'delivered', `Livré ${i}`, { closedAt: now - i * 60_000 }));
    const { holdRequest } = await start(page, [...several(), ...recent, old], {
      prepare(chat) {
        chat.factory.size = 5;
        said('Regarde `oabcdefgh1`.')!(chat);
      },
    });
    const link = page.getByRole('link', { name: 'Ouvrir l’ordre oabcdefgh1' });
    await visit(page, 'Usine');
    await expect(link).toBeVisible();
    const orders = holdRequest('orders');
    await link.click();
    await expect(inUsine(page)).toContainText('Lecture de l’ordre…');
    await expect(link).toBeHidden();
    // The day has the conversation too: pressed again there, it leads to the same order.
    await place(page, 'Aujourd’hui').click();
    await link.click();
    orders.pass();
    await shows(page, 'Retirer l’ancien menu');
    await expect(link).toBeHidden();
  });

  test('An order that one opens shows from its first line, however many there are over it', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await kept(page, [{ id: 'csv', name: 'Exporter les factures en CSV' }, { id: 'dark', name: 'Thème sombre' }]);
    await start(page, [...Array.from({ length: 24 }, (_, i) => one(`w${i}`, 'building', `Travail ${i}`)), ...long()]);
    const shown = async (name: string) => {
      await shows(page, name);
      for (const part of [title(page), sheet(page).getByRole('navigation', { name: 'Dans ce travail' })]) await expect(part).toBeInViewport({ ratio: 1 });
      expect(await sheet(page).evaluate((el) => el.scrollTop)).toBe(0);
    };
    await place(page, 'Exporter les factures').click();
    await shown('Exporter les factures en CSV');
    // One that comes in the place of another starts from its first line too, not from the line of the other.
    expect(await reads(sheet(page), 9999)).toBeGreaterThan(0);
    await place(page, 'Thème sombre').click();
    await shown('Thème sombre');
  });

  test('Half a sentence to the agent of an order comes back with its caret, from another work, the day and a view', { tag: '@flow' }, async ({ page }) => {
    await start(page, several().map((order) => (order.id === 'dark' ? { ...order, threadId: search.id } : order)), { subjects: [{ ...search }] });
    await hold(page, 'Garder la session');
    await row(page, 'Thème sombre').click();
    const field = agent(page).getByRole('textbox');
    await field.fill('Et le mode sombre des graphiques ?');
    await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(3, 10));
    for (const elsewhere of ['Garder la session', 'Aujourd’hui', 'Usine'] as const) {
      if (elsewhere === 'Usine') await visit(page, elsewhere);
      else await place(page, elsewhere).click();
      await expect(article(page, 'Thème sombre'), elsewhere).toHaveCount(0);
      await place(page, 'Thème sombre').click();
      await expect(field, elsewhere).toBeFocused();
      await expect(field, elsewhere).toHaveValue('Et le mode sombre des graphiques ?');
      expect(await field.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd]), elsewhere).toEqual([3, 10]);
    }
  });

  /** Two pull requests of the owner and two of others, longer than the window. */
  const pulls: Setup = {
    adjust(board) {
      const of = (number: number, title: string) => ({ repo: 'atelier/portail', number, title, fact: 'Changes requested', head: String(number % 10).repeat(40), updatedAt: null, forYou: true });
      const review = (number: number, title: string) => ({ repo: 'atelier/docs', number, title, author: 'camille', url: `https://github.com/atelier/docs/pull/${number}`, updatedAt: null });
      board.prs = {
        total: 2, read: 2, readAt: new Date(now).toISOString(),
        groups: [{ key: 'feedback', items: [of(239, 'feat(droits): affiner les droits'), of(241, 'feat(liens): partager un lien')] }],
        requests: [review(17, 'docs: corriger les exemples'), review(18, 'docs: traduire la page')],
      } as never;
      board.desktop.personalDetail = true;
      const [run] = board.desktop.history.items;
      board.desktop.history.items = [17, 18].flatMap((number) => ['a', 'b'].flatMap((head) => Array.from({ length: 8 }, (_, i) => ({
        ...run, id: `r${number}${head}${i}`, repo: 'atelier/docs', number, head: head.repeat(40), native: true, state: 'resolved', verdict: 'approved', delivery: 'done',
        at: head === 'a' ? run.at : '2026-12-01T08:00:00.000Z',
      })))) as never;
    },
    prepare(chat) {
      const { handle } = chat;
      chat.handle = (q) => {
        const reply = handle(q);
        const { detail } = Object(reply) as { detail?: { body: string } };
        if (q.personal && detail) detail.body = `PR ${q.personal.number}\n\n${'Une ligne de plus.\n\n'.repeat(60)}`;
        return reply;
      };
    },
  };

  /** A section of the pull request that shows, and the row of another one. */
  const section = (page: Page, name: string) => page.getByRole('region', { name: 'Détail GitHub' }).getByRole('button', { name, exact: true });
  const pullRow = (page: Page, name: string) => page.locator('main [data-item]').filter({ hasText: name, visible: true });

  test('Two pull requests of one view keep each their section, their lines and what had the keyboard', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }, { id: 'personal:atelier/portail#241', name: 'Partager un lien', to: 'pull' }]);
    const { chat } = await start(page, several(), pulls);
    let read = 0;
    const { handle } = chat;
    chat.handle = (q) => {
      if (q.personal) read++;
      return handle(q);
    };
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await visit(page, 'Mes PR');
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    const line = await reads(detail, 640);
    expect(line).toBe(640);
    await place(page, 'Affiner les droits').click();
    expect(await detail.evaluate((el) => el.scrollTop), 'the lit place moves nothing').toBe(line);
    await place(page, 'Partager un lien').click();
    await expect(detail).toContainText('PR 241');
    expect(await detail.evaluate((el) => el.scrollTop), 'the other one starts from its first line').toBeLessThan(200);
    const file = detail.locator('[data-row] summary').first();
    await expect(file).toBeVisible();
    const wasOpen = await detail.locator('[data-row] details[open]').count();
    await file.click();
    const nowOpen = await detail.locator('[data-row] details[open]').count();
    expect(nowOpen).not.toBe(wasOpen);
    const before = read;

    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    expect(await detail.evaluate((el) => el.scrollTop)).toBe(line);
    await place(page, 'Partager un lien').click();
    await expect(file).toBeFocused();
    await expect(detail.locator('[data-row] details[open]')).toHaveCount(nowOpen);
    expect(read, 'nothing is read again').toBe(before);
    await visit(page, 'Mes PR');
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
    expect(await page.getByRole('main').evaluate((el) => el.scrollTop), 'the line of another work is none of this one').toBe(0);
  });

  test('Two agents of one pull request are two works, and the row of each one leads to its own', { tag: '@flow' }, async ({ page }) => {
    const idle = (own: typeof search) => ({
      ...own, state: 'sleeping', pane: { agent: own.agent, state: 'idle', harness: 'Codex' },
      pr: { number: 239, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/239' },
    });
    await start(page, [], { ...pulls, subjects: [idle(search), idle(guests)] });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await pane(page).getByRole('button', { name: 'Lire le retour' }).click();
    await expect(lit(page)).toContainText('Filtres de recherche');
    await expect(detail).toContainText('PR 239');
    await place(page, 'Aujourd’hui').click();
    await row(page, 'Droits des invites').click();
    await expect(lit(page)).toContainText('Droits des invites');
    await expect(detail).toContainText('PR 239');
    expect(await names(page)).toEqual(['Filtres de recherche', 'Droits des invites']);
  });

  test('Two agents of one pull request keep each their section of it', { tag: '@flow' }, async ({ page }) => {
    const idle = (own: typeof search) => ({
      ...own, state: 'sleeping', pane: { agent: own.agent, state: 'idle', harness: 'Codex' },
      pr: { number: 239, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/239' },
    });
    await start(page, [], { ...pulls, subjects: [idle(search), idle(guests)] });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await pane(page).getByRole('button', { name: 'Lire le retour' }).click();
    await expect(detail).toContainText('PR 239');
    const demo = detail.getByRole('button', { name: 'Chercher une démo' });
    await demo.focus();
    await place(page, 'Aujourd’hui').click();
    await row(page, 'Droits des invites').click();
    await expect(lit(page)).toContainText('Droits des invites');
    await expect(detail).toContainText('PR 239');
    await expect(demo).not.toBeFocused();
    const refresh = detail.getByRole('button', { name: 'Actualiser le détail' });
    await refresh.focus();
    await place(page, 'Filtres de recherche').click();
    await expect(demo).toBeFocused();
    await place(page, 'Droits des invites').click();
    await expect(refresh).toBeFocused();
  });

  test('The section of a pull request waits while one reads the agent of the same work', { tag: '@flow' }, async ({ page }) => {
    await start(page, [], { ...pulls, subjects: [{ ...search, pr: { ...search.pr!, number: 239, url: pull(239).url } }] });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await find(page, 'Affiner les droits');
    await expect(detail).toContainText('PR 239');
    const file = detail.locator('[data-row] summary').first();
    await expect(file).toBeVisible();
    const wasOpen = await detail.locator('[data-row] details[open]').count();
    await file.click();
    const nowOpen = await detail.locator('[data-row] details[open]').count();
    expect(nowOpen).not.toBe(wasOpen);
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await expect(lit(page)).toContainText('Filtres de recherche');
    await visit(page, 'Mes PR');
    await pullRow(page, 'Partager un lien').click();
    await expect(detail).toContainText('PR 241');
    await find(page, 'Affiner les droits');
    await expect(lit(page)).toContainText('Filtres de recherche');
    await expect(detail).toContainText('#239');
    await expect(detail.locator('[data-row] details[open]')).toHaveCount(nowOpen);
  });

  test('A checkbox leaves the undo shortcut to the window', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), pulls);
    await hold(page, 'Thème sombre');
    await visit(page, 'Mes PR');
    const box = page.getByRole('checkbox', { name: /Dernière heure/ });
    await box.focus();
    await cross(page, 'Thème sombre').dispatchEvent('click');
    await expect(box).toBeFocused();
    await page.keyboard.press('ControlOrMeta+z');
    await expect(place(page, 'Thème sombre')).toBeVisible();
    await expect(box).toBeFocused();
  });

  test('A pull request that one closed and opens again starts anew', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), pulls);
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    for (const elsewhere of [false, true]) {
      await find(page, 'Affiner les droits');
      await expect(detail).toContainText('PR 239');
      expect(await detail.evaluate((el) => el.scrollTop)).toBe(0);
      await reads(detail, 500);
      if (elsewhere) await place(page, 'Aujourd’hui').click();
      await cross(page, 'Affiner les droits').click();
      await expect(pane(page)).toBeVisible();
      expect(await names(page)).toEqual([]);
    }
    await find(page, 'Affiner les droits');
    await expect(detail).toContainText('PR 239');
    expect(await detail.evaluate((el) => el.scrollTop)).toBe(0);

    // Its tab goes while « Mes PR » shows the list: closing it stays on the list.
    await visit(page, 'Mes PR');
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
    await cross(page, 'Affiner les droits').click();
    await expect(cross(page, 'Affiner les droits')).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Mes PR' })).toBeVisible();
  });

  test('An agent, a pull request and a review that one takes back are as one left them', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await kept(page, [
      { id: search.id, name: 'Filtres de recherche', to: 'agent' },
      { id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' },
      { id: 'reviews:atelier/docs#17', name: 'Corriger les exemples', to: 'pull' },
    ]);
    await start(page, several(), { ...pulls, subjects: [{ ...search }] });
    const all = await names(page);
    /** Closes the work that shows, then takes it back. */
    async function again(name: string, says: string) {
      await cross(page, name).click();
      await expect(pane(page)).toBeVisible();
      await expect(told(page)).toContainText(says);
      await page.keyboard.press('ControlOrMeta+z');
      await expect(lit(page)).toContainText(name);
      await expect.poll(() => names(page)).toEqual(all);
    }
    await place(page, 'Filtres de recherche').click();
    const field = beside(page).getByRole('textbox');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await field.fill('Une moitié de phrase');
    await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(4, 10));
    await again('Filtres de recherche', 'Filtres de recherche\u00a0: onglet fermé, son agent continue');
    await expect(field).toBeFocused();
    await expect.poll(() => field.evaluate((el: HTMLTextAreaElement) => [el.value, el.selectionStart, el.selectionEnd])).toEqual(['Une moitié de phrase', 4, 10]);

    await place(page, 'Affiner les droits').click();
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(detail).toContainText('PR 239');
    const demo = detail.getByRole('button', { name: 'Chercher une démo' });
    await demo.focus();
    await again('Affiner les droits', 'Affiner les droits\u00a0: onglet ferméAnnuler');
    await expect(demo).toBeFocused();

    await place(page, 'Corriger les exemples').click();
    const older = page.getByRole('region', { name: 'Détail de la review' }).locator('summary', { hasText: 'Essais précédents' });
    await older.click();
    const line = await reads(page.getByRole('main'), 500);
    await again('Corriger les exemples', 'Corriger les exemples\u00a0: onglet ferméAnnuler');
    await expect(older).toBeFocused();
    await expect.poll(() => page.getByRole('main').evaluate((el) => el.scrollTop)).toBe(line);
  });

  test('The row that one presses takes no place in the work that one leaves', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }, { id: 'reviews:atelier/docs#17', name: 'Corriger les exemples', to: 'pull' }]);
    await start(page, several(), pulls);
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    const demo = detail.getByRole('button', { name: 'Chercher une démo' });
    await demo.focus();
    await visit(page, 'Mes PR');
    await pullRow(page, 'Partager un lien').click();
    await expect(detail).toContainText('PR 241');
    await place(page, 'Affiner les droits').click();
    await expect(demo).toBeFocused();

    await place(page, 'Corriger les exemples').click();
    const older = page.getByRole('region', { name: 'Détail de la review' }).locator('summary', { hasText: 'Essais précédents' });
    await older.focus();
    await visit(page, 'Reviews');
    await pullRow(page, 'Traduire la page').click();
    await expect(page.getByRole('region', { name: 'Détail de la review' })).toContainText('raduire la page');
    await place(page, 'Corriger les exemples').click();
    await expect(older).toBeFocused();
  });

  test('The row of the work itself is a part of it, and has the keyboard again', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }]);
    await start(page, several(), pulls);
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    const refresh = detail.getByRole('button', { name: 'Actualiser le détail' });
    await refresh.focus();
    await visit(page, 'Mes PR');
    await pullRow(page, 'artager un lien').click();
    await expect(lit(page)).not.toContainText('Affiner les droits');
    await place(page, 'Affiner les droits').click();
    await expect(refresh).toBeFocused();
  });

  test('An order that takes the pull request of another tab is one work with it, where one reads it', { tag: '@flow' }, async ({ page }) => {
    const [dark, csv] = [(number: number) => one('dark', 'building', 'Thème sombre', { pr: pull(number) }), one('csv', 'planning', 'Exporter en CSV')];
    const { chat } = await start(page, [dark(239), csv], pulls);
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await hold(page, 'Thème sombre', 'Exporter en CSV');
    await find(page, 'Partager un lien');
    await expect(detail).toContainText('PR 241');
    const demo = detail.getByRole('button', { name: 'Chercher une démo' });
    await demo.focus();
    expect(await names(page)).toEqual(['Thème sombre', 'Exporter en CSV', 'Partager un lien']);
    chat.factory.orders = [dark(241), csv];
    await expect.poll(() => names(page)).toEqual(['Exporter en CSV', 'Thème sombre']);
    await expect(lit(page)).toHaveText('Thème sombreÉcrit le code');
    await expect(detail).toContainText('#241');
    await expect(demo).toBeFocused();
  });

  test('An order that takes another pull request leads to it from its place, and what one reads stays', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await start(page, [merge(239)], pulls);
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await find(page, 'Affiner les droits');
    await expect(lit(page)).toHaveText('Notifications par mailPrêt à fusionner');
    await expect(detail).toContainText('PR 239');
    chat.factory.orders = [one('mail', 'building', 'Notifications par mail', { pr: pull(241) })];
    await expect(lit(page)).toHaveText('Notifications par mailÉcrit le code');
    await expect(detail).toContainText('PR 239');
    await place(page, 'Notifications par mail').click();
    await expect(detail).toContainText('PR 241');
    await place(page, 'Notifications par mail').click();
    await expect(detail).toContainText('PR 241');
  });

  test('The pull request that an order takes while one is elsewhere unfolds in its row of one list', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    const { chat } = await start(page, [merge(239)], {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        board.desktop.personalDetail = false;
        const [group] = board.prs!.groups!;
        group.items.splice(1, 0, ...Array.from({ length: 30 }, (_, i) => ({ ...group.items[0], number: 300 + i, title: `feat(liens): partager la page ${i}` })));
      },
    });
    await find(page, 'Affiner les droits');
    await expect(lit(page)).toContainText('Notifications par mail');
    expect(await reads(page.getByRole('main'), 400)).toBe(400);
    await place(page, 'Aujourd’hui').click();
    chat.factory.orders = [one('mail', 'building', 'Notifications par mail', { pr: pull(241) })];
    await expect(place(page, 'Notifications par mail')).toContainText('Écrit le code');
    await place(page, 'Notifications par mail').click();
    const own = page.locator('details[data-target$="#241"]');
    await expect(own).toHaveAttribute('open');
    await expect(own.locator('summary')).toBeFocused();
    await expect(own.locator('summary')).toBeInViewport({ ratio: 1 });
  });

  test('The key of a pull request leads to it before the other views are even drawn', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#241', name: 'Partager un lien', to: 'pull' }]);
    await page.addInitScript(() => {
      const press = new MutationObserver(() => {
        if (!document.querySelector('[data-part=tabs] [data-tab]')) return;
        press.disconnect();
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '1', code: 'Digit1', altKey: true, bubbles: true }));
      });
      press.observe(document, { childList: true, subtree: true });
    });
    await start(page, several(), { ...pulls, read: false });
    await expect(lit(page)).toContainText('Partager un lien');
    await expect(page.getByRole('region', { name: 'Détail GitHub' })).toContainText('PR 241');
  });

  test('A pull request in hand that GitHub does not give says so, and shows no other one under its name', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }, { id: 'personal:atelier/portail#241', name: 'Partager un lien', to: 'pull' }]);
    let down = false;
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        if (down) board.prs = null;
      },
    });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    down = true;
    await poll(page);
    await place(page, 'Partager un lien').click();
    await expect(page.locator('[data-part=missing-pull]')).toHaveText('atelier/portail #241 sera lue au prochain relevé de GitHub.');
    await expect(detail).toHaveCount(0);
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    down = false;
    await poll(page);
    await place(page, 'Partager un lien').click();
    await expect(detail).toContainText('PR 241');
  });

  test('A pull request in hand that this reading has not had yet is on its way, and gone once the reading is whole', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#250', name: 'Ranger les filtres', to: 'pull' }]);
    let [read, gives] = [2, false];
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        const { items } = board.prs!.groups![0];
        if (gives) items.push({ ...items[0], number: 250, title: 'feat(filtres): ranger les filtres' });
        Object.assign(board.prs!, { total: 3, read });
      },
    });
    const missing = page.locator('[data-part=missing-pull]');
    const absent = page.getByText('Absent du dernier relevé');
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await place(page, 'Ranger les filtres').click();
    await expect(missing).toHaveText('atelier/portail #250 sera lue au prochain relevé de GitHub.');
    await expect(absent).toHaveCount(0);
    await expect(detail).toHaveCount(0);
    read = 3;
    await poll(page);
    await expect(missing).toContainText('atelier/portail #250 est absente du dernier relevé.');
    gives = true;
    await poll(page);
    await expect(detail).toContainText('PR 250');
    await expect(missing).toHaveCount(0);
  });

  test('A pull request that one read, and that a partial reading left out, says it once on the way from the search', { tag: '@flow' }, async ({ page }) => {
    let partial = false;
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        if (!partial) return;
        board.prs!.groups![0].items.shift();
        board.prs!.read = 1;
      },
    });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    await find(page, 'Affiner les droits');
    await expect(detail).toContainText('PR 239');
    await place(page, 'Aujourd’hui').click();
    await page.keyboard.press('Control+k');
    const search = page.getByRole('dialog', { name: 'Rechercher' });
    await search.getByRole('searchbox').fill('Affiner');
    partial = true;
    await poll(page);
    await search.getByRole('option', { name: 'Affiner les droits' }).click();
    await expect(detail).toContainText('PR absente du relevé partiel');
    await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
  });

  test('A review that nobody asks any more is over, not lost', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [[17, 'Corriger les exemples'], [19, 'Ranger les images'], [20, 'Traduire le menu']].map(([number, name]) => ({ id: `reviews:atelier/docs#${number}`, name: String(name), to: 'pull' as const })));
    let asked = true;
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        const { items } = board.desktop.history;
        items.push({ ...items[0], id: 'r20', number: 20, state: 'failed', verdict: 'failed' });
        if (!asked) board.prs!.requests!.shift();
      },
    });
    await expect(place(page, 'Ranger les images')).toHaveText('Ranger les imagesIntrouvable');
    await expect(place(page, 'Traduire le menu'), 'it came to no end').toHaveText('Traduire le menuSuivie');
    await expect(place(page, 'Corriger les exemples')).not.toContainText('Relue');
    asked = false;
    await poll(page);
    await expect(place(page, 'Corriger les exemples')).toHaveText('Corriger les exemplesRelue');
    await place(page, 'Corriger les exemples').click();
    await expect(page.getByRole('region', { name: 'Détail de la review' })).toContainText('atelier/docs');
    await expect(lit(page)).toHaveText('Corriger les exemplesRelue');
  });

  /** The review of `atelier/docs #42` is in the older attempts only, which « Reviews » reads when it is asked to. */
  const older: Setup = {
    ...pulls,
    adjust(board) {
      pulls.adjust!(board);
      const { history } = board.desktop;
      board.desktop.watch = [];
      history.next = { epoch: history.epoch, at: '2026-11-01T08:00:00.000Z', id: 'last' };
    },
  };
  const readsOlder = (page: Page) => page.getByRole('button', { name: 'Charger les anciens essais' }).click();

  test('A review that one opens from the older ones is over, not lost', { tag: '@flow' }, async ({ page }) => {
    const { state } = await start(page, several(), older);
    state.settled = true;
    await visit(page, 'Reviews');
    await readsOlder(page);
    await expect(pullRow(page, 'atelier/docs #42')).toBeVisible();
    await find(page, 'atelier/docs #42');
    await expect(lit(page)).toHaveText('atelier/docs#42Relue');
  });

  test('A review in hand is over as soon as the older ones are read, whatever one opens or does not', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'reviews:atelier/docs#42', name: 'Corriger les liens', to: 'pull' }]);
    const { state } = await start(page, several(), older);
    state.settled = true;
    await visit(page, 'Reviews');
    await expect(place(page, 'Corriger les liens')).toHaveText('Corriger les liensIntrouvable');
    await readsOlder(page);
    await expect(place(page, 'Corriger les liens')).toHaveText('Corriger les liensRelue');
  });

  /** An older daemon gives no detail: one list holds them all, and a pull request unfolds in its row. */
  test('A pull request of one list finds its row where one left it, whatever another one unfolded over it', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }, { id: 'personal:atelier/portail#241', name: 'Partager un lien', to: 'pull' }]);
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        board.desktop.personalDetail = false;
      },
    });
    const [over, own] = [239, 241].map((number) => page.locator(`details[data-target$="#${number}"]`));
    await place(page, 'Partager un lien').click();
    await expect(own).toHaveAttribute('open');
    const at = (await own.boundingBox())!.y;
    await place(page, 'Affiner les droits').click();
    await expect(over).toHaveAttribute('open');
    await place(page, 'Partager un lien').click();
    await expect(over).not.toHaveAttribute('open');
    await expect(own).toHaveAttribute('open');
    expect((await own.boundingBox())!.y).toBe(at);
  });

  test('A pull request of one list is still unfolded once GitHub says something else of it', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }, { id: 'personal:atelier/portail#241', name: 'Partager un lien', to: 'pull' }]);
    let fact = 'Changes requested';
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        board.desktop.personalDetail = false;
        board.prs!.groups![0].items[1].fact = fact;
      },
    });
    const [over, own] = [239, 241].map((number) => page.locator(`details[data-target$="#${number}"]`));
    await place(page, 'Affiner les droits').click();
    await expect(over).toHaveAttribute('open');
    await place(page, 'Partager un lien').click();
    await expect(own).toHaveAttribute('open');
    const says = await own.locator('summary').textContent();
    await place(page, 'Affiner les droits').click();
    await expect(own).not.toHaveAttribute('open');
    fact = 'Approved';
    await poll(page);
    await expect(own.locator('summary')).not.toHaveText(says!);
    await place(page, 'Partager un lien').click();
    await expect(own).toHaveAttribute('open');
  });

  test('A pull request of one list keeps the keyboard where one left it, whatever one filters over it', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }]);
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        board.desktop.personalDetail = false;
        const [group] = board.prs!.groups!;
        group.items.push(...Array.from({ length: 5 }, (_, i) => ({ ...group.items[0], number: 250 + i, title: `feat(liens): partager la page ${i}` })));
      },
    });
    const own = page.locator('details[data-target$="#239"] summary');
    await place(page, 'Affiner les droits').click();
    await expect(own).toBeFocused();
    await page.getByRole('searchbox', { name: 'Filtrer mes PR' }).fill('affiner');
    await place(page, 'Aujourd’hui').click();
    await place(page, 'Affiner les droits').click();
    await expect(own).toBeFocused();
  });

  test('Two reviews of one view keep each their lines, what one unfolded and what had the keyboard', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 560 });
    await kept(page, [{ id: 'reviews:atelier/docs#17', name: 'Corriger les exemples', to: 'pull' }, { id: 'reviews:atelier/docs#18', name: 'Traduire la page', to: 'pull' }]);
    await start(page, several(), pulls);
    const detail = page.getByRole('region', { name: 'Détail de la review' });
    await place(page, 'Corriger les exemples').click();
    await expect(detail).toContainText('orriger les exemples');
    const older = detail.locator('summary', { hasText: 'Essais précédents' });
    await older.click();
    const line = await reads(detail, 260);
    expect(line).toBeGreaterThan(100);
    await place(page, 'Traduire la page').click();
    await expect(detail).toContainText('raduire la page');
    await expect(detail.locator('details[open]')).toHaveCount(0);
    expect(await detail.evaluate((el) => el.scrollTop)).toBeLessThan(100);
    await place(page, 'Corriger les exemples').click();
    await expect(detail).toContainText('orriger les exemples');
    await expect(older).toBeFocused();
    await expect(detail.locator('details[open]')).toHaveCount(1);
    expect(await detail.evaluate((el) => el.scrollTop)).toBe(line);
  });

  test('A review keeps the keyboard where one left it, whatever one filters before one goes elsewhere', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'reviews:atelier/docs#17', name: 'Corriger les exemples', to: 'pull' }]);
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        const { requests } = board.prs!;
        requests!.push(...Array.from({ length: 5 }, (_, i) => ({ ...requests![0], number: 30 + i, title: `docs: relire la page ${i}` })));
      },
    });
    const detail = page.getByRole('region', { name: 'Détail de la review' });
    await place(page, 'Corriger les exemples').click();
    const older = detail.locator('summary', { hasText: 'Essais précédents' });
    await older.focus();
    await visit(page, 'Reviews');
    await page.getByRole('searchbox', { name: 'Filtrer les reviews' }).fill('docs');
    await expect(lit(page)).toContainText('Reviews');
    await place(page, 'Corriger les exemples').click();
    await expect(detail).toContainText('orriger les exemples');
    await expect(older).toBeFocused();
  });

  test('A pull request keeps the keyboard where one left it, whatever one filters before one goes elsewhere', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: 'personal:atelier/portail#239', name: 'Affiner les droits', to: 'pull' }]);
    await start(page, several(), {
      ...pulls,
      adjust(board) {
        pulls.adjust!(board);
        const [group] = board.prs!.groups!;
        group.items.push(...Array.from({ length: 5 }, (_, i) => ({ ...group.items[0], number: 250 + i, title: `feat(liens): partager la page ${i}` })));
      },
    });
    const detail = page.getByRole('region', { name: 'Détail GitHub' });
    const field = page.getByRole('searchbox', { name: 'Filtrer mes PR' });
    await place(page, 'Affiner les droits').click();
    await expect(detail).toContainText('PR 239');
    const demo = detail.getByRole('button', { name: 'Chercher une démo' });
    await demo.focus();
    await visit(page, 'Mes PR');
    await field.fill('affiner');
    await place(page, 'Aujourd’hui').click();
    await place(page, 'Affiner les droits').click();
    await expect(demo).toBeFocused();
    // The filter is a part of the view, which has it again when it shows for itself.
    await visit(page, 'Mes PR');
    await field.focus();
    await place(page, 'Aujourd’hui').click();
    await visit(page, 'Mes PR');
    await expect(field).toBeFocused();
  });

  test('An agent that has left says so in its own place, with what one wrote to it, until it is back', { tag: '@flow' }, async ({ page }) => {
    const { subjects } = await start(page, several(), { subjects: [{ ...search }, { ...portal, state: 'working' }] });
    await hold(page, 'Reparer la ci');
    await row(page, 'Filtres de recherche').click();
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await beside(page).getByRole('textbox').fill('Pense aussi au tri par date.');
    await place(page, 'Aujourd’hui').click();
    const [nora] = subjects.splice(0, 1);
    await page.reload();
    await expect(place(page, 'Filtres de recherche')).toHaveText('Filtres de rechercheIntrouvable');
    await place(page, 'Filtres de recherche').click();
    await expect(lit(page)).toHaveText('Filtres de rechercheIntrouvable');
    await expect(name(page)).toHaveText('Filtres de recherche');
    await expect(name(page)).toBeFocused();
    await expect(beside(page)).toHaveCount(1);
    await expect(beside(page)).toContainText('Introuvable à la dernière lecture');
    await expect(beside(page)).toContainText('Rien d’autre ne s’ouvre à sa place.');
    await expect(beside(page)).toContainText('Pas encore envoyé :Pense aussi au tri par date.');

    // It leaves with its tab, and not before.
    await place(page, 'Reparer la ci').click();
    await expect(name(page)).toHaveText('Iris');
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page)).toContainText('Pense aussi au tri par date.');
    subjects.push(nora);
    await beside(page).getByRole('button', { name: 'Lire à nouveau' }).click();
    await expect(name(page)).toHaveText('Nora');
    await expect(name(page)).toBeFocused();
    await expect(lit(page)).toHaveText(/^Filtres de recherche(?!Introuvable)/);
    await expect(beside(page).getByRole('button', { name: 'Écrire à l’agent : Pense aussi au tri par date.' })).toBeVisible();

    subjects.splice(subjects.indexOf(nora), 1);
    await place(page, 'Aujourd’hui').click();
    await poll(page);
    await place(page, 'Filtres de recherche').click();
    await beside(page).getByRole('button', { name: 'Fermer l’onglet' }).click();
    await expect(pane(page)).toBeVisible();
    expect(await names(page)).toEqual(['Reparer la ci']);
  });

  test('Without storage too an agent that has left keeps what one wrote to it', { tag: '@flow' }, async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(window, 'localStorage', {
        get() {
          throw new DOMException('denied', 'SecurityError');
        },
      });
    });
    const { subjects } = await start(page, several(), { subjects: [{ ...search }] });
    await row(page, 'Filtres de recherche').click();
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await beside(page).getByRole('textbox').fill('Pense aussi au tri par date.');
    await place(page, 'Aujourd’hui').click();
    subjects.pop();
    await poll(page);
    await expect(place(page, 'Filtres de recherche')).toHaveText('Filtres de rechercheIntrouvable');
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page)).toContainText('Pas encore envoyé :Pense aussi au tri par date.');
  });

  test('What one wrote to an agent while a message left is told in words once that agent has left', { tag: '@flow' }, async ({ page }) => {
    const { subjects } = await start(page, several(), { subjects: [{ ...search }] });
    await row(page, 'Filtres de recherche').click();
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await beside(page).getByRole('textbox').fill('Pense aussi au tri par date.');
    await place(page, 'Aujourd’hui').click();
    await page.evaluate(() => {
      const key = Object.keys(localStorage).find((key) => key.includes(':agent:') && key.endsWith(':draft'))!;
      localStorage.setItem(key.replace(/:draft$/, ':next:draft'), JSON.stringify('Et par auteur.'));
    });
    subjects.pop();
    await page.reload();
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page).locator('section', { hasText: 'Pas encore envoyé :' }).locator('p')).toHaveText(['Pense aussi au tri par date.', 'Et par auteur.']);
  });

  for (const [where, listed] of [['the list of every subject', every], ['what moved since', third]] as const)
    test(`An agent keeps the keyboard where one left it, whatever one presses in ${where}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 2560, height: 1200 });
      await day(page, night());
      await find(page, 'Nora');
      await expect(name(page)).toHaveText('Nora');
      const write = beside(page).getByRole('button', { name: 'Écrire à l’agent…' });
      const names = await listed(page);
      await write.focus();
      await names.getByRole('button', { name: /Maud|Factures en double/ }).first().click();
      await expect(name(page)).toHaveText('Maud');
      await place(page, 'Filtres de recherche').click();
      await expect(name(page)).toHaveText('Nora');
      await expect(write).toBeFocused();
    });

  test('An agent that is back does not cover the list that one reads meanwhile', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: search.id, name: 'Filtres de recherche', to: 'agent' }]);
    const { subjects } = await start(page, several(), { subjects: [{ ...portal, state: 'working' }] });
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page)).toContainText('Introuvable à la dernière lecture');
    const list = await every(page);
    await expect(beside(page)).toHaveCount(0);
    subjects.push({ ...search });
    await poll(page);
    await expect(place(page, 'Filtres de recherche')).not.toContainText('Introuvable');
    await expect(list.getByRole('heading', { level: 2 })).toBeFocused();
    await expect(beside(page)).toHaveCount(0);
    await list.getByRole('button', { name: /^Fermer/ }).click();
    await expect(name(page)).toHaveText('Nora');
    await expect(lit(page)).toContainText('Filtres de recherche');
  });

  test('What stands for an agent that has left goes with its tab, closed from the day too', { tag: '@flow' }, async ({ page }) => {
    await kept(page, [{ id: search.id, name: 'Filtres de recherche', to: 'agent' }]);
    await start(page, several(), { subjects: [{ ...portal, state: 'working' }] });
    await place(page, 'Filtres de recherche').click();
    await expect(beside(page)).toContainText('Introuvable à la dernière lecture');
    await place(page, 'Aujourd’hui').click();
    await place(page, 'Filtres de recherche').hover();
    await cross(page, 'Filtres de recherche').click();
    await expect.poll(() => names(page)).toEqual([]);
    await visit(page, 'Fleet');
    await expect(name(page)).toHaveText('Iris');
    await expect(beside(page)).not.toContainText('Introuvable');
  });

  test('A button that can no longer be pressed leaves the keyboard to its page', { tag: '@flow' }, async ({ page }) => {
    const { state } = await start(page, several().map((order) => (order.id === 'session' ? { ...order, ...halted } : order)), {
      ...pulls,
      subjects: [{ ...search }],
      prepare(chat) {
        pulls.prepare!(chat);
        chat.stream.push(...Array.from({ length: 61 }, (_, i) => ({ thread: search.id, id: `typed-${i}`, source: 'terminal' as const, at: now - 3_000_000 + i, text: 'Continue.' })));
      },
    });
    const again = page.getByRole('region', { name: 'Détail GitHub' }).getByRole('button', { name: 'Actualiser le détail' });
    await find(page, 'Affiner les droits');
    await again.focus();
    await find(page, 'Nora');
    await beside(page).locator('[data-target=fold]').click();
    const before = beside(page).getByRole('button', { name: 'Messages précédents' });
    await before.focus();
    await visit(page, 'Usine');
    await look(page, 'Garder la session');
    const restarts = sheet(page).getByRole('button', { name: 'Relancer' });
    await restarts.focus();
    await visit(page, 'Mes PR');
    await pullRow(page, 'Partager un lien').click();
    await again.focus();
    await visit(page, 'Fleet');
    const send = page.getByRole('main').getByRole('button', { name: 'Envoyer' });
    await page.getByRole('main').locator('[data-part=composer] textarea').fill('Bonjour.');
    await send.focus();
    await place(page, 'Aujourd’hui').click();
    state.offline = true;
    await poll(page);

    await place(page, 'Partager un lien').click();
    await expect(again).toHaveJSProperty('disabled', true);
    await expect(page.getByRole('main')).toBeFocused();
    await visit(page, 'Fleet');
    await expect(send).toHaveJSProperty('disabled', true);
    await expect(page.getByRole('main').getByRole('heading', { level: 1 })).toBeFocused();
    await place(page, 'Affiner les droits').click();
    await expect(again).toHaveJSProperty('disabled', true);
    await expect(page.getByRole('main')).toBeFocused();
    await place(page, 'Filtres de recherche').click();
    await expect(before).toHaveJSProperty('disabled', true);
    await expect(name(page)).toBeFocused();
    await place(page, 'Garder la session').click();
    await expect(restarts).toHaveJSProperty('disabled', true);
    await shows(page, 'Garder la session');
  });

  test('An older order that its owner follows from a link has its name and what became of it', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await start(page, several());
    const old = one('oabcdefgh1', 'abandoned', 'Retirer l’ancien menu');
    await kept(page, [{ id: old.id, name: old.id }]);
    chat.factory.orders = [...several(), ...Array.from({ length: 8 }, (_, i) => one(`d${i}`, 'delivered', `Livré ${i}`, { closedAt: now - i * 60_000 })), { ...old, closedAt: now - 9e6 }];
    chat.factory.size = 5;
    await page.reload();
    await expect(place(page, old.id)).toHaveText(`${old.id}Introuvable`);
    await place(page, old.id).click();
    await shows(page, 'Retirer l’ancien menu');
    await expect(lit(page)).toHaveText('Retirer l’ancien menuAbandonné');
    await place(page, 'Aujourd’hui').click();
    await expect(place(page, 'Retirer l’ancien menu')).toHaveText('Retirer l’ancien menuAbandonné');
  });
});

test.describe('undo', () => {
  test('Taking a work back moves nothing of what one does elsewhere, and a field keeps its own keys', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), { subjects: [{ ...search }] });
    await hold(page, 'Thème sombre', 'Garder la session');
    await row(page, 'Filtres de recherche').click();
    const field = beside(page).getByRole('textbox');
    await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
    await field.pressSequentially('Une moitié');
    await place(page, 'Garder la session').hover();
    await cross(page, 'Garder la session').click();
    await expect(told(page)).toContainText('Garder la session\u00a0: onglet fermé, son agent continue');
    await expect(field).toBeFocused();
    await page.keyboard.press('ControlOrMeta+z');
    await expect(field).not.toHaveValue('Une moitié');
    await expect.poll(() => names(page)).toEqual(['Thème sombre', 'Filtres de recherche']);
    await field.fill('Une phrase');
    await takeBack(page).click();
    await expect.poll(() => names(page)).toEqual(['Thème sombre', 'Garder la session', 'Filtres de recherche']);
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('Une phrase');
    await expect(lit(page)).toContainText('Filtres de recherche');
    await expect(told(page)).toHaveText('Remis comme avant');
  });

  test('An order opened through its new agent drops the old offer', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { chat } = await start(page, several(), { subjects: [{ ...search }] });
    await row(page, 'Thème sombre').click();
    await page.clock.pauseAt(now + 600_000);
    await cross(page, 'Thème sombre').click();
    await expect(takeBack(page)).toBeVisible();
    chat.factory.orders = several().map((one) => one.id === 'dark' ? { ...one, threadId: search.id } : one);
    await page.clock.runFor(4000);
    await expect(row(page, 'Filtres de recherche')).toHaveCount(0);
    await find(page, 'Nora');
    await expect(name(page)).toHaveText('Nora');
    await expect(told(page)).toHaveCount(0);
  });

  test('It is offered for six seconds, which stop while one points at it or has the keyboard there', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await page.clock.pauseAt(now + 600_000);
    for (const stay of ['nothing', 'pointer', 'keyboard'] as const) {
      const [first] = await names(page);
      await place(page, first).hover();
      await cross(page, first).click();
      await page.clock.runFor(5_000);
      await expect(told(page), stay).toContainText(first);
      if (stay !== 'nothing') {
        if (stay === 'pointer') await told(page).getByText('onglet fermé').hover();
        else await takeBack(page).focus();
        await page.clock.runFor(60_000);
        await expect(told(page), stay).toContainText(first);
        if (stay === 'pointer') await page.mouse.move(0, 0);
        else await takeBack(page).blur();
      }
      await page.clock.runFor(900);
      await expect(told(page), stay).toContainText(first);
      await page.clock.runFor(200);
      await expect(told(page), stay).toHaveCount(0);
      await page.keyboard.press('ControlOrMeta+z');
      await expect.poll(() => names(page), stay).not.toContain(first);
    }
    await expect(cross(page, 'Thème sombre')).toHaveCount(0);
    await row(page, 'Thème sombre').click();
    await cross(page, 'Thème sombre').click();
    await expect(pane(page)).toBeVisible();
    await page.keyboard.press('ControlOrMeta+z');
    await expect(lit(page)).toContainText('Thème sombre');
    await page.clock.runFor(2_500);
    await expect(told(page)).toHaveText('Remis comme avant');
    await page.clock.runFor(200);
    await expect(told(page)).toHaveCount(0);
  });

  test('What one closes next takes the place of what one closed before, which stays closed', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    for (const name of ['Thème sombre', 'Garder la session']) {
      await place(page, name).hover();
      await cross(page, name).click();
      await expect(told(page)).toContainText(`${name}\u00a0: onglet fermé`);
    }
    await expect(told(page)).toHaveCount(1);
    await page.keyboard.press('ControlOrMeta+z');
    await expect.poll(() => names(page)).toEqual(['Garder la session', 'Importer les contacts']);
    await page.keyboard.press('ControlOrMeta+z');
    await expect.poll(() => names(page)).toEqual(['Garder la session', 'Importer les contacts']);
  });

  test('A work that one opens again is offered back no more', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    await page.clock.pauseAt(now + 600_000);
    await place(page, 'Thème sombre').hover();
    await cross(page, 'Thème sombre').click();
    await expect(takeBack(page)).toBeVisible();
    await row(page, 'Thème sombre').click();
    await expect(lit(page)).toContainText('Thème sombre');
    await expect(told(page)).toHaveCount(0);
    await expect.poll(() => names(page)).toEqual(['Garder la session', 'Thème sombre']);
  });

  for (const [width, height] of [[1440, 900], [1024, 768], [700, 800], [1440, 420]])
    test(`At ${width} × ${height} it stands whole over the page, and hides nothing of its foot`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await start(page, several(), { subjects: [{ ...search }] });
      await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts', 'Exporter les factures', 'Filtres de recherche');
      for (const [where, shut] of [['Garder la session', 'Thème sombre'], ['Filtres de recherche', 'Importer les contacts'], ['Aujourd’hui', 'Exporter les factures']]) {
        await place(page, where).click();
        await expect(lit(page)).toContainText(where);
        await place(page, shut).focus();
        await page.keyboard.press('Delete');
        await expect(told(page)).toContainText(shut);
        await expect.poll(() => hides(page), where).toEqual([]);
      }
      await place(page, 'Filtres de recherche').click();
      if (width >= 1200) await beside(page).getByRole('button', { name: 'Écrire à l’agent…' }).click();
      await place(page, 'Garder la session').focus();
      await page.keyboard.press('Delete');
      await page.getByRole('textbox', { name: 'Message direct à Nora' }).fill('Une ligne\n'.repeat(6));
      await expect.poll(() => hides(page), 'a field that grows').toEqual([]);
    });

  test('It comes once, and a line tells what is left of its time, unless one asked for stillness', { tag: '@flow' }, async ({ page }) => {
    await page.addInitScript(() => {
      const came: string[] = [];
      document.addEventListener('animationstart', ({ target, animationName }) => (target as Element).closest('[data-part=undo]') && came.push(animationName));
      Object.assign(window, { came });
    });
    const lines = () => told(page).evaluate((el) => el.getAnimations({ subtree: true }).flatMap(({ effect, playState }) => (effect!.getTiming().duration === 6000 ? [playState] : [])));
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await place(page, 'Thème sombre').focus();
    await page.keyboard.press('Delete');
    await expect.poll(lines).toEqual(['running']);
    const came = () => page.evaluate(() => (window as unknown as { came: string[] }).came);
    await expect.poll(async () => (await came()).sort()).toEqual(['arrive', 'drain']);
    await told(page).getByText('onglet fermé').hover();
    await expect.poll(lines).toEqual(['paused']);
    await page.keyboard.press('Delete');
    await expect(told(page)).toContainText('Garder la session');
    await expect.poll(async () => (await came()).slice(2), 'its line alone starts again').toEqual(['drain']);
    await page.mouse.move(0, 0);
    await expect.poll(lines).toEqual(['running']);
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await expect.poll(lines).toEqual([]);
  });
});

test.describe('keys', () => {
  const field = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });

  /** The same window on another computer. */
  const on = (page: Page, system: 'Macintosh' | 'X11; Linux x86_64') =>
    page.addInitScript((system) => {
      const { userAgent } = navigator;
      Object.defineProperty(navigator, 'userAgent', { get: () => userAgent.replace(/\([^)]*\)/, `(${system})`) });
    }, system);
  /** A key with `Alt`, as the keyboard of its owner tells it. True when what has the focus keeps it. */
  const press = (page: Page, key: Pick<KeyboardEventInit, 'code' | 'key' | 'ctrlKey' | 'shiftKey'>) =>
    page.evaluate((key) => document.activeElement!.dispatchEvent(new KeyboardEvent('keydown', { ...key, altKey: true, bubbles: true, cancelable: true })), key);

  test('Alt and a figure lead to a place, even while one writes, and wherever the figure is printed', { tag: '@flow' }, async ({ page }) => {
    await on(page, 'X11; Linux x86_64');
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    await field(page).fill('Une phrase');
    await page.keyboard.press('Alt+2');
    await expect(lit(page)).toContainText('Garder la session');
    await expect(title(page)).toHaveText('Garder la session');
    await expect(title(page)).toBeFocused();
    await page.keyboard.press('Alt+1');
    await expect(lit(page)).toContainText('Thème sombre');
    await page.keyboard.press('Alt+9');
    await expect(lit(page)).toContainText('Thème sombre');
    // A French keyboard writes its figures with « Maj », and another sign there without it.
    await press(page, { code: 'Digit2', key: 'é' });
    await expect(lit(page)).toContainText('Garder la session');
    await press(page, { code: 'Digit1', key: '1', shiftKey: true });
    await expect(lit(page)).toContainText('Thème sombre');
    // « AltGr » writes a sign: it is no shortcut.
    await press(page, { code: 'Digit2', key: '~', ctrlKey: true });
    await expect(lit(page)).toContainText('Thème sombre');
    await press(page, { code: 'Digit0', key: 'à' });
    await expect(pane(page)).toBeVisible();
    await expect(field(page)).toHaveValue('Une phrase');
    // Nothing moves under what is open over the page.
    await page.keyboard.press('Control+k');
    await expect(page.getByRole('dialog')).toBeVisible();
    await page.keyboard.press('Alt+1');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(lit(page)).toContainText('Aujourd’hui');
  });

  /** There the same keys write `{`, `[` and `«` on a French keyboard. */
  test('On a Mac a field keeps the signs that Option writes, and the same keys lead to a place from anywhere else', { tag: '@flow' }, async ({ page }) => {
    await on(page, 'Macintosh');
    await start(page, several());
    await hold(page, 'Thème sombre');
    await field(page).focus();
    for (const key of [{ code: 'Digit1', key: '' }, { code: 'Digit5', key: '{' }, { code: 'Digit5', key: '[', shiftKey: true }, { code: 'Digit7', key: '«' }])
      expect(await press(page, key), key.key).toBe(true);
    await expect(lit(page)).toContainText('Aujourd’hui');
    await page.keyboard.press('Escape');
    await expect(field(page)).not.toBeFocused();
    expect(await press(page, { code: 'Digit1', key: '' })).toBe(false);
    await expect(lit(page)).toContainText('Thème sombre');
  });

  test('Who dictates turns the keys of one letter off, and keeps the ones with Alt', { tag: '@flow' }, async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('fleet:single-keys', 'off'));
    await start(page, several());
    await hold(page, 'Thème sombre');
    await expect(bar(page).getByRole('button', { name: 'Nouveau travail' })).toHaveAttribute('title', 'Nouveau travail');
    await expect(place(page, 'Aujourd’hui')).toHaveAttribute('aria-keyshortcuts', 'Alt+0');
    await page.keyboard.press('n');
    await expect(lit(page)).toContainText('Aujourd’hui');
    await page.keyboard.press('Alt+1');
    await expect(lit(page)).toContainText('Thème sombre');
    await page.keyboard.press('0');
    await expect(lit(page)).toContainText('Thème sombre');
    await page.keyboard.press('Alt+0');
    await expect(pane(page)).toBeVisible();
  });

  test('The arrows go from place to place and round, N writes a new work, and a field keeps its own keys', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    for (const [key, name] of [
      ['ArrowRight', 'Thème sombre'], ['ArrowRight', 'Garder la session'], ['ArrowRight', 'Aujourd’hui'],
      ['ArrowLeft', 'Garder la session'], ['ArrowLeft', 'Thème sombre'], ['ArrowLeft', 'Aujourd’hui'],
    ]) {
      await page.keyboard.press(key);
      await expect(lit(page)).toContainText(name);
    }
    await field(page).focus();
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('n');
    await expect(field(page)).toHaveValue('n');
    await expect(lit(page)).toContainText('Aujourd’hui');
    await page.keyboard.press('Escape');
    await page.keyboard.press('n');
    await expect(lit(page)).toHaveText('Nouveau travailpas encore lancé');
    await expect(inUsine(page).getByLabel('Demande')).toBeFocused();
    // From a step of an order too: Tab goes over the steps.
    await place(page, 'Thème sombre').click();
    await steps(page).nth(1).focus();
    await page.keyboard.press('ArrowRight');
    await expect(lit(page)).toContainText('Garder la session');
    await expect(title(page)).toBeFocused();
  });

  test('N writes a new work while the first orders are still read', { tag: '@flow' }, async ({ page }) => {
    const { holdRequest } = await start(page, several());
    const orders = holdRequest('orders');
    await page.reload();
    await expect(place(page, 'Aujourd’hui')).toContainText('lecture…');
    await page.keyboard.press('n');
    await expect(inUsine(page)).toContainText('Lecture des ordres…');
    orders.pass();
    await expect(inUsine(page).getByRole('form', { name: 'Nouveau travail' }).getByLabel('Demande')).toBeFocused();
  });

  test('What one scrolls sideways with the keyboard keeps its arrows', { tag: '@flow' }, async ({ page }) => {
    await start(page, several(), {
      prepare: ({ turns }) => turns.push({
        ...{ seq: 1, operation: 'said', conversation: 'global', previous: 0, recipient: 'chief-of-staff', profileIdentity: null },
        ...{ message: 'Où en sont les PR ?', sent: now - 60_000, state: 'answered' as const, finished: now - 50_000 },
        reply: '| Projet | Branche | État | Relecture | Contrôles | Fusion |\n| --- | --- | --- | --- | --- | --- |\n| portail | export-des-factures | prête | acquise | verts | attend |',
      }),
    });
    await hold(page, 'Thème sombre');
    const table = page.getByRole('main').locator(':has(> table)');
    // Chrome gives the keyboard to what scrolls, WebKit does not.
    await table.evaluate((el: HTMLElement) => {
      el.tabIndex = 0;
      el.focus();
    });
    await page.keyboard.press('ArrowRight');
    await expect.poll(() => table.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
    await expect(lit(page)).toContainText('Aujourd’hui');
  });

  test('Suppr closes the tab that has the keyboard, and the one after it takes it', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await place(page, 'Garder la session').focus();
    await page.keyboard.press('Delete');
    expect(await names(page)).toEqual(['Thème sombre', 'Importer les contacts']);
    await expect(place(page, 'Importer les contacts')).toBeFocused();
    await page.keyboard.press('Delete');
    expect(await names(page)).toEqual(['Thème sombre']);
    await expect(place(page, 'Thème sombre')).toBeFocused();
    await page.keyboard.press('Delete');
    expect(await names(page)).toEqual([]);
    await expect(place(page, 'Aujourd’hui')).toBeFocused();
    await page.keyboard.press('Delete');
    await expect(place(page, 'Aujourd’hui')).toBeVisible();
  });

  test('Ctrl Z gives the keyboard back to the tab that Suppr closed, wherever it had gone in the bar', { tag: '@flow' }, async ({ page }) => {
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    for (const [name, next] of [['Thème sombre', 'Garder la session'], ['Garder la session', 'Thème sombre']]) {
      await place(page, name).focus();
      await page.keyboard.press('Delete');
      await expect(place(page, next)).toBeFocused();
      await page.keyboard.press('ControlOrMeta+z');
      await expect(place(page, name)).toBeFocused();
      await expect.poll(() => names(page)).toEqual(['Thème sombre', 'Garder la session']);
    }
    await page.keyboard.press('Delete');
    await takeBack(page).press('Enter');
    await expect(place(page, 'Garder la session')).toBeFocused();
  });

  test('Suppr closes a tab of a narrow window too, where none has a cross', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 500, height: 800 });
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session');
    await expect(cross(page, 'Garder la session')).toHaveCount(0);
    await place(page, 'Garder la session').focus();
    await page.keyboard.press('Delete');
    await expect(place(page, 'Garder la session')).toHaveCount(0);
    await expect(place(page, 'Thème sombre')).toBeFocused();
  });
});

test.describe('thumb', () => {
  test.use(small);
  const works = () => [...several(), merge(), one('guide', 'building', 'Guide')];
  /** Six works in hand on a phone, and the day. */
  async function phone(page: Page, size = small.viewport, orders = works()) {
    await page.setViewportSize(size);
    await pocket(page);
    await bars(page);
    await kept(page, orders.map(({ id, title }) => ({ id, name: title! })), 'atelier/local');
    const rig = await start(page, orders);
    await expect(place(page, 'Aujourd’hui')).toContainText('pour toi');
    await page.evaluate(() => document.fonts.ready);
    return rig;
  }
  const others = (page: Page) => bar(page).locator('[data-tab=others]');
  const list = (page: Page) => page.getByRole('dialog', { name: 'Travaux ouverts' });
  /** What the bar holds, from its left, and what is wrong with its places. */
  const stands = (page: Page) =>
    bar(page).evaluate((nav) => {
      const all = [...nav.querySelectorAll<HTMLElement>('[data-tab], [data-part=new-work], [data-part=close-tab]')].filter((el) => el.checkVisibility());
      const boxes = all.map((el) => el.getBoundingClientRect());
      const says = (el: HTMLElement) => el.querySelector('[data-part=tab-name]')?.textContent ?? el.ariaLabel!;
      const wrong = (bad: (box: DOMRect, i: number) => boolean) => all.filter((_, i) => bad(boxes[i], i)).map(says);
      const { bottom, height } = nav.getBoundingClientRect();
      return {
        holds: all.map(says),
        over: wrong(({ left }, i) => i > 0 && !all[i].matches('[data-part=close-tab]') && left < boxes[i - 1].right - 0.5),
        outside: wrong(({ left, right }) => left < -0.5 || right > innerWidth + 0.5),
        small: wrong(({ width, height }) => Math.min(width, height) < 44),
        under: Math.round(innerHeight - bottom),
        height: Math.round(height),
      };
    });

  for (const [width, height, bare, shown] of [
    [360, 780, 58, ['Guide', '5 autres']],
    [390, 844, 58, ['Guide', '5 autres']],
    [430, 932, 58, ['Guide', '5 autres']],
    [844, 390, 44, ['Garder la session', 'Exporter les factures en CSV', 'Notifications par mail', 'Guide', '2 autres']],
    [780, 360, 44, ['Exporter les factures en CSV', 'Notifications par mail', 'Guide', '3 autres']],
  ] as const)
    test(`At ${width} × ${height} the bar is one line under the page, of whole places`, { tag: '@flow' }, async ({ page }) => {
      await phone(page, { width, height });
      const fine = { over: [], outside: [], small: [], under: 24, height: bare };
      await expect.poll(() => stands(page)).toEqual({ ...fine, holds: ['Aujourd’hui', ...shown, 'Nouveau travail'] });
      expect(await unfit(page)).toEqual([]);
      expect(await shapes(page)).toEqual([]);
      expect((await pane(page).boundingBox())!.y, 'nothing is left of the bar over the page').toBe(32);
      await visit(page, 'Mes PR');
      await expect.poll(async () => (await stands(page)).holds).toContain('Fermer, revenir à la journée');
      const view = await stands(page);
      expect(view).toEqual({ ...fine, holds: view.holds });
      await bar(page).getByRole('button', { name: 'Fermer, revenir à la journée' }).tap();
      await expect(pane(page)).toBeVisible();
    });

  test('It keeps the work that one opened last, and the others are behind their number', { tag: '@flow' }, async ({ page }) => {
    await phone(page);
    await expect(others(page)).toHaveText('5 autres1 pour toi');
    await others(page).tap();
    await expect(list(page).getByRole('listitem')).toHaveCount(6);
    await expect(list(page).locator('[data-part=hand]').first()).toBeFocused();
    await expect(list(page).locator('[data-part=hand]').last()).toHaveText('GuideÉcrit le code');
    expect(await unfit(page)).toEqual([]);
    await list(page).getByRole('button', { name: /^Notifications par mail/ }).tap();
    await expect(list(page)).toHaveCount(0);
    await expect(lit(page)).toHaveText('Notifications par mailPrêt à fusionner');
    await expect(title(page)).toHaveText('Notifications par mail');
    await expect(title(page)).toBeFocused();
    await expect(others(page)).toHaveText('5 autresouverts');
    await place(page, 'Aujourd’hui').tap();
    await expect(place(page, 'Notifications par mail')).toBeVisible();
    // The back button shuts the list, and leaves the page under it.
    await others(page).tap();
    await expect(list(page)).toBeVisible();
    await goBack(page);
    await expect(list(page)).toHaveCount(0);
    await expect(lit(page)).toContainText('Aujourd’hui');
  });

  test('The way back from a work that starts is the one that led to its page last', { tag: '@flow' }, async ({ page }) => {
    const { holdRequest } = await phone(page, undefined, [one('guide', 'building', 'Guide')]);
    await visit(page, 'Fleet');
    await bar(page).getByRole('button', { name: 'Nouveau travail' }).tap();
    const form = inUsine(page).getByRole('form', { name: 'Nouveau travail' });
    await form.getByLabel('Demande').fill('Garder la session');
    const act = holdRequest('order');
    await form.getByRole('button', { name: 'Lancer sur portail' }).tap();
    await expect.poll(act.waiting).toBe(true);
    await place(page, 'Aujourd’hui').tap();
    await visit(page, 'Usine');
    act.pass();
    await expect(lit(page)).toContainText('Garder la session');
    await goBack(page);
    await expect(lit(page)).toContainText('Aujourd’hui');
  });

  test('A finger closes the works in the list, one after the other', { tag: '@flow' }, async ({ page }) => {
    await phone(page, undefined, several());
    await place(page, 'Exporter les factures').tap();
    await expect(cross(page, 'Exporter les factures')).toHaveCount(0);
    await others(page).tap();
    const row = (name: string) => list(page).getByRole('listitem').filter({ hasText: name });
    const shut = (name: string) => row(name).getByRole('button', { name: `Fermer l’onglet ${name}` });
    await expect(row('Exporter les factures').locator('[aria-current=page]')).toHaveCount(1);
    await shut('Garder la session').tap();
    await expect(shut('Exporter les factures')).toBeFocused();
    // The one that shows leads to the day, under the list.
    await shut('Exporter les factures').tap();
    await expect(list(page).getByRole('listitem')).toHaveCount(2);
    await expect(shut('Importer les contacts')).toBeFocused();
    await expect(page.locator('[data-part=thumb] [aria-current=page]')).toContainText('Aujourd’hui');
    await shut('Importer les contacts').tap();
    await shut('Thème sombre').tap();
    await expect(list(page)).toHaveCount(0);
    expect((await stands(page)).holds).toEqual(['Aujourd’hui', 'Nouveau travail']);
    // It does not come back by itself with the next work.
    await pane(page).locator('[data-item]').filter({ hasText: 'Garder la session' }).tap();
    await expect(lit(page)).toContainText('Garder la session');
    await expect(list(page)).toHaveCount(0);
  });

  test('Back closes the list before a restored exchange', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const orders = [one('dark', 'building', 'Thème sombre'), one('filters', 'building', 'Filtres', { threadId: search.id })];
    await kept(page, orders.map(({ id, title }) => ({ id, name: title! })), 'atelier/local');
    await start(page, orders, { subjects: [{ ...search }] });
    await place(page, 'Filtres').tap();
    await agent(page).getByRole('button', { name: 'Échange', exact: true }).tap();
    await lit(page).tap();
    await list(page).getByRole('button', { name: 'Fermer l’onglet Filtres' }).tap();
    await list(page).getByRole('button', { name: 'Annuler' }).tap();
    await goBack(page);
    await expect(list(page)).toHaveCount(0);
    await expect(agent(page).getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await goBack(page);
    await expect(title(page)).toHaveText('Filtres');
  });

  test('The undo shortcut works in the open list too', { tag: '@flow' }, async ({ page }) => {
    await phone(page, undefined, several());
    await others(page).tap();
    await list(page).getByRole('button', { name: 'Fermer l’onglet Garder la session' }).tap();
    await expect(list(page).getByRole('button', { name: 'Annuler' })).toBeVisible();
    await page.keyboard.press('ControlOrMeta+z');
    await expect(list(page).getByRole('status')).toHaveText('Remis comme avant');
  });

  test('A finger takes back in the list what it has just closed there', { tag: '@flow' }, async ({ page }) => {
    await phone(page, undefined, several());
    await place(page, 'Exporter les factures').tap();
    await others(page).tap();
    const rows = list(page).locator('[data-part=hand] .font-medium');
    const all = await rows.allTextContents();
    const back = list(page).getByRole('status').getByRole('button', { name: 'Annuler' });
    for (const name of ['Garder la session', 'Exporter les factures en CSV']) {
      await list(page).getByRole('button', { name: `Fermer l’onglet ${name}` }).tap();
      await expect(rows).toHaveCount(3);
      await expect(list(page).getByRole('status')).toContainText('Onglet fermé');
      await expect.poll(() => unfit(page)).toEqual([]);
      await back.tap();
      await expect(rows).toHaveText(all);
      await expect(list(page).locator('[data-part=hand]').filter({ hasText: name })).toBeFocused();
      await expect(list(page).locator('[aria-current=page]')).toContainText('Exporter les factures');
      await expect(back).toHaveCount(0);
    }
    await expect(list(page).getByRole('heading', { name: 'Travaux ouverts' })).toHaveCount(1);
    await goBack(page);
    await expect(title(page)).toHaveText('Exporter les factures en CSV');
  });

  for (const [width, height] of [[390, 844], [844, 390]])
    test(`At ${width} × ${height} what a finger closed last is offered back over the bar`, { tag: '@flow' }, async ({ page }) => {
      await phone(page, { width, height }, [one('dark', 'building', 'Thème sombre'), one('guide', 'building', 'Guide')]);
      const close = (name: string) => list(page).getByRole('button', { name: `Fermer l’onglet ${name}` }).tap();
      await place(page, 'Guide').tap();
      await lit(page).tap();
      await close('Guide');
      await expect(told(page)).toHaveCount(0);
      await list(page).getByRole('button', { name: /^Thème sombre/ }).tap();
      await expect(title(page)).toHaveText('Thème sombre');
      await expect(told(page)).toContainText('Guide\u00a0: onglet fermé');
      await expect.poll(() => hides(page)).toEqual([]);
      await expect.poll(() => unfit(page)).toEqual([]);
      await lit(page).tap();
      await close('Thème sombre');
      await expect(list(page)).toHaveCount(0);
      await expect(told(page)).toContainText('Thème sombre\u00a0: onglet fermé');
      await expect.poll(() => hides(page)).toEqual([]);
      await expect.poll(() => unfit(page)).toEqual([]);
      await expect(told(page)).not.toContainText('Ctrl');
      await takeBack(page).tap();
      await expect(lit(page)).toContainText('Thème sombre');
      await expect(title(page)).toHaveText('Thème sombre');
    });

  test('A press on the work that shows opens the list too, where one closes the last one', { tag: '@flow' }, async ({ page }) => {
    await phone(page, { width: 844, height: 390 }, [one('guide', 'building', 'Guide')]);
    await expect(others(page)).toHaveCount(0);
    await place(page, 'Guide').tap();
    await expect(lit(page)).toContainText('Guide');
    await expect(list(page)).toHaveCount(0);
    await lit(page).tap();
    await expect(list(page).getByRole('listitem')).toHaveCount(1);
    await list(page).getByRole('button', { name: 'Fermer l’onglet Guide' }).tap();
    await expect(list(page)).toHaveCount(0);
    await expect(pane(page)).toBeVisible();
    expect((await stands(page)).holds).toEqual(['Aujourd’hui', 'Nouveau travail']);
  });

  test('A bar that is behind its number calls, and holds the work that shows', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await phone(page, undefined, several());
    await place(page, 'Exporter les factures').tap();
    chat.factory.orders = [{ ...merge(), id: 'dark', title: 'Thème sombre' }, ...several().slice(1)];
    await expect(others(page)).toHaveText('3 autres1 pour toi');
    await expect.poll(() => calls(page)).toEqual(['3 autres']);
    await enlarge(page, 2);
    await expect(others(page)).toHaveText('4 travaux1 pour toi');
    await expect(others(page)).toHaveAttribute('aria-current', 'page');
  });

  for (const [width, height, holds] of [
    [360, 780, ['Aujourd’hui', '6 travaux']],
    [390, 844, ['Aujourd’hui', '6 travaux', 'Nouveau travail']],
    [844, 390, ['Aujourd’hui', 'Guide', '5 autres', 'Nouveau travail']],
  ] as const)
    test(`With a text twice as large, ${width} px wide, no name is cut: their number takes their place`, { tag: '@flow' }, async ({ page }) => {
      await phone(page, { width, height });
      await enlarge(page, 2);
      await expect.poll(() => stands(page)).toMatchObject({ holds, over: [], outside: [], small: [], under: 24 });
      expect(await bar(page).locator('[data-part=tab-name]').evaluateAll((all) => all.filter((el) => el.scrollWidth > el.clientWidth + 1).map((el) => el.textContent))).toEqual([]);
      await others(page).tap();
      const create = list(page).getByRole('button', { name: 'Nouveau travail' });
      await expect(create).toHaveCount(width < 380 ? 1 : 0);
      expect(await unfit(page)).toEqual([]);
      await page.keyboard.press('Escape');
      await visit(page, 'Mes PR');
      const leave = bar(page).getByRole('button', { name: 'Fermer, revenir à la journée' });
      await expect(leave).toBeInViewport({ ratio: 1 });
      expect(await stands(page)).toMatchObject({ over: [], outside: [], small: [] });
      // Upright a page leaves the room of its name, which its head says too.
      await expect.poll(() => lit(page).locator('[data-part=tab-name]').evaluate((el) => el.clientWidth > 1)).toBe(width > height);
      if (width > 380) return;
      await leave.tap();
      await others(page).tap();
      await create.tap();
      await expect(inUsine(page).getByRole('form', { name: 'Nouveau travail' })).toBeVisible();
    });

  test('It leaves its room to the keyboard until the keyboard has gone, not until the field has', { tag: '@flow' }, async ({ page }) => {
    await phone(page);
    const field = page.getByRole('textbox', { name: 'Message à Fleet' });
    await field.tap();
    await expect(bar(page)).toBeInViewport({ ratio: 1 });
    await page.setViewportSize({ width: 360, height: 456 });
    await expect(bar(page)).not.toBeInViewport();
    await field.blur();
    await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
    await expect(bar(page)).not.toBeInViewport();
    await page.setViewportSize(small.viewport);
    await expect(bar(page)).toBeInViewport({ ratio: 1 });
    // A window that shares the screen with another one is no keyboard.
    await page.setViewportSize({ width: 360, height: 456 });
    await expect(bar(page)).toBeInViewport({ ratio: 1 });
  });

  test('A phone that turns as its keyboard comes or leaves tells one from the other', { tag: '@flow' }, async ({ page }) => {
    await phone(page);
    await page.getByRole('textbox', { name: 'Message à Fleet' }).tap();
    for (const [width, height, keyboard] of [[780, 160, true], [360, 780, false], [360, 456, true], [780, 360, false]] as const) {
      await page.setViewportSize({ width, height });
      const seen = expect(bar(page), `${width} x ${height}`);
      if (keyboard) await seen.not.toBeInViewport();
      else await seen.toBeInViewport({ ratio: 1 });
    }
  });

  test('The search, the other views and the computer stand in the head of the day', { tag: '@flow' }, async ({ page }) => {
    await phone(page);
    const tools = [page.getByRole('button', { name: 'Chercher' }), otherViews(page), source(page)];
    for (const tool of tools) {
      await expect(pane(page).locator(tool)).toBeInViewport({ ratio: 1 });
      const { width, height } = (await tool.boundingBox())!;
      expect(Math.min(width, height)).toBeGreaterThanOrEqual(44);
    }
    await place(page, 'Guide').tap();
    for (const tool of tools) await expect(tool).toHaveCount(0);
  });
});

for (const [held, use, size] of [
  ['a phone', small, small.viewport],
  ['a window of one page', {}, { width: 1024, height: 800 }],
] as const)
  test.describe(() => {
    test.use(use);
    test(`On ${held} the page of an agent leaves the bar in its place`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(size);
      await start(page, several(), { subjects: [{ ...search }] });
      const before = await bar(page).boundingBox();
      await row(page, 'Filtres de recherche').click();
      await expect(name(page)).toHaveText('Nora');
      await expect(lit(page)).toContainText('Filtres de recherche');
      expect(await bar(page).boundingBox()).toEqual(before);
      const [head, over] = [(await name(page).boundingBox())!, before!];
      expect(head.y >= over.y + over.height || head.y + head.height <= over.y, 'its head is beside the bar, not over it').toBe(true);
      await place(page, 'Aujourd’hui').click();
      await expect(pane(page)).toBeVisible();
    });
  });

test.describe('move', () => {
  const running = (page: Page, selector: string) =>
    page.evaluate((selector) => {
      const root = document.querySelector(selector);
      return root
        ? root
            .getAnimations({ subtree: true })
            .filter((a) => !(a instanceof CSSTransition))
            .map((a) => {
              const effect = a.effect as KeyframeEffect;
              const timing = effect.getTiming();
              return {
                duration: Number(timing.duration),
                delay: Number(timing.delay),
                keys: effect.getKeyframes().map((frame) => Object.keys(frame).filter((k) => !['offset', 'computedOffset', 'easing', 'composite'].includes(k))),
              };
            })
        : [];
    }, selector);

  test('Closing and taking back a tab animates only while the page stays the same, and nothing moves when the page changes', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await start(page, several());
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await place(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');

    // Closing another tab while staying on Thème sombre: ghost fades out (120 ms), neighbour glides (180 ms).
    await place(page, 'Garder la session').hover();
    const onClose = await cross(page, 'Garder la session').evaluate((button: HTMLElement) => {
      button.click();
      return document
        .querySelector('nav[aria-label="Travaux ouverts"]')!
        .getAnimations({ subtree: true })
        .filter((a) => !(a instanceof CSSTransition))
        .map((a) => {
          const effect = a.effect as KeyframeEffect;
          const timing = effect.getTiming();
          return {
            duration: Number(timing.duration),
            delay: Number(timing.delay),
            keys: effect.getKeyframes().map((frame) => Object.keys(frame).filter((k) => !['offset', 'computedOffset', 'easing', 'composite'].includes(k))),
          };
        });
    });
    expect(onClose).toContainEqual(expect.objectContaining({ duration: 120, keys: expect.arrayContaining([expect.arrayContaining(['opacity'])]) }));
    expect(onClose).toContainEqual(expect.objectContaining({ duration: 180, keys: expect.arrayContaining([expect.arrayContaining(['translate'])]) }));

    /** One taken back while its neighbour has not moved yet has nothing to make room for. */
    await bar(page).evaluate((nav) => Promise.all(nav.getAnimations({ subtree: true }).filter((a) => a.effect?.getTiming().duration === 180).map((a) => a.finished)));
    // Taking it back while staying on Thème sombre: restored tab fades in (180 ms), neighbour glides (180 ms).
    const undoBtn = page.getByRole('button', { name: 'Annuler' });
    await expect(undoBtn).toBeVisible();
    const onRestore = await undoBtn.evaluate((button: HTMLElement) => {
      button.click();
      return document
        .querySelector('nav[aria-label="Travaux ouverts"]')!
        .getAnimations({ subtree: true })
        .filter((a) => !(a instanceof CSSTransition))
        .map((a) => {
          const effect = a.effect as KeyframeEffect;
          const timing = effect.getTiming();
          return {
            duration: Number(timing.duration),
            delay: Number(timing.delay),
            keys: effect.getKeyframes().map((frame) => Object.keys(frame).filter((k) => !['offset', 'computedOffset', 'easing', 'composite'].includes(k))),
          };
        });
    });
    expect(onRestore).toContainEqual(expect.objectContaining({ duration: 180, keys: expect.arrayContaining([expect.arrayContaining(['opacity'])]) }));
    expect(onRestore).toContainEqual(expect.objectContaining({ duration: 180, keys: expect.arrayContaining([expect.arrayContaining(['translate'])]) }));

    // Switching tabs changes the page: the bar is at its new places in the first frame.
    await place(page, 'Importer les contacts').click();
    expect(await running(page, 'nav[aria-label="Travaux ouverts"]')).toEqual([]);

    // Closing the open tab changes the page to the day: nothing in the bar moves.
    await cross(page, 'Importer les contacts').click();
    expect(await running(page, 'nav[aria-label="Travaux ouverts"]')).toEqual([]);
  });

  test('The bead walks along its ring when a step passes, then closes on a check at the merge', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    const [dark, ...others] = several();
    const { chat } = await start(page, [one('dark', 'building', 'Thème sombre'), ...others]);
    await row(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');

    // Step advances from building (1) to checking (2): bead and arcs animate over pass (240 ms).
    chat.factory.orders = [one('dark', 'checking', 'Thème sombre', { who: 'github', movedAt: now + 1 }), ...others];
    await expect(place(page, 'Thème sombre')).toContainText('Contrôles');
    const onStep = await running(page, 'nav [data-lit] svg[data-part=ring]');
    expect(onStep.length).toBeGreaterThanOrEqual(2);
    expect(onStep).toContainEqual(expect.objectContaining({ duration: 240, keys: expect.arrayContaining([expect.arrayContaining(['transform'])]) }));
    expect(onStep).toContainEqual(expect.objectContaining({ duration: 240, keys: expect.arrayContaining([expect.arrayContaining(['strokeDasharray'])]) }));

    // Merge: ring closes (240 ms) and check draws (180 ms, delayed 192 ms).
    chat.factory.orders = [one('dark', 'delivered', 'Thème sombre', { movedAt: now + 2 }), ...others];
    await expect(place(page, 'Thème sombre')).toContainText('Fusionné');
    const onMerge = await running(page, 'nav [data-lit] svg[data-part=ring]');
    expect(onMerge).toContainEqual(expect.objectContaining({ duration: 240 }));
    expect(onMerge).toContainEqual(expect.objectContaining({ duration: 180, delay: 192 }));
  });

  test('With reduced motion neither the tabs nor the ring travel', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    const [, ...others] = several();
    const { chat } = await start(page, [one('dark', 'building', 'Thème sombre'), ...others]);
    await hold(page, 'Thème sombre', 'Garder la session', 'Importer les contacts');
    await place(page, 'Thème sombre').click();
    await place(page, 'Garder la session').hover();
    await cross(page, 'Garder la session').click();
    expect(await running(page, 'nav[aria-label="Travaux ouverts"]')).toEqual([]);
    await page.getByRole('button', { name: 'Annuler' }).click();
    expect(await running(page, 'nav[aria-label="Travaux ouverts"]')).toEqual([]);
    chat.factory.orders = [one('dark', 'checking', 'Thème sombre', { who: 'github', movedAt: now + 1 }), ...others];
    await expect(place(page, 'Thème sombre')).toContainText('Contrôles');
    expect(await running(page, 'nav [data-lit] svg[data-part=ring]')).toEqual([]);
  });

  test('A board reading after scrolling the bar does not glide unchanged tabs', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.setViewportSize({ width: 900, height: 800 });
    const many = Array.from({ length: 12 }, (_, i) => one('w' + i, 'building', 'Travail ' + i));
    await kept(page, many.map(({ id, title }) => ({ id, name: title! })));
    const { chat } = await start(page, many);
    const list = page.locator('nav [data-part=tabs]');
    await expect(list).toBeVisible();
    await list.evaluate((el) => {
      el.scrollLeft = 300;
    });
    await page.evaluate(() => {
      const seen: string[] = [];
      (window as unknown as { __tabAnims?: string[] }).__tabAnims = seen;
      const was = Element.prototype.animate;
      Element.prototype.animate = function (k, o) {
        if (this.matches('.tab')) seen.push(this.textContent + JSON.stringify(k));
        return was.call(this, k, o);
      };
    });
    chat.factory.orders = [one('w3', 'checking', 'Travail 3', { who: 'github', movedAt: now + 1 }), ...many.filter(({ id }) => id !== 'w3')];
    await poll(page);
    await expect(place(page, 'Travail 3')).toContainText('Contrôles');
    expect(await page.evaluate(() => (window as unknown as { __tabAnims?: string[] }).__tabAnims)).toEqual([]);
  });

  test('Ghosts are inert, back-to-back closes keep data-moving, and foreign animations stay running', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await kept(page, several().map(({ id, title }) => ({ id, name: title! })));
    await start(page, several());
    await place(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');

    const result = await page.evaluate(async () => {
      const frame = () => new Promise(requestAnimationFrame);
      const foreignTarget = [...document.querySelectorAll<HTMLElement>('nav [data-part=tabs] .tab')].find((el) =>
        el.textContent?.includes('Exporter'),
      )!;
      const foreign = foreignTarget.animate([{ opacity: 1 }, { opacity: 0.99 }], { duration: 1500 });
      const close = (n: string) => document.querySelector<HTMLElement>(`[aria-label*="Fermer l’onglet ${n}"]`)!.click();
      close('Importer');
      await frame();
      const ghostButtons = [...document.querySelectorAll<HTMLElement>('[data-part=tab-ghosts] button')];
      const ghostFocused = ghostButtons.some((b) => {
        b.focus();
        return document.activeElement === b;
      });
      const ghostInert = document.querySelector('[data-part=tab-ghosts]')?.hasAttribute('inert') ?? false;
      close('Garder');
      await frame();
      await frame();
      const glidingHasMoving = [...document.querySelectorAll<HTMLElement>('nav [data-part=tabs] .tab')]
        .filter((el) => el.getAnimations().some((a) => !(a instanceof CSSTransition) && a !== foreign))
        .every((el) => 'moving' in el.dataset);
      const foreignState = foreign.playState;
      foreign.cancel();
      return { ghostCount: ghostButtons.length, ghostFocused, ghostInert, glidingHasMoving, foreignState };
    });
    expect(result).toEqual({
      ghostCount: expect.any(Number),
      ghostFocused: false,
      ghostInert: true,
      glidingHasMoving: true,
      foreignState: 'running',
    });
    expect(result.ghostCount).toBeGreaterThan(0);
  });

  test.describe('wide phone mount', () => {
    test.use({ viewport: { width: 740, height: 360 }, isMobile: true, hasTouch: true });
    test('On a wide phone the bar does not animate on initial mount', { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await pocket(page);
      await page.addInitScript(() => {
        const seen: string[] = [];
        (window as unknown as { __mountAnims?: string[] }).__mountAnims = seen;
        const was = Element.prototype.animate;
        Element.prototype.animate = function (k, o) {
          if (this.matches('.tab')) seen.push((this.textContent ?? '') + JSON.stringify(k));
          return was.call(this, k, o);
        };
      });
      await kept(page, several().map(({ id, title }) => ({ id, name: title! })), 'atelier/local');
      await start(page, several());
      await expect(bar(page).locator('[data-tab]').first()).toBeVisible();
      await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      expect(await page.evaluate(() => (window as unknown as { __mountAnims?: string[] }).__mountAnims)).toEqual([]);
    });
  });

  test('Closing a tab in a scrolled bar keeps its right neighbour in place and puts the ghost where the tab was', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await page.setViewportSize({ width: 900, height: 800 });
    const many = Array.from({ length: 12 }, (_, i) => one('w' + i, 'building', 'Travail n' + i + '.'));
    await kept(page, many.map(({ id, title }) => ({ id, name: title! })));
    await start(page, many);
    const list = page.locator('nav [data-part=tabs]');
    await expect(list).toBeVisible();

    const measure = (target: string) =>
      page.evaluate((name) => {
        const all = [...document.querySelectorAll<HTMLElement>('nav [data-part=tabs] .tab')];
        const x = (el: Element) => Math.round(el.getBoundingClientRect().left);
        const gone = all.find((el) => el.textContent!.includes(name))!;
        const next = gone.nextElementSibling!;
        const prev = gone.previousElementSibling!;
        const before = { gone: x(gone), next: x(next), prev: x(prev) };
        gone.querySelector<HTMLElement>('[data-part=close-tab]')!.click();
        const ghost = document.querySelector('[data-part=tab-ghosts] > *');
        const first = { ghost: ghost ? x(ghost) : null, next: x(next), prev: x(prev) };
        return { before, first };
      }, target);

    // Scrolled to the end on the day: closing n9 clamps scrollLeft, so n10 stays put and the ghost stands where n9 was.
    await list.evaluate((el) => (el.scrollLeft = 9999));
    await expect.poll(() => list.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const atEnd = await measure('n9.');
    expect(Math.abs(atEnd.first.ghost! - atEnd.before.gone)).toBeLessThanOrEqual(2);
    expect(Math.abs(atEnd.first.next - atEnd.before.next)).toBeLessThanOrEqual(2);
    expect(Math.abs(atEnd.first.prev - atEnd.before.prev)).toBeLessThanOrEqual(2);

    // Scrolled to the middle with a work open: closing n3 re-centres n5, yet the ghost and neighbours start from where they stood.
    await place(page, 'Travail n5.').click();
    await expect(title(page)).toHaveText('Travail n5.');
    await list.evaluate((el) => (el.scrollLeft = 200));
    await expect.poll(() => list.evaluate((el) => Math.round(el.scrollLeft))).toBe(200);
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const atMid = await measure('n3.');
    expect(Math.abs(atMid.first.ghost! - atMid.before.gone)).toBeLessThanOrEqual(2);
    expect(Math.abs(atMid.first.next - atMid.before.next)).toBeLessThanOrEqual(2);
    expect(Math.abs(atMid.first.prev - atMid.before.prev)).toBeLessThanOrEqual(2);
  });

  test('A redraw during a tab glide lets the running glide finish', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    await kept(page, several().map(({ id, title }) => ({ id, name: title! })));
    await start(page, several());
    await place(page, 'Thème sombre').click();
    await expect(title(page)).toHaveText('Thème sombre');

    const keptMoving = await page.evaluate(async () => {
      const frame = () => new Promise(requestAnimationFrame);
      const active = () =>
        [...document.querySelectorAll<HTMLElement>('nav [data-part=tabs] .tab')].flatMap((el) =>
          el.getAnimations().filter((a) => !(a instanceof CSSTransition)),
        );
      document.querySelector<HTMLElement>('[aria-label*="Fermer l’onglet Importer"]')!.click();
      await frame();
      const before = active().length;
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '?', bubbles: true }));
      await new Promise((r) => setTimeout(r, 0));
      const after = active().length;
      const dialogOpen = !!document.querySelector('[role=dialog], dialog[open]');
      return { before, after, dialogOpen };
    });
    expect(keptMoving.dialogOpen).toBe(true);
    expect(keptMoving.before).toBeGreaterThan(0);
    expect(keptMoving.after).toBe(keptMoving.before);
  });
});

test('An agent shared by two missions still marks its draft on its tab', { tag: '@flow' }, async ({ page }) => {
  await start(page, [one('dark', 'building', 'Thème sombre', { threadId: 't-shared' }), ...several().slice(1)], {
    subjects: [{ ...search, id: 't-shared', agent: 'Nora', slug: 'theme-sombre' }],
    adjust(board) {
      const m0 = board.desktop.missions[0];
      const member = m0.members.find((m) => m.id === 't-shared');
      if (member) {
        board.desktop.missions.push({ ...m0, id: 'mission-2', members: [{ ...member }] });
      }
    },
  });
  await place(page, 'Aujourd’hui').click();
  await row(page, 'Thème sombre').click();
  const field = page.getByRole('region', { name: 'Ordre', exact: true }).getByRole('textbox');
  await field.fill('Pense aux accents.');
  await place(page, 'Aujourd’hui').click();
  await expect(place(page, 'Thème sombre')).toContainText('Brouillon');
});
