import { expect, test, type Page } from '@playwright/test';
import {
  appWindow,
  awake,
  choose,
  headline,
  here,
  open,
  openCheck,
  otherViews,
  places,
  readingLine,
  recall,
  request,
  reviewChoices,
  seedMessages,
  sends,
  stopped,
  today,
  viewOf,
  visit,
} from './rig';
import { personal } from './personal';

// Show the scrollbars, which the runner hides: their width is what used to shift the column.
test.use({
  launchOptions: { executablePath: process.env.CHROMIUM_PATH, ignoreDefaultArgs: ['--hide-scrollbars'] },
});

const zoom = (page: Page, px: number) => page.addStyleTag({ content: `:root {font-size:${px}px}` });
const ink = (page: Page) => page.evaluate(() => getComputedStyle(document.body).color);

const keys = [
  ['Mes PR', '2'],
  ['Reviews', '3'],
  ['Fleet', '1'],
] as const;

test('each view shows its key and names the scroller', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  await otherViews(page).click();
  await expect(page.getByRole('menuitem').locator('kbd')).toHaveText(['1', '2', '3']);
  for (const [name, key] of keys) await expect(viewOf(page, name)).toHaveAttribute('aria-keyshortcuts', key);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  for (const [name, key] of keys) {
    await page.keyboard.press(key);
    await expect(here(page)).toHaveAccessibleName(name);
    await expect(page.getByRole('main', { name: 'Fleet · ' + name })).toBeVisible();
  }
  /** The day has its own scroller, beside the conversation. */
  await expect(today(page)).toHaveAttribute('aria-keyshortcuts', '0');
  await page.keyboard.press('0');
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
  await expect(page.getByRole('region', { name: 'Aujourd’hui', exact: true })).toBeVisible();
  await expect(page.getByRole('main', { name: 'Conversation avec Fleet' })).toBeVisible();
});

test('a waiting decision is counted on the day, from every space', { tag: '@flow' }, async ({ page }) => {
  let waiting = true;
  const { refresh } = await open(page, (board) => {
    if (!waiting) board.needsYou.questions.items = [];
  });
  for (const key of ['p', 'r', 'a', 'f']) {
    await page.keyboard.press(key);
    await expect(today(page)).toHaveAccessibleName('Aujourd’hui 13 pour toi');
    await expect(today(page).getByText('13 pour toi')).toHaveCSS('color', await ink(page));
  }
  waiting = false;
  await refresh();
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 5 pour toi');
});

test('1 on Fleet moves to the headline, where a digit answers', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { eligible: true });
  const card = page.locator('[data-part=ask-decision]');
  const options = card.locator('input[type=radio]');
  await expect(options.first()).toBeVisible();
  // From another space, the first press only comes back.
  await visit(page, 'Mes PR');
  await page.keyboard.press('1');
  await expect(card.locator('input:checked')).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.down('1');
  await expect(headline(page)).toBeFocused();
  // A held key repeats: it must not choose on its own.
  await page.keyboard.down('1');
  await expect(card.locator('input:checked')).toHaveCount(0);
  await page.keyboard.up('1');
  await page.keyboard.press('2');
  await expect(options.nth(1)).toBeChecked();
});

test('a choice scrolled out of view is shown when a digit makes it and before Enter sends it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 650 });
  const rig = await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 9) });
  const card = page.locator('[data-part=ask-decision]');
  const main = page.getByRole('main');
  const away = () => main.evaluate((el) => {
    el.scrollTop = 0;
  });
  const calls = rig.chat.decisions.calls;
  const step = card.getByText(/^Question \d sur/);
  await expect(headline(page)).toBeFocused();
  await expect(page.locator('[data-part=message]')).toHaveCount(9);
  await away();
  await expect(card).not.toBeInViewport();
  await page.keyboard.press('2');
  const chosen = card.locator('input:checked');
  await expect(chosen).toBeInViewport();
  await expect(chosen).toBeFocused();
  await expect(card.locator('[data-part=option]').nth(1).locator('input')).toBeChecked();
  const before = await step.textContent();
  await away();
  await expect(chosen).not.toBeInViewport();
  const sent = calls.length;
  await page.keyboard.down('Enter');
  // A held key repeats: it only shows the choice.
  await page.keyboard.down('Enter');
  await page.keyboard.up('Enter');
  await expect(chosen).toBeInViewport();
  await expect(step).toHaveText(before!);
  expect(calls).toHaveLength(sent);
  await page.keyboard.press('Enter');
  await expect(step).not.toHaveText(before!);
});

for (const [width, height] of [[1000, 650], [1512, 944]])
  test(`from the headline the keys that read move the conversation, and p leaves, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 20) });
    const main = page.getByRole('main');
    /** Where a key leaves the page, once the browser tells the end of its scroll: a second one pressed before would shorten it. */
    const press = async (key: string) => {
      const scroll = await main.evaluateHandle((el) => {
        const from = el.scrollTop;
        return {
          end: new Promise<number>((done) => {
            el.addEventListener('scrollend', () => { if (el.scrollTop !== from) done(el.scrollTop); });
          }),
        };
      });
      await page.keyboard.press(key);
      return scroll.evaluate(({ end }) => end);
    };
    await expect(page.locator('[data-part=message]')).toHaveCount(20);
    await expect(headline(page)).toBeFocused();
    expect(await press('Home')).toBe(0);
    const once = await press('Space');
    expect(once).toBeGreaterThan(200);
    const twice = await press('PageDown');
    expect(twice).toBeGreaterThan(once + 200);
    expect(await press('Shift+Space')).toBeLessThan(twice - 200);
    await page.keyboard.press('ArrowUp');
    await expect(headline(page)).toBeFocused();
    await expect(page.locator('[data-part=ask-decision] input:checked')).toHaveCount(0);
    await page.keyboard.press('p');
    await expect(page.locator('nav [aria-current=page]')).toContainText('Mes PR');
  });

test('a digit past the last option leaves the decision open', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { eligible: true });
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.locator('input[data-option-input]').first()).toBeVisible();
  await expect(headline(page)).toBeFocused();
  expect(await card.locator('input[data-option-input], button[data-option-other]').count()).toBeLessThan(4);
  await page.keyboard.press('4');
  await expect(headline(page)).toBeFocused();
  await expect(page.locator('nav [aria-current=page]')).toContainText('Fleet');
  await expect(card.locator('input:checked')).toHaveCount(0);
});

test('Enter shows a review scrolled out of its list before it opens it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 700 });
  await open(page, (board) => {
    personal(board);
    board.prs!.requests = Array.from({ length: 24 }, (_, i) => ({ repo: 'atelier/app', number: 100 + i, title: `Avis ${i} de plus` }));
  }, true, true);
  await page.getByRole('main').focus();
  await page.keyboard.press('3');
  const row = page.getByRole('region', { name: 'Reviews' }).locator('[data-item]', { hasText: 'Avis 20 de plus' });
  await row.focus();
  await expect(row).toBeInViewport();
  await row.evaluate((el) => {
    let list = el.parentElement!;
    while (list.scrollHeight <= list.clientHeight || getComputedStyle(list).overflowY !== 'auto') list = list.parentElement!;
    list.scrollTop = 0;
  });
  await expect(row).not.toBeInViewport();
  await page.keyboard.press('Enter');
  await expect(row).toBeInViewport();
  await expect(row).not.toHaveAttribute('aria-current');
  await page.keyboard.press('Enter');
  await expect(row).toHaveAttribute('aria-current', 'true');
});

test('1 shows the question again when only the foot of the request was in view', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 650 });
  const rig = await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 4) });
  const main = page.getByRole('main');
  const card = page.locator('[data-part=ask-decision]');
  await expect(card.locator('[data-part=option]').first()).toBeVisible();
  seedMessages(rig.chat, 9);
  await rig.refresh();
  await expect(page.locator('[data-part=message]')).toHaveCount(9);
  await main.focus();
  await main.evaluate((el) => {
    el.scrollTop += el.querySelector('[data-part=request-acts]')!.getBoundingClientRect().top - el.getBoundingClientRect().top;
  });
  await expect(card).toBeInViewport();
  await expect(card.locator('h2')).not.toBeInViewport();
  await expect(recall(page)).toBeVisible();
  await page.keyboard.press('1');
  await expect(headline(page)).toBeFocused();
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  await expect(card.locator('h2')).toBeInViewport({ ratio: 1 });
  await expect(recall(page)).toHaveCount(0);
});

test('a hint names a key only where that key works', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const card = page.locator('[data-part=ask-decision]');
  const choose = card.locator('[data-part=choice-key]').first();
  const proceed = card.locator('[data-part=enter-key]');
  await expect(headline(page)).toBeFocused();
  await expect(choose).toBeVisible();
  await expect(proceed).toBeHidden();
  // In a text field, the keys are typed.
  await page.getByRole('textbox', { name: 'Message à Fleet' }).focus();
  await expect(choose).toBeHidden();
  await page.getByRole('main').focus();
  await expect(choose).toBeHidden();
  await page.keyboard.press('1');
  await expect(choose).toBeVisible();
  await expect(card.locator('input:checked')).toHaveCount(0);
  await page.keyboard.press('1');
  await expect(card.getByRole('radio').first()).toBeFocused();
  await expect(proceed).toBeVisible();
  await card.locator('[data-part=door]').first().focus();
  await expect(choose).toBeHidden();
  await expect(proceed).toBeHidden();
  await card.getByRole('button', { name: 'Continuer' }).focus();
  await expect(choose).toBeHidden();
  await expect(proceed).toBeVisible();
});

test('an answer leaves its place free for the conversation when only a verification waits', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  let answered = false;
  const rig = await open(
    page,
    b => {
      b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
      b.needsYou.questions = { items: answered ? [] : b.needsYou.questions.items.slice(0, 1), more: 0 };
    },
    true,
    true,
  );
  const card = await reviewChoices(page);
  answered = true;
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(page.locator('[data-part=answered]')).toHaveCount(3);
  await expect(headline(page)).toBeFocused();
  await rig.refresh();
  await expect(headline(page)).toHaveText(/^Une vérification t’attend/);
  await expect(request(page)).toHaveCount(0);
  await openCheck(page);
  await expect(request(page)).toContainText('Slack, à vérifier\u00a0:');
  await expect(request(page).locator('h2')).toHaveText('Envoi Slack incertain');
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(headline(page)).toBeFocused();
});

test('an answer gives its place to the decision that waits, and the digits answer it at once', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const card = page.locator('[data-part=ask-decision]');
  await request(page).getByRole('button', { name: 'Navigation', exact: true }).click();
  await card.getByRole('textbox').fill('Oui, garde-les.');
  await awake(page);
  await card.getByRole('button', { name: sends }).click();
  await expect(page.locator('[data-part=answered]')).toHaveCount(1);
  await expect(request(page).locator('h2')).toHaveText('Sans droit d’export, on grise le bouton ?');
  await expect(headline(page)).toBeFocused();
  await expect(card.locator('input:checked')).toHaveCount(0);
  await page.keyboard.press('1');
  await expect(card.locator('input').first()).toBeChecked();
});

test('1 on Fleet shows what it focuses in a short window with large text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 420 });
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 9) });
  await zoom(page, 24);
  await expect(page.locator('[data-part=message]')).toHaveCount(9);
  await expect(page.locator('[data-part=ask-decision] [data-part=option]').first()).toBeVisible();
  const main = page.getByRole('main');
  await main.focus();
  await main.evaluate((el) => { el.scrollTop = 0; });
  await expect(headline(page)).not.toBeInViewport();
  await page.keyboard.press('1');
  await expect(headline(page)).toBeFocused();
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  // Seen, not only inside the window: nothing is drawn over it.
  expect(await headline(page).evaluate(el => {
    const { left, top, width, height } = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(left + width / 2, top + height / 2));
  })).toBe(true);
});

test('1 with columns moves the focus, never the conversation', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 9) });
  const main = page.getByRole('main');
  const card = page.locator('[data-part=ask-decision]');
  await expect(page.locator('[data-part=message]')).toHaveCount(9);
  await expect(card.locator('[data-part=option]').first()).toBeVisible();
  await main.focus();
  await expect(headline(page)).not.toBeFocused();
  // One task: the page has not heard of the scroll when the key arrives.
  const left = await main.evaluate(el => {
    el.scrollTop = 200;
    const top = el.scrollTop;
    el.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true }));
    return top;
  });
  expect(left).toBe(200);
  await expect(headline(page)).toBeFocused();
  await expect(card.locator('h2')).toBeInViewport({ ratio: 1 });
  expect(await main.evaluate(el => el.scrollTop)).toBe(left);
});

test('1 on Fleet leaves the focus alone when nothing waits', { tag: '@flow' }, async ({ page }) => {
  await open(page, b => { b.needsYou.questions.items = []; }, true, true);
  const actions = page.getByRole('button', { name: 'Chercher' });
  await actions.focus();
  await page.keyboard.press('1');
  await expect(actions).toBeFocused();
});

test('help lists every shortcut that works', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help.locator('kbd')).toHaveText([
    ...['0', 'A', 'Alt 0', 'Alt 1–9', '←', '→', 'N', 'Suppr'],
    ...['1', 'F', '2', 'P', '3', 'R', 'J', 'K'],
    ...['←', '→', '↑', '↓', 'J', 'K', 'C', 'Ctrl/⌘ Entrée', 'Ctrl/⌘ Z', 'L', 'Échap'],
    ...['1–9', '↑', '↓', 'Entrée', 'Échap'],
    ...['Entrée', 'Maj Entrée', '/', 'Ctrl/⌘ K', 'Ctrl/⌘ .', 'H', '?'],
    ...['Ctrl/⌘ +', 'Ctrl/⌘ -', 'Ctrl/⌘ 0'],
  ]);
  await help.getByRole('button', { name: 'Fermer' }).click();
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveAttribute('aria-keyshortcuts', /Enter/);
});

test('G9 · help reads the keys first and shows them last', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  const pairs = await help.locator('dt').evaluateAll((terms) =>
    terms.map((dt) => {
      const dd = dt.nextElementSibling!;
      const [keys, action] = [dt, dd].map((el) => el.getBoundingClientRect());
      return {
        order: [dt.tagName, dd.tagName],
        keys: dt.querySelectorAll('kbd').length > 0 && !dd.querySelector('kbd'),
        shown: action.left < keys.left,
      };
    }),
  );
  expect(pairs).toHaveLength(31);
  for (const pair of pairs) expect(pair).toEqual({ order: ['DT', 'DD'], keys: true, shown: true });
  await expect(help.locator('dd')).toContainText(['Aujourd’hui', 'Fleet', 'Mes PR', 'Reviews']);
  const columns = () =>
    help
      .locator('section')
      .evaluateAll((all) => new Set(all.map((el) => el.getBoundingClientRect().left)).size);
  expect(await columns()).toBe(2);
  await page.setViewportSize({ width: 360, height: 640 });
  expect(await columns()).toBe(1);
});

test('the bar keeps its one line with large text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 720 });
  await open(page);
  await page.keyboard.press('p');
  await zoom(page, 24);
  const lines = await page.locator('header').evaluate(
    (el) =>
      new Set(
        [...el.querySelectorAll('button')].map((c) => {
          const box = c.getBoundingClientRect();
          return Math.round((box.top + box.bottom) / 2 / 8);
        }),
      ).size,
  );
  expect(lines).toBe(1);
  for (const width of [360, 420, 900]) {
    await page.setViewportSize({ width, height: 720 });
    await zoom(page, 32);
    expect(
      await page.evaluate(() =>
        [document.documentElement, document.querySelector('main')!].map(
          (el) => el.scrollWidth - el.clientWidth,
        ),
      ),
      width + ' px',
    ).toEqual([0, 0]);
  }
});

/** The places of the bar, its height and its smallest target, in pixels. */
const header = (page: Page) =>
  page.evaluate(() => {
    const head = document.querySelector('header')!;
    const shown = [...head.querySelectorAll('button')].filter((one) => one.checkVisibility());
    const [bar, lit] = [head, head.querySelector('.tab[data-lit]')!].map((one) => one.getBoundingClientRect());
    const ground = (one: Element) => getComputedStyle(one).backgroundColor;
    return {
      rows: new Set(shown.map((one) => one.getBoundingClientRect()).map(({ top, bottom }) => Math.round((top + bottom) / 2))).size,
      places: [...head.querySelectorAll('.tab')].map((one) => ({ name: one.querySelector('[data-part=tab-name]')!.textContent, ground: ground(one) === ground(document.body) })),
      toRule: Math.round(Math.max(Math.abs(bar.bottom - lit.bottom), Math.abs(bar.top - lit.top))),
      target: Math.min(...shown.map((one) => one.getBoundingClientRect()).flatMap(({ width, height }) => [width, height])),
      height: bar.height,
      /** One that is said and not shown has a box of 1 px. */
      cut: [...head.querySelectorAll('[data-part=tab-name], [data-part=tab-word]')].filter((one) => one.clientWidth > 1 && one.scrollWidth > one.clientWidth).map((one) => one.textContent),
    };
  });

test(
  'G3 · the place that shows has the ground of its page, and covers the rule under the bar',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page);
    await page.keyboard.press('p');
    for (const width of [360, 420, 900, 1440]) {
      await page.setViewportSize({ width, height: 720 });
      const phone = width < 521;
      await expect(async () => {
        const { target, ...at } = await header(page);
        expect(at, width + ' px').toEqual({
          rows: 1,
          places: [{ name: 'Aujourd’hui', ground: false }, { name: 'Mes PR', ground: true }],
          /** The bar of a phone has its rule over it. */
          toRule: phone ? 1 : 0,
          height: phone ? 59 : 56,
          cut: [],
        });
        expect(target, width + ' px').toBeGreaterThanOrEqual(phone ? 44 : 24);
      }).toPass();
    }
    await page.setViewportSize({ width: 420, height: 720 });
    await zoom(page, 32);
    const large = await header(page);
    expect(large.height).toBeLessThanOrEqual(313);
    expect(large.target).toBeGreaterThanOrEqual(24);
    expect(large.cut).toEqual([]);
  },
);

test('G4 · the column shows its focus to the keyboard only', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  const main = page.getByRole('main');
  const outline = () =>
    main.evaluate((el) => {
      const { outlineStyle, outlineWidth, outlineColor } = getComputedStyle(el);
      return {
        visible: el.matches(':focus-visible'),
        style: outlineStyle,
        drawn: parseFloat(outlineWidth) >= 1,
        ink: outlineColor === getComputedStyle(document.body).color,
      };
    });
  await page.keyboard.press('p');
  await expect(main).toBeFocused();
  expect(await outline()).toMatchObject({ visible: true, style: 'none' });
  expect(await readingLine(page)).toEqual({ height: '1px', ink: true });
  await page.emulateMedia({ contrast: 'more' });
  expect(await outline()).toEqual({ visible: true, style: 'solid', drawn: true, ink: true });
  await page.emulateMedia({ contrast: 'no-preference' });
  await visit(page, 'Reviews');
  await expect(main).toBeFocused();
  expect(await outline()).toMatchObject({ visible: false, style: 'none' });
  expect(await readingLine(page)).toBeNull();
});

test('an empty read-only screen says what happens and recovers from offline', { tag: '@flow' }, async ({ page }) => {
  let bare = false;
  const { state, refresh, options } = await open(page, (board) => {
    if (!bare) return;
    board.needsYou.questions.items = [];
    board.desktop.feed = { ...board.desktop.feed, events: [], older: false, newer: false };
  });
  const title = page.getByRole('heading', { level: 1 });

  state.offline = true;
  await refresh();
  await expect(stopped(page)).toContainText('Hors connexion depuis');
  await choose(page, 'macbook-work');
  await expect(title).toHaveText('Hors connexion');
  await expect(page.getByText('Machine · macbook-work')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();

  state.offline = false;
  bare = true;
  await page.getByRole('button', { name: 'Réessayer' }).click();
  /** Another machine opens on its page. */
  await expect(here(page)).toHaveText('macbook-work');
  await page.keyboard.press('f');
  await expect(title).toHaveText('Rien ne t’attend.');
  expect(options.refuse).toBe(false);
});

test('the first connection names its machine', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page);
  rig.holdRequest('snapshot');
  await choose(page, 'macbook-work');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(['Connexion à macbook-work…']);
  await expect(page.getByText(/choisis une autre machine/)).toBeVisible();
});

test('G12 · the header leaves most of a small window to the column', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 720 });
  await open(page);
  await page.keyboard.press('p');
  await zoom(page, 32);
  const at = await header(page);
  expect(at.height).toBeLessThanOrEqual(313);
  expect(at.target).toBeGreaterThanOrEqual(24);
  expect((await page.getByRole('main').boundingBox())!.height).toBeGreaterThan(at.height);
});

test('Filtering the palette keeps the search and close controls still', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await page.keyboard.press('Control+k');
  const dialog = page.getByRole('dialog', { name: 'Rechercher' });
  const input = dialog.getByRole('searchbox');
  const close = dialog.getByRole('button', { name: 'Fermer' });
  await expect(input).toBeFocused();
  const bounds = () => Promise.all([input.boundingBox(), close.boundingBox()]);
  const before = await bounds();
  await input.fill('aucune-destination-correspondante');
  await expect(dialog.getByText(/Aucun résultat/)).toBeVisible();
  expect(await bounds()).toEqual(before);
});

test(
  'G7 · the bar shows no bare digit that reads as a count, and each place still tells its key',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await open(page, undefined, true, true);
    const places = await page.locator('header').boundingBox();
    const words = async () => (await page.locator('header').innerText()).split('\n').filter(Boolean);
    const resting = await words();
    const search = process.platform === 'darwin' ? '⌘K' : 'Ctrl K';
    expect(resting).toEqual(['Aujourd’hui', '13 pour toi', 'Fleet', 'Nouveau travail', 'Autres vues', 'Chercher', search, 'Ce poste']);

    // The key of a place is in its tooltip, and beside its name in the menu.
    await expect(today(page)).toHaveAttribute('title', /^Touche 0$/m);
    await today(page).hover();
    expect(await words()).toEqual(resting);
    await otherViews(page).click();
    for (const [name, key] of keys) await expect(viewOf(page, name).locator('kbd')).toHaveText(key);
    await page.keyboard.press('Escape');

    // The keyboard goes along the bar and moves nothing in it, with zero horizontal overflow.
    for (let i = 0; i < 10; i++) {
      if (await today(page).evaluate((el) => el === document.activeElement)) break;
      await page.keyboard.press('Shift+Tab');
    }
    await expect(today(page)).toBeFocused();
    expect(await page.locator('header').boundingBox()).toEqual(places);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth),
    ).toBe(0);

    // Real counters stay explicitly labeled and distinct from shortcuts.
    await expect(headline(page)).toHaveText(/Huit décisions t’attendent/);
    await expect(page.locator('[data-part=ask-decision]').getByText('Question 1 sur 3')).toBeVisible();
  },
);
