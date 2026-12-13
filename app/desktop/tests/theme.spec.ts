import { expect, test, type Page } from '@playwright/test';
import { faint, filled, open, tour, warm } from './rig';

/** The colours the system and the top layer really use. */
const paint = (page: Page) =>
  page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('i'));
    const read = (color: string) => {
      probe.style.color = color;
      return getComputedStyle(probe).color;
    };
    const [canvas, background] = [read('Canvas'), read('var(--background)')];
    probe.remove();
    const layers = document.querySelectorAll('[role=dialog], [role=alertdialog]');
    const layer = layers[layers.length - 1];
    const style = layer && getComputedStyle(layer);
    return {
      scheme: getComputedStyle(document.documentElement).colorScheme,
      system: canvas,
      page: getComputedStyle(document.documentElement).backgroundColor === background,
      // A layer covers the page with the same surface and says its text in the same ink.
      layer:
        !style ||
        (style.backgroundColor === background && style.color === getComputedStyle(document.body).color),
    };
  });

for (const colorScheme of ['light', 'dark'] as const) {
  const system = colorScheme === 'dark' ? 'rgb(18, 18, 18)' : 'rgb(255, 255, 255)';
  test(
    `T27 · every surface keeps its colours and readable texts, ${colorScheme}`,
    { tag: '@flow' },
    async ({ page }) => {
      test.setTimeout(60000);
      await page.emulateMedia({ colorScheme });
      await tour(page, async (name) => {
        expect.soft(await faint(page, 'texts'), name).toEqual([]);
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
        // G2: the limited board asks nothing it can answer, so nothing is warm.
        expect.soft(await warm(page), name).toEqual({ priority: 0, others: [] });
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
      await page.getByLabel('Source Fleet').selectOption('macbook-work');
      await expect(page.locator('[data-part=empty]')).toBeVisible();
      await look('État vide');
      expect(await filled(page)).toEqual(['Réessayer']);
    },
  );
}

test(
  'G1 · the measures see a faint hint and a faint control of the header',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, undefined, true);
    await page.keyboard.press('2');
    await expect(page.getByPlaceholder('Écrire à Fleet…')).toBeEditable();
    const source = page.getByLabel('Source Fleet');
    expect(await faint(page, 'texts')).toEqual([]);
    expect(await faint(page)).toEqual([]);
    // The opacity counts, not only the colour.
    await page.addStyleTag({ content: 'textarea::placeholder {opacity: 0.6 !important}' });
    expect(await faint(page, 'texts')).toEqual([expect.stringContaining('Écrire à Fleet…')]);
    await source.evaluate((el) => (el.style.borderColor = 'var(--border)'));
    expect(await faint(page)).toEqual([expect.stringContaining('Source Fleet')]);
  },
);
