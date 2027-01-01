import { expect, test, type Locator, type Page } from '@playwright/test';
import { personal } from './personal';
import { entries } from './queue';
import { choose, faint, filled, find, focusMark, open, otherViews, places, plus, seedMessages, shapes, source, tinted, today, tour, unmarked, visit } from './rig';
import { syntheticProfileOption } from './scenario';

/** The colours the system and the top layer really use. */
const paint = (page: Page) =>
  page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('i'));
    const read = (color: string) => {
      probe.style.color = color;
      return getComputedStyle(probe).color;
    };
    const [canvas, background, raised] = [read('Canvas'), read('var(--background)'), read('var(--popover)')];
    probe.remove();
    const layers = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const layer = layers[layers.length - 1];
    const style = layer && getComputedStyle(layer);
    return {
      scheme: getComputedStyle(document.documentElement).colorScheme,
      system: canvas,
      page: getComputedStyle(document.documentElement).backgroundColor === background,
      // A layer has the surface of what floats and says its text in the same ink.
      layer:
        !style ||
        (style.backgroundColor === raised && style.color === getComputedStyle(document.body).color),
    };
  });

for (const colorScheme of ['light', 'dark'] as const) {
  const system = colorScheme === 'dark' ? 'rgb(18, 18, 18)' : 'rgb(255, 255, 255)';
  test(
    `T27 · every surface keeps its colours, its shapes and readable texts, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        expect.soft(await faint(page, 'texts'), name).toEqual([]);
        expect.soft(await shapes(page), name).toEqual([]);
        expect.soft(await unmarked(page), name).toEqual([]);
        expect
          .soft(await paint(page), name)
          .toEqual({ scheme: 'light dark', system, page: true, layer: true });
      });
    },
  );

  test(
    `T27 · the limited board and the empty screen keep theirs, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.emulateMedia({ colorScheme });
      const { options, state, refresh } = await open(page);
      const look = async (name: string) => {
        expect.soft(await faint(page, 'texts'), name).toEqual([]);
        expect.soft(await faint(page), name).toEqual([]);
        expect.soft(await shapes(page), name).toEqual([]);
        expect.soft(await unmarked(page), name).toEqual([]);
        expect.soft(await tinted(page), name).toEqual([]);
        expect
          .soft(await paint(page), name)
          .toEqual({ scheme: 'light dark', system, page: true, layer: true });
        for (const root of [16, 24, 32])
          for (const width of [360, 420, 900, 1440]) {
            await page.setViewportSize({ width, height: 720 });
            await page.evaluate((px) => (document.documentElement.style.fontSize = px + 'px'), root);
            const wide = await page.evaluate(() =>
              [document.documentElement, document.querySelector('main')!].some(
                (el) => el.scrollWidth > el.clientWidth,
              ),
            );
            expect.soft(wide, `${name} · ${width} px · ${root} px`).toBe(false);
          }
        await page.evaluate(() => document.documentElement.removeAttribute('style'));
      };
      options.legacy = true;
      await refresh();
      await expect(page.getByText('Aperçu limité')).toBeVisible();
      await expect(page.getByRole('heading', { level: 1 })).toHaveText(
        'Sans droit d’export, on grise le bouton ?',
      );
      await look('L0');
      expect(await filled(page)).toEqual([]);

      state.offline = true;
      await choose(page, 'macbook-work');
      await expect(page.locator('[data-part=empty]')).toBeVisible();
      await look('État vide');
      expect(await filled(page)).toEqual(['Réessayer']);
    },
  );

  test(`G2 · a menu shows the line that Enter would choose, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await open(page, undefined, true, false, {
      prepare: (chat) => {
        chat.state.profiles!.push(
          syntheticProfileOption({ id: 'plan', provider: 'claude', model: 'claude-opus-5-5', available: true }),
        );
      },
    });
    const tint = colorScheme === 'dark' ? 'rgb(48, 48, 53)' : 'rgb(230, 230, 234)';
    await page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }).click();
    const lines = page.getByRole('listbox', { name: 'Profils Fleet' }).getByRole('option');
    await lines.last().hover();
    await expect(lines.last()).toHaveCSS('background-color', tint);
    const grounds = await lines.evaluateAll((all) => all.map((el) => getComputedStyle(el).backgroundColor));
    expect(grounds.length).toBeGreaterThan(1);
    expect(grounds.slice(0, -1).every((ground) => ground === 'rgba(0, 0, 0, 0)')).toBe(true);
    expect(await faint(page, 'texts')).toEqual([]);
  });
}

/** How far something is from what is behind it, and its ink from its own ground, in levels out of 255. */
const levels = (part: Locator) =>
  part.evaluate((el) => {
    const canvas = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
    const shade = (from: Element | null, ink: string[] = []) => {
      const grounds: string[] = [];
      for (let box = from; box; box = box.parentElement) {
        const style = getComputedStyle(box);
        grounds.unshift(style.backgroundColor, style.backgroundImage === 'none' ? 'transparent' : style.getPropertyValue('--shade'));
      }
      for (const color of ['white', ...grounds, ...ink]) {
        canvas.fillStyle = color;
        canvas.fillRect(0, 0, 1, 1);
      }
      return canvas.getImageData(0, 0, 1, 1).data[0];
    };
    return {
      relief: Math.abs(shade(el) - shade(el.parentElement)),
      ink: Math.abs(shade(el, [getComputedStyle(el).color]) - shade(el)),
    };
  });
const relief = async (part: Locator) => (await levels(part)).relief;

for (const colorScheme of ['light', 'dark'] as const) {
  test(`G2 · the line in use and the line under the pointer stand out, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await open(page, personal, true, true);
    const answer = page.locator('.choice-row').first();
    await answer.hover();
    await expect.poll(() => relief(answer), 'a choice').toBeGreaterThanOrEqual(8);
    await expect.poll(() => relief(answer.locator('kbd')), 'its key').toBeGreaterThanOrEqual(8);
    expect(await faint(page, 'texts'), 'under the pointer').toEqual([]);
    await page.mouse.down();
    await expect.poll(() => relief(answer), 'a choice being pressed').toBeGreaterThanOrEqual(16);
    expect(await faint(page, 'texts'), 'while pressed').toEqual([]);
    await page.mouse.move(0, 0);
    await page.mouse.up();
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    const prRow = page.locator('[data-part=personal-desk] [data-item]').first();
    await prRow.hover();
    await expect.poll(() => relief(prRow), 'Liste des PR').toBeGreaterThanOrEqual(8);
    await page.keyboard.press('r');
    const reviewRow = page.locator('[data-part=reviews-desk] [data-item]').first();
    await reviewRow.hover();
    await expect.poll(() => relief(reviewRow), 'Liste des reviews').toBeGreaterThanOrEqual(8);
  });

  test(`G2 · the keyboard shows in a message and on what the pointer covers, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 1) });
    // The way back to the reading gives the focus to a line, also in the bubble of the owner.
    const words = page.locator('[data-part=message] p').first();
    await expect(words).toHaveText('Tour 0');
    await page.keyboard.press('Shift');
    await words.evaluate((el: HTMLElement) => {
      el.tabIndex = -1;
      el.focus({ preventScroll: true });
    });
    expect(await focusMark(page, words)).toEqual({ ring: { width: 2, offset: 4, ink: false }, asked: { width: 2, offset: 4, ink: true } });

    await page.locator('input[type=file]').setInputFiles({
      name: 'capture.png',
      mimeType: 'image/png',
      buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'),
    });
    const remove = page.getByRole('button', { name: 'Retirer capture.png' });
    await remove.hover();
    await remove.focus();
    expect(await focusMark(page, remove.locator('svg'))).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });
    await expect.poll(async () => (await levels(remove)).ink, 'the cross').toBeGreaterThanOrEqual(120);
  });

  test(`G2 · what is off keeps a ring that shows, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const now = Date.parse('2026-12-15T10:00:00Z');
    const { holdRequest } = await open(page, undefined, true, true, {
      now,
      eligible: false,
      prepare: ({ queue }) => void Object.assign(queue, { enabled: true, items: entries('proposal', 2, now, 'p') }),
    });
    await expect((await plus(page)).locator('[data-disabled]').first()).toBeVisible();
    expect(await unmarked(page)).toEqual([]);
    await page.keyboard.press('Escape');
    await find(page, 'Toutes les demandes');
    const row = page.getByRole('dialog').locator('[data-reference]');
    await expect(row).toHaveCount(2);
    holdRequest('attention');
    await row.first().click();
    await expect(row.last()).toHaveCSS('opacity', '0.5');
    expect(await unmarked(page)).toEqual([]);
  });
}

test(
  'G1 · the measures see a faint hint and a faint control',
  { tag: '@flow' },
  async ({ page }) => {
    // The filter comes with a list longer than six.
    await open(page, (board) => {
      board.prs!.requests = Array.from({ length: 8 }, (_, i) => ({ repo: 'atelier/app', number: 100 + i, title: `Avis ${i}` }));
    }, true);
    await expect(page.getByPlaceholder('Écrire au Chief…')).toBeEditable();
    expect(await faint(page, 'texts')).toEqual([]);
    // The opacity counts, not only the colour.
    await page.addStyleTag({ content: 'textarea::placeholder {opacity: 0.6 !important}' });
    expect(await faint(page, 'texts')).toEqual([expect.stringContaining('Écrire au Chief…')]);
    await page.keyboard.press('r');
    const filter = page.getByPlaceholder('Filtrer les reviews…');
    await expect(filter).toBeVisible();
    expect(await faint(page)).toEqual([]);
    await filter.evaluate((el) => (el.style.borderColor = 'var(--border)'));
    expect(await faint(page)).toEqual([expect.stringContaining('Filtrer les reviews')]);
  },
);

test(
  'G1 · the measures see a coloured ground, a stray shape and a focus that says nothing',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, undefined, true);
    await expect(page.getByPlaceholder('Écrire au Chief…')).toBeEditable();
    const clean = async () => {
      expect(await tinted(page)).toEqual([]);
      expect(await shapes(page)).toEqual([]);
      expect(await unmarked(page)).toEqual([]);
    };
    /** Put one fault in the page, measure, then take it out. */
    const fault = async (content: string, measure: (page: Page) => Promise<string[]>) => {
      const style = await page.addStyleTag({ content: '* { transition: none !important }' + content });
      const found = await measure(page);
      await style.evaluate((el) => (el as HTMLElement).remove());
      return found;
    };
    await clean();
    const composer = '[data-part=composer] form';
    expect(await fault(`${composer} { background: #fffdf9 !important }`, tinted)).toHaveLength(1);
    expect(await fault(`${composer} textarea { font-size: 13px !important }`, shapes)).toEqual([
      expect.stringContaining('texte 13px'),
    ]);
    for (const corner of ['7px', '50%', '999px'])
      expect(await fault(`${composer} { border-radius: ${corner} !important }`, shapes)).toEqual([
        expect.stringContaining('coin ' + corner),
      ]);
    for (const shadow of ['0 1px 3px #0003', '0 1px 2px 20px #0003', '20px 0 0 #0003'])
      expect(await fault(`${composer} { box-shadow: ${shadow} !important }`, shapes)).toEqual([expect.stringContaining('ombre')]);
    expect(await fault('.bleed { box-shadow: 20px 0 0 #0003 !important }', shapes)).toContainEqual(expect.stringContaining('ombre'));
    const narrow = page.viewportSize()!;
    await page.setViewportSize({ width: 360, height: 640 });
    await page.locator('[data-part=open-exchange]').click();
    expect(await fault('html { font-size: 24px !important } .bleed { box-shadow: 18px 0 0 #0003 !important }', shapes)).toContainEqual(
      expect.stringContaining('ombre'),
    );
    await page.locator('[data-part=close-exchange]').click();
    await page.setViewportSize(narrow);
    const mark = '[data-part=dot]';
    await expect(page.locator(mark).first()).toBeVisible();
    for (const corner of ['0px', '5%'])
      expect(await fault(`${mark} { border-radius: ${corner} !important }`, shapes)).toEqual([expect.stringContaining('coin ' + corner)]);
    // Each one is measured twice: as the window comes, then for a system that asks for more contrast.
    const search = '[aria-label=Chercher]:focus-visible';
    expect(await fault(`${search} { outline: none !important }`, unmarked)).toEqual([
      'Chercher · sans anneau',
      'Chercher · sans anneau',
    ]);
    for (const line of ['2px solid', '1px dashed'])
      expect(await fault(`[aria-label=Chercher] { outline: ${line} var(--ring) !important }`, unmarked)).toEqual([
        'Chercher · anneau sans clavier',
        'Chercher · anneau sans clavier',
      ]);
    expect(await fault(`${search} { opacity: 0.5 !important }`, unmarked)).toEqual([
      expect.stringMatching(/^Chercher · anneau pâle 2\.\d+$/),
    ]);
    expect(await fault(`${search} { outline-color: var(--edge) !important }`, unmarked)).toEqual([
      expect.stringMatching(/^Chercher · anneau pâle 1\.\d+$/),
      'Chercher · sans anneau',
    ]);
    // A strip that scrolls sideways leaves no room above a button as tall as itself.
    const strip =
      '#spaces { display: flex !important; height: 2rem; padding: 0 1rem; overflow-x: auto } #spaces > nav { display: none !important }' +
      '#spaces > button { height: 2rem !important; min-height: 0 !important; margin: 0 !important; outline-offset: 0.125rem !important }';
    expect(await fault(strip, unmarked)).toEqual(['Chercher · anneau coupé', 'Chercher · anneau coupé']);
    expect(await fault(`${search} { outline-offset: 2rem !important }`, unmarked)).toEqual([
      'Chercher · anneau coupé',
      'Chercher · anneau coupé',
    ]);
    // Whole in a scroller that goes on, a control stays where it is, and the side of its ring stays hidden.
    const goesOn =
      '#spaces { display: flex !important; width: 12rem; padding: 1rem 0 1rem 1rem; overflow-x: auto } #spaces > nav { display: none !important }' +
      '#spaces > button { flex: none !important; width: 11rem !important; margin: 0 !important } #spaces::after { content: ""; flex: none; width: 5rem }';
    expect(await fault(goesOn, unmarked)).toEqual(['Chercher · anneau coupé', 'Chercher · anneau coupé']);
    // The ring of a line is drawn over it, past its two sides.
    expect(await fault('.bleed::after { opacity: 0.5 !important }', unmarked)).toEqual([expect.stringMatching(/ · anneau pâle 2\.\d+$/)]);
    const over = '.bleed { background: #b4b4b4 !important; outline-color: var(--foreground) !important } .bleed::after { opacity: 0.55 !important }';
    expect(await fault(over, unmarked), 'read over the ground of its line, not over a paler one').toEqual([]);
    const cut = expect.stringMatching(/ · anneau coupé$/);
    expect(await fault('.bleed { overflow: hidden !important }', unmarked)).toEqual([cut, cut]);
    expect(await fault('[data-part=split] > *::before { content: none !important }', unmarked)).toEqual([
      'Conversation avec Fleet · rien ne change',
    ]);
    await clean();
  },
);

for (const [reducedMotion, times] of [
  ['no-preference', { button: '0.1s', dialog: 'open 0.18s' }],
  ['reduce', { button: '0s', dialog: 'appear 0.1s' }],
] as const) {
  test(`What the hand leaves takes 100 ms, what arrives takes 180 ms, the keyboard never waits, ${reducedMotion}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await open(page, undefined, true, true);
    const search = page.getByRole('button', { name: 'Chercher' });
    const lasts = (el: Element) => getComputedStyle(el).transitionDuration;
    expect(await search.evaluate(lasts)).toBe('0s');
    await search.evaluate((el) => el.setAttribute('data-back', ''));
    expect(await search.evaluate(lasts)).toBe(times.button);
    await page.keyboard.press('Control+k');
    const dialog = page.getByRole('dialog', { name: 'Rechercher' });
    await expect(dialog).toBeVisible();
    expect(
      await dialog.evaluate((el) => {
        const { animationName, animationDuration } = getComputedStyle(el);
        return `${animationName} ${animationDuration}`;
      }),
    ).toBe(times.dialog);
    const close = dialog.getByRole('button', { name: 'Fermer' });
    // The dialog takes the focus a moment after it shows.
    await expect(dialog.locator('input')).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(close).toBeFocused();
    // Read in the same frame as the focus: a ring on its way would be thinner.
    expect(
      await close.evaluate((el: HTMLElement) => {
        el.blur();
        el.focus();
        const { outlineStyle, outlineWidth } = getComputedStyle(el);
        return `${outlineStyle} ${outlineWidth}`;
      }),
    ).toBe('solid 2px');
  });
}

test('A dialog rises, a menu comes from the edge it hangs on, and both can be read at once', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page, undefined, true, true);
  // They stay at their first frame: what moves depends on when it is read.
  await page.addStyleTag({ content: '.veil, .layer, .picker-list { animation-play-state: paused !important }' });
  const at = (moving: Locator, time: number) =>
    moving.evaluate((el, time) => {
      el.getAnimations()[0].currentTime = time;
      const { opacity, translate } = getComputedStyle(el);
      return { opacity, translate };
    }, time);
  const menus = [
    [source(page), page.getByRole('menu'), '0px -4px'],
    [page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' }), page.getByRole('menu'), '0px 4px'],
    [page.getByRole('combobox', { name: 'Choisir le profil et le modèle' }), page.getByRole('listbox', { name: 'Profils Fleet' }), '0px 4px'],
  ] as const;
  for (const [trigger, menu, translate] of menus) {
    await trigger.click();
    await expect(menu).toBeVisible();
    expect(await at(menu, 0)).toEqual({ opacity: '1', translate });
    // It has not arrived yet, and closes all the same.
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(trigger).toBeFocused();
  }
  await page.getByPlaceholder('Écrire au Chief…').fill('/');
  expect(await at(page.getByRole('listbox', { name: 'Commandes et skills' }), 0)).toEqual({ opacity: '1', translate: '0px 4px' });
  await page.keyboard.press('Control+k');
  const dialog = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(dialog).toBeVisible();
  expect(await at(dialog, 0)).toEqual({ opacity: '0', translate: '0px 8px' });
  expect(await at(dialog, 45)).toMatchObject({ opacity: '1' });
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('The place that shows has the ground of its page at once, and nothing arrives twice', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await open(page);
  /** What moves is not the shade of the press, which goes back on the place that is left too. */
  const lit = () =>
    places(page).evaluate((bar) => ({
      grounds: [...bar.querySelectorAll('.tab')].map((one) => getComputedStyle(one).backgroundColor === getComputedStyle(document.body).backgroundColor),
      moves: bar.getAnimations({ subtree: true }).filter((one) => (one.effect as KeyframeEffect).target!.closest('.tab') && Reflect.get(one, 'transitionProperty') !== '--shade').length,
    }));
  for (const act of ['click', 'press'] as const) {
    // For a moment the place that the pointer has just left fades whatever changes on it: the choice comes after.
    await otherViews(page).hover();
    await expect(places(page).locator('.tab[data-back]')).toHaveCount(0);
    await visit(page, 'Mes PR');
    expect(await lit(), 'the day, then a view').toEqual({ grounds: [false, true], moves: 0 });
    await (act === 'click' ? today(page).click() : today(page).press('Enter'));
    expect(await lit(), `the day after a ${act}`).toEqual({ grounds: [true], moves: 0 });
  }
  await visit(page, 'Aujourd’hui');
  await expect(page.locator('.appear').filter({ visible: true })).toHaveCount(0);
  await visit(page, 'Mes PR');
  await visit(page, 'Aujourd’hui');
  const arriving = () =>
    page.evaluate(() => document.getAnimations().filter((one) => one instanceof CSSAnimation && one.animationName === 'appear').length);
  expect(await arriving()).toBe(0);
});
