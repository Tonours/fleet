import { expect, test, type Page } from '@playwright/test';
import { open, readingLine, reviewChoices, seedMessages } from './rig';
import { personal } from './personal';

// Show the scrollbars, which the runner hides: their width is what used to shift the column.
test.use({
  launchOptions: { executablePath: process.env.CHROMIUM_PATH, ignoreDefaultArgs: ['--hide-scrollbars'] },
});

const nav = (page: Page) => page.getByRole('navigation', { name: 'Espaces' });
const zoom = (page: Page, px: number) => page.addStyleTag({ content: `:root {font-size:${px}px}` });

test('each space shows its key and names the scroller', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  await expect(nav(page).locator('kbd')).toHaveText(['1', 'P', '2']);
  for (const [name, key] of [
    ['Mes PR', 'P'],
    ['Reviews', '2'],
    ['Fleet', '1'],
  ]) {
    const tab = nav(page).getByRole('button', { name, exact: true });
    await expect(tab).toHaveAttribute('aria-keyshortcuts', key);
    await page.keyboard.press(key.toLowerCase());
    await expect(tab).toHaveAttribute('aria-current', 'page');
    await expect(page.getByRole('main', { name: 'Fleet · ' + name })).toBeVisible();
  }
  // Legacy alias `4` still opens Reviews.
  await page.keyboard.press('4');
  await expect(nav(page).getByRole('button', { name: 'Reviews', exact: true })).toHaveAttribute('aria-current', 'page');
  await expect(nav(page).locator('[data-part=rule] + button')).toHaveAccessibleName('Reviews');
});

test('a waiting decision marks Fleet from the other spaces', { tag: '@flow' }, async ({ page }) => {
  let waiting = true;
  const { refresh } = await open(page, (board) => {
    if (!waiting) board.needsYou.questions.items = [];
  });
  const tab = nav(page).getByRole('button', { name: 'Fleet', exact: true });
  const dot = nav(page).locator('[data-part=dot]');
  await expect(dot).toHaveCount(0);
  await page.keyboard.press('p');
  await expect(dot).toBeVisible();
  await expect(tab).toHaveAccessibleDescription('Décisions en attente');
  waiting = false;
  await refresh();
  await expect(dot).toHaveCount(0);
  await expect(tab).toHaveAccessibleDescription('');
});

test('1 on Fleet moves to the decision that waits, then answers it', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { eligible: true });
  const card = page.locator('[data-part=ask-decision]');
  const options = card.locator('input[type=radio]');
  await expect(options.first()).toBeVisible();
  // From another space, the first press only comes back.
  await page.keyboard.press('p');
  await page.keyboard.press('1');
  await expect(card.locator(':focus')).toHaveCount(0);
  await expect(card.getByText('répondre au clavier')).toBeVisible();
  await page.keyboard.down('1');
  await expect(card.getByRole('heading').first()).toBeFocused();
  await expect(card.getByText('choisir', { exact: true })).toBeVisible();
  await expect(card.getByText('répondre au clavier')).toBeHidden();
  // A held key repeats: it must not choose on its own.
  await page.keyboard.down('1');
  await expect(card.locator('input:checked')).toHaveCount(0);
  await page.keyboard.up('1');
  await page.keyboard.press('2');
  await expect(options.nth(1)).toBeChecked();
});

test('a choice scrolled out of view is shown when a digit makes it and before Enter sends it', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 9) });
  const card = page.locator('[data-part=ask-decision]');
  const main = page.getByRole('main');
  const away = () => main.evaluate((el) => {
    el.scrollTop = el.scrollHeight;
  });
  const calls = rig.chat.decisions.calls;
  const step = card.getByText(/^Question \d sur/);
  await main.focus();
  await page.keyboard.press('1');
  await expect(card.getByRole('heading').first()).toBeFocused();
  await away();
  await expect(card.getByRole('heading').first()).not.toBeInViewport();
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

test('from the title of a decision, Space reads on and p leaves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 650 });
  await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 24) });
  const main = page.getByRole('main');
  const top = () => main.evaluate((el) => el.scrollTop);
  const heading = page.locator('[data-part=ask-decision]').getByRole('heading').first();
  await main.focus();
  await page.keyboard.press('1');
  await expect(heading).toBeFocused();
  await page.keyboard.press('Space');
  await expect(heading).not.toBeInViewport();
  // The browser animates the scroll and shortens a second one pressed before it ends.
  let read = -1;
  await expect.poll(async () => {
    const before = read;
    read = await top();
    return read === before;
  }).toBe(true);
  await page.keyboard.press('Space');
  await expect.poll(top).toBeGreaterThan(read + 100);
  await expect(heading).toBeFocused();
  await page.keyboard.press('p');
  await expect(page.locator('nav [aria-current=page]')).toContainText('Mes PR');
});

test('a digit past the last option leaves the decision open', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { eligible: true });
  const card = page.locator('[data-part=ask-decision]');
  const heading = card.getByRole('heading').first();
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(heading).toBeFocused();
  expect(await card.locator('input[data-option-input], button[data-option-other]').count()).toBeLessThan(4);
  await page.keyboard.press('4');
  await expect(heading).toBeFocused();
  await expect(page.locator('nav [aria-current=page]')).toContainText('Fleet');
  await expect(card.locator('input:checked')).toHaveCount(0);
});

test('Enter shows a review scrolled out of its list before it opens it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 700 });
  await open(page, (board) => {
    personal(board);
    board.prs!.requests = Array.from({ length: 24 }, (_, i) => ({ repo: 'atelier/app', number: 100 + i, title: `Avis ${i} de plus` }));
  }, true, true);
  await page.keyboard.press('2');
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

test('1 offers the way back when only the foot of the decision was in view', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 650 });
  await open(page, undefined, true, true, { eligible: true, prepare: (chat) => seedMessages(chat, 24) });
  const main = page.getByRole('main');
  const card = page.locator('[data-part=priority]');
  await main.focus();
  await main.evaluate((el) => {
    el.scrollTop += el.querySelector('[data-part=priority]')!.getBoundingClientRect().bottom - el.getBoundingClientRect().top - 35;
  });
  const before = await main.evaluate((el) => el.scrollTop);
  await expect(card).toBeInViewport();
  await page.keyboard.press('1');
  await expect(card.getByRole('heading').first()).toBeFocused();
  await page.getByRole('button', { name: 'Revenir à la lecture' }).click();
  await expect.poll(async () => Math.abs((await main.evaluate((el) => el.scrollTop)) - before)).toBeLessThan(3);
});

test('a hint names a key only where that key works', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  const card = page.locator('[data-part=ask-decision]');
  const answer = card.getByText('répondre au clavier');
  const choose = card.getByText('choisir', { exact: true });
  const proceed = card.getByText('continuer', { exact: true });
  await expect(answer).toBeVisible();
  // In a text field, the keys are typed.
  await page.getByRole('textbox', { name: 'Message à Fleet' }).focus();
  await expect(answer).toBeHidden();
  await page.getByRole('main').focus();
  await expect(answer).toBeVisible();
  await page.keyboard.press('1');
  await expect(choose).toBeVisible();
  await expect(proceed).toBeHidden();
  await page.keyboard.press('1');
  await expect(card.getByRole('radio').first()).toBeFocused();
  await expect(proceed).toBeVisible();
  await card.getByRole('button', { name: 'Continuer' }).focus();
  await expect(choose).toBeHidden();
  await expect(proceed).toBeHidden();
});

test('1 on Fleet passes a receipt to reach the verification that waits', { tag: '@flow' }, async ({ page }) => {
  let answered = false;
  const rig = await open(
    page,
    b => {
      b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
      if (answered) b.needsYou.questions = { items: [], more: 0 };
    },
    true,
    true,
  );
  const card = await reviewChoices(page);
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(card.getByRole('heading').first()).toBeFocused();
  answered = true;
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByText('Réponses enregistrées')).toBeVisible();
  await rig.refresh();
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(page.locator('[data-part=verification-lead] h2')).toBeFocused();
});

test('1 on Fleet passes a receipt to reach the decision that waits', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const card = await reviewChoices(page);
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByText('Réponses enregistrées')).toBeVisible();
  await rig.refresh();
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(card.getByRole('button', { name: 'Décision suivante' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(card.getByText('Réponses enregistrées')).toHaveCount(0);
  await expect(card.getByRole('heading').first()).toBeFocused();
});

test('1 on Fleet shows what it focuses in a short window with large text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 420 });
  let answered = false;
  const rig = await open(
    page,
    b => {
      b.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
      if (answered) b.needsYou.questions = { items: [], more: 0 };
    },
    true,
    true,
  );
  await zoom(page, 24);
  const card = await reviewChoices(page);
  answered = true;
  await card.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(card.getByText('Réponses enregistrées')).toBeVisible();
  await rig.refresh();
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  const lead = page.locator('[data-part=verification-lead] h2');
  await expect(lead).toBeFocused();
  await expect(lead).toBeInViewport({ ratio: 1 });
  // Seen, not only inside the window: nothing is drawn over it.
  expect(await lead.evaluate(el => {
    const { left, top, width, height } = el.getBoundingClientRect();
    return el.contains(document.elementFromPoint(left + width / 2, top + height / 2));
  })).toBe(true);
});

test('1 pressed right after a scroll keeps the place to come back to', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, undefined, true, true);
  seedMessages(rig.chat, 9);
  await rig.refresh();
  const main = page.getByRole('main');
  const card = page.locator('[data-part=ask-decision]');
  await main.evaluate(el => { el.scrollTop = 0; });
  await expect(card).toBeInViewport();
  await expect(page.locator('[data-part=offscreen-priority]')).toBeHidden();
  // One task: the page has not heard of the scroll when the key arrives.
  const left = await main.evaluate(el => {
    el.scrollTop = el.scrollHeight - el.clientHeight - 200;
    const top = el.scrollTop;
    el.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true }));
    return top;
  });
  await expect(card.getByRole('heading').first()).toBeFocused();
  await page.locator('[data-part=return-reading]').click();
  await expect.poll(() => main.evaluate(el => el.scrollTop)).toBeGreaterThan(left - 2);
});

test('1 on Fleet leaves the focus alone when nothing waits', { tag: '@flow' }, async ({ page }) => {
  await open(page, b => { b.needsYou.questions.items = []; }, true, true);
  const actions = page.getByRole('button', { name: 'Rechercher' }).first();
  await actions.focus();
  await page.keyboard.press('1');
  await expect(actions).toBeFocused();
});

test('help lists every shortcut that works', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help.locator('kbd')).toHaveText([
    ...['1', 'P', '2', 'J', 'K'],
    ...['1–9', '↑', '↓', 'Entrée', 'Échap'],
    ...['Entrée', 'Maj Entrée', '/', 'Ctrl/⌘ K', 'H', '?'],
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
  expect(pairs).toHaveLength(17);
  for (const pair of pairs) expect(pair).toEqual({ order: ['DT', 'DD'], keys: true, shown: true });
  await expect(help.locator('dd')).toContainText(['Fleet', 'Mes PR', 'Reviews']);
  const columns = () =>
    help
      .locator('section')
      .evaluateAll((all) => new Set(all.map((el) => el.getBoundingClientRect().left)).size);
  expect(await columns()).toBe(2);
  await page.setViewportSize({ width: 360, height: 640 });
  expect(await columns()).toBe(1);
});

test('the header keeps two lines with large text', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 720 });
  await open(page);
  await page.keyboard.press('p');
  await zoom(page, 24);
  const lines = await page.locator('header').evaluate(
    (el) =>
      new Set(
        [...el.querySelectorAll('button, select')].map((c) => {
          const box = c.getBoundingClientRect();
          return Math.round((box.top + box.bottom) / 2 / 8);
        }),
      ).size,
  );
  expect(lines).toBe(2);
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

/** Edges of the header, its tabs, the waiting mark and the smallest target, in pixels. */
const header = (page: Page) =>
  page.evaluate(() => {
    const head = document.querySelector('header')!;
    const tabs = [...head.querySelectorAll('nav button')];
    const active = head.querySelector('nav [aria-current=page]')!;
    const first = tabs[0];
    const dot = head.querySelector('[data-part=dot]')!.getBoundingClientRect();
    const range = document.createRange();
    const texts = document.createTreeWalker(first, NodeFilter.SHOW_TEXT);
    range.selectNodeContents(texts.nextNode()!);
    const key = first.querySelector('kbd')!.getBoundingClientRect();
    const rule = head.getBoundingClientRect().bottom - parseFloat(getComputedStyle(head).borderBottomWidth);
    const sizes = [...head.querySelectorAll('button, select')].map((el) => el.getBoundingClientRect());
    return {
      rows: new Set(tabs.map((el) => Math.round(el.getBoundingClientRect().top))).size,
      mark: getComputedStyle(active).boxShadow,
      activeFill: getComputedStyle(active).backgroundColor,
      inactiveFill: getComputedStyle(first).backgroundColor,
      toRule: Math.abs(rule - active.getBoundingClientRect().bottom),
      toWord: dot.left - range.getBoundingClientRect().right,
      toKey: key.width ? key.left - dot.right : null,
      target: Math.min(...sizes.flatMap((r) => [r.width, r.height])),
      height: head.getBoundingClientRect().height,
    };
  });

test(
  'G3 · the active tab stays distinct and the mark stays by its word',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page);
    await page.keyboard.press('p');
    await expect(nav(page).locator('[data-part=dot]')).toBeVisible();
    for (const width of [360, 420, 900, 1440]) {
      await page.setViewportSize({ width, height: 720 });
      const at = await header(page);
      expect.soft(at.rows, width + ' px').toBe(1);
      expect(at.activeFill).not.toBe(at.inactiveFill);
      expect(at.mark).toBe('none');
      if (width >= 1120) {
        expect(at.height).toBe(62);
        expect(at.toRule).toBe(13);
        await expect(nav(page).locator('button > svg:visible')).toHaveCount(3);
      } else {
        expect(at.toRule).toBeGreaterThanOrEqual(4);
      }
      expect.soft(at.toWord, width + ' px').toBeGreaterThanOrEqual(-1);
      expect.soft(at.toWord, width + ' px').toBeLessThanOrEqual(2);
      // G7: resting tabs hide the shortcut keycap so digits never read as counts.
      expect.soft(at.toKey, width + ' px').toBeNull();
      expect.soft(at.target, width + ' px').toBeGreaterThanOrEqual(24);
    }
    await page.setViewportSize({ width: 420, height: 720 });
    await zoom(page, 32);
    const large = await header(page);
    expect(large.height).toBeLessThanOrEqual(313);
    expect(large.target).toBeGreaterThanOrEqual(24);
    const fits = await page.getByLabel('Source Fleet').evaluate((el: HTMLSelectElement) => {
      const style = getComputedStyle(el);
      const canvas = document.createElement('canvas').getContext('2d')!;
      canvas.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
      const label = el.options[el.selectedIndex]?.text ?? '';
      const inner = el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      return inner >= canvas.measureText(label).width;
    });
    expect(fits).toBe(true);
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
  await nav(page).getByRole('button', { name: 'Reviews', exact: true }).click();
  await expect(main).toBeFocused();
  expect(await outline()).toMatchObject({ visible: false, style: 'none' });
  expect(await readingLine(page)).toBeNull();
});

test('the status bar anchors at the bottom on desktop', { tag: '@flow' }, async ({ page }) => {
  await open(page);
  await page.setViewportSize({ width: 1440, height: 720 });
  const bar = await page.evaluate(() => {
    const status = document.querySelector('[data-part=status]')!;
    const main = document.querySelector('main')!;
    return {
      order: getComputedStyle(status).order,
      belowMain: status.getBoundingClientRect().top >= main.getBoundingClientRect().bottom - 1,
      fullWidth: Math.abs(status.getBoundingClientRect().width - window.innerWidth) <= 1,
    };
  });
  expect(bar).toEqual({ order: '1', belowMain: true, fullWidth: true });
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
  await expect(page.locator('[data-part=status]')).toContainText('Nouvel essai automatique');
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(title).toHaveText('Connexion interrompue');
  await expect(page.getByText('Source · macbook-work')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Réessayer' })).toBeVisible();

  state.offline = false;
  bare = true;
  await page.getByRole('button', { name: 'Réessayer' }).click();
  await expect(title).toHaveText('Fleet');
  await expect(page.getByText('Aucune décision en attente.')).toBeVisible();
  expect(options.refuse).toBe(false);
});

test('the first connection names its source', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page);
  rig.holdRequest('snapshot');
  await page.getByLabel('Source Fleet').selectOption('macbook-work');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Connexion à macbook-work…');
  await expect(page.getByText(/choisis une autre source/)).toBeVisible();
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
  'G7 · space tabs omit resting shortcut digits to avoid counter confusion while keeping shortcuts discoverable',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await open(page, undefined, true, true);
    const tabs = nav(page).getByRole('button');

    // At rest, space tabs display only their names — no bare `1` or `2` that could read as counters.
    const resting = await tabs.evaluateAll((buttons) => buttons.map((b) => (b as HTMLElement).innerText.trim()));
    expect(resting).toEqual(['Fleet', 'Mes PR', 'Reviews']);
    await expect(nav(page).locator('[data-part=shortcut-hint]:visible')).toHaveCount(0);

    // Hovering and keyboard-focusing reveal the labeled shortcut hint without shifting header or tabs.
    const headerBefore = await page.locator('header').boundingBox();
    const tabsBefore = await tabs.evaluateAll((buttons) => buttons.map((b) => b.getBoundingClientRect().left));

    await tabs.nth(2).hover();
    const reviewsHint = tabs.nth(2).locator('[data-part=shortcut-hint]');
    await expect(reviewsHint).toBeVisible();
    await expect(reviewsHint).toContainText('Touche');
    await expect(reviewsHint.locator('kbd')).toHaveText('2');
    expect(await page.locator('header').boundingBox()).toEqual(headerBefore);
    expect(await tabs.evaluateAll((buttons) => buttons.map((b) => b.getBoundingClientRect().left))).toEqual(
      tabsBefore,
    );

    await page.mouse.move(0, 0);
    await expect(reviewsHint).toBeHidden();

    // Keyboard focus reveals the hint too, with zero horizontal overflow.
    await page.keyboard.press('Tab');
    for (let i = 0; i < 10; i++) {
      if (await tabs.first().evaluate((el) => el === document.activeElement)) break;
      await page.keyboard.press('Tab');
    }
    await expect(tabs.first()).toBeFocused();
    const fleetHint = tabs.nth(0).locator('[data-part=shortcut-hint]');
    await expect(fleetHint).toBeVisible();
    await expect(fleetHint.locator('kbd')).toHaveText('1');
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth),
    ).toBe(0);

    // Real counters stay explicitly labeled and distinct from shortcuts.
    await expect(page.getByRole('combobox', { name: '8 décisions en attente' })).toBeVisible();
    await expect(page.locator('[data-part=ask-decision]').getByText('Question 1 sur 3')).toBeVisible();
  },
);
