import { expect, test, type Locator, type Page } from '@playwright/test';
import { personal } from './personal';
import { choose, faint, filled, open, seedMessages, shapes, tinted, tour, unmarked } from './rig';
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
      for (let box = from; box; box = box.parentElement) grounds.unshift(getComputedStyle(box).backgroundColor);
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
    for (const [key, list] of [
      ['p', 'Liste des PR'],
      ['3', 'Liste des reviews'],
    ]) {
      await page.keyboard.press(key);
      const current = page.getByRole('complementary', { name: list }).locator('[aria-current=true]');
      await expect.poll(() => relief(current), list).toBeGreaterThanOrEqual(8);
    }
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
    await expect.poll(() => relief(words)).toBeGreaterThanOrEqual(8);

    await page.locator('input[type=file]').setInputFiles({
      name: 'capture.png',
      mimeType: 'image/png',
      buffer: Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'),
    });
    const remove = page.getByRole('button', { name: 'Retirer capture.png' });
    await remove.hover();
    await remove.focus();
    // Both colours are on their way at the same pace.
    await expect(remove).toHaveCSS('background-color', colorScheme === 'dark' ? 'rgb(48, 48, 53)' : 'rgb(230, 230, 234)');
    expect((await levels(remove)).ink, 'the cross').toBeGreaterThanOrEqual(120);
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
    await page.keyboard.press('3');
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
    expect(await fault(`${composer} { background: #fff4e4 !important }`, tinted)).toHaveLength(1);
    expect(await fault(`${composer} textarea { font-size: 13px !important }`, shapes)).toEqual([
      expect.stringContaining('texte 13px'),
    ]);
    expect(await fault(`${composer} { border-radius: 9px !important }`, shapes)).toEqual([
      expect.stringContaining('coin 9px'),
    ]);
    expect(await fault(`${composer} { box-shadow: 0 1px 3px #0003 !important }`, shapes)).toEqual([
      expect.stringContaining('ombre'),
    ]);
    const search = '[aria-label=Rechercher]:focus-visible';
    expect(await fault(`${search} { background: var(--background) !important }`, unmarked)).toEqual([
      'Rechercher · rien ne change',
    ]);
    expect(await fault(`${search} { outline: 2px solid currentColor !important }`, unmarked)).toEqual([
      'Rechercher · anneau',
    ]);
    expect(await fault(`${search} { outline: none !important }`, unmarked)).toEqual([
      'Rechercher · sans anneau',
    ]);
    await clean();
  },
);

for (const [reducedMotion, times] of [
  ['no-preference', { button: '0.1s', dialog: 'arrive 0.16s', focused: '0s' }],
  ['reduce', { button: '0s', dialog: 'none 0s', focused: '0s' }],
] as const) {
  test(`A gesture takes 100 ms, what arrives takes 160 ms, the keyboard never waits, ${reducedMotion}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await open(page, undefined, true, true);
    const search = page.getByRole('button', { name: 'Rechercher' });
    const lasts = (el: Element) => getComputedStyle(el).transitionDuration.split(', ')[0];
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
    expect(await close.evaluate(lasts)).toBe(times.focused);
  });
}

test('The line under a space slides for the pointer alone, and nothing arrives twice', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.addInitScript(() => {
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (...how) {
      if (this.matches('[data-part=here]')) document.body.dataset.slid = String(Number(document.body.dataset.slid ?? 0) + 1);
      return animate.apply(this, how);
    };
  });
  await open(page);
  const tab = (name: string) => page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name, exact: true });
  const slid = () => page.evaluate(() => Number(document.body.dataset.slid ?? 0));
  await tab('Mes PR').click();
  expect(await slid()).toBe(1);
  await tab('Reviews').press('Enter');
  await expect(tab('Reviews')).toHaveAttribute('aria-current', 'page');
  expect(await slid()).toBe(1);
  await tab('Fleet').click();
  await expect(page.locator('.appear').filter({ visible: true })).toHaveCount(0);
  await tab('Mes PR').click();
  await tab('Fleet').click();
  const arriving = () =>
    page.evaluate(() => document.getAnimations().filter((one) => one instanceof CSSAnimation && one.animationName === 'appear').length);
  expect(await arriving()).toBe(0);
});
