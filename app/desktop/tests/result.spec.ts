import { expect, test, type Page } from '@playwright/test';
import { result } from './rig';

const tally = (page: Page) => page.locator('[data-part=tally]');
const top = async (page: Page, text: string) =>
  (await page.getByRole('dialog').getByText(text, { exact: true }).first().boundingBox())!.y;

test('the result says what was checked before showing it', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  const title = dialog.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('Résultat livré');
  await expect(title).toBeFocused();
  await expect(dialog).toContainText('atelier/portail #42 · Affiner les droits');
  await expect(tally(page)).toHaveText('2 réussis · 1 bloqué');

  // Failures come from the checks, not from a percentage.
  peer.flags.detail = 'unavailable';
  await dialog.getByText('Recharger le résultat').click();
  await expect(dialog.getByText(/consultation seule/)).toBeVisible();
  await expect(tally(page)).toHaveText('2 réussis · 1 bloqué');
  await expect(title).toHaveText('Résultat livré');
  for (const detail of ['unlinked', 'ambiguous']) {
    peer.flags.detail = detail;
    await dialog.getByText('Recharger le résultat').click();
    await expect(tally(page)).toHaveText('Bilan inconnu');
    await expect(title).toHaveText('Résultat de la PR');
    await expect(dialog.getByText('livré')).toHaveCount(0);
  }
});

test('after a push, what must be replayed comes first', { tag: '@flow' }, async ({ page }) => {
  const { dialog, peer } = await result(page);
  const hint = dialog.getByText('Publie d’abord les vérifications à jour dans la PR.');
  await expect(dialog.locator('[data-part=repeat]')).toHaveCount(0);
  peer.flags.verified = true;
  await dialog.getByText('Préparer la section Vérifications').click();
  await dialog.getByText('Publier sur la PR').click();
  await expect(dialog.getByText(/Publication confirmée/).first()).toBeVisible();
  await expect(hint).toHaveCount(0);

  peer.push();
  await dialog.getByText('Recharger le résultat').click();
  await expect(tally(page)).toHaveText('Aucun scénario vérifié sur cette révision · 3 à rejouer');
  const replay = await top(page, 'À rejouer sur cette révision');
  expect(replay).toBeLessThan(await top(page, 'Demander une review'));
  expect(replay).toBeLessThan(await top(page, 'Vérifications précédentes'));
  // The condition is told next to the button, before any click. The daemon still decides.
  await expect(hint).toBeVisible();
  const [note, button] = [
    await hint.boundingBox(),
    await dialog.getByText('Demander une review').boundingBox(),
  ];
  expect(Math.abs(note!.y - button!.y)).toBeLessThan(60);
  await expect(dialog.getByText('Demander une review')).toBeEnabled();

  await dialog.getByText('Demander une review').click();
  await dialog.getByLabel('Destinataire Slack').selectOption('dm:lea');
  await expect(dialog.getByText('Relire la demande')).toBeEnabled();
});

for (const [width, height, root] of [
  [900, 720, 16],
  [360, 640, 16],
  [900, 720, 32],
] as const)
  test(
    `AC-3 · the header and the footer stay in place at ${width} px and ${root} px`,
    { tag: '@component' },
    async ({ page }) => {
      await page.setViewportSize({ width, height });
      const { dialog } = await result(page);
      await page.addStyleTag({ content: `:root { font-size: ${root}px }` });
      const footer = dialog.getByText('Préparer la section Vérifications');
      const close = dialog.getByText('Fermer', { exact: true });
      const before = [await close.boundingBox(), await footer.boundingBox()];
      const scroller = dialog.getByText('Navigation sur mobile');
      await scroller.scrollIntoViewIfNeeded();
      await expect(scroller).toBeInViewport();
      expect([await close.boundingBox(), await footer.boundingBox()]).toEqual(before);
      for (const box of before) {
        expect(box!.x).toBeGreaterThanOrEqual(0);
        expect(box!.x + box!.width).toBeLessThanOrEqual(width);
        expect(box!.y).toBeGreaterThanOrEqual(0);
        expect(box!.y + box!.height).toBeLessThanOrEqual(height);
      }
      expect(await dialog.evaluate((el) => el.scrollHeight <= el.clientHeight)).toBe(true);
      const overflow = await dialog.evaluate((el) =>
        [...el.querySelectorAll('*')].some(
          (x) => getComputedStyle(x).overflowY === 'auto' && x.scrollWidth > x.clientWidth + 1,
        ),
      );
      expect(overflow).toBe(false);
    },
  );
