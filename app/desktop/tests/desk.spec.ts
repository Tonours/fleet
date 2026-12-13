import { expect, test } from '@playwright/test';
import { open, reviewChoices } from './rig';

test(
  'Fil keeps project folds and selection when the list is hidden or refreshed',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const rig = await open(page, undefined, true, true);
    const list = page.getByRole('region', { name: 'Décisions par projet' });
    await expect(list.locator('[aria-expanded]')).toHaveCount(5);
    await expect(list.locator('[data-item]')).toHaveCount(8);
    await list.getByRole('button', { name: /MCP/ }).click();
    await expect(list.getByRole('button', { name: /MCP/ })).toHaveAttribute('aria-expanded', 'false');
    await list.getByRole('button', { name: /raccourcis/ }).click();
    const current = list.locator('[aria-current=true]');
    await expect(current).toContainText('raccourcis');
    await expect(page.getByRole('complementary', { name: 'Mission' })).toContainText('Agent 2');
    await page.getByRole('button', { name: 'Masquer la liste' }).click();
    await expect(list).toBeHidden();
    await expect(page.getByRole('button', { name: 'Afficher la liste' })).toBeFocused();
    await rig.refresh();
    await page.getByRole('button', { name: 'Afficher la liste' }).click();
    await expect(page.getByRole('button', { name: 'Masquer la liste' })).toBeFocused();
    await expect(current).toContainText('raccourcis');
    await expect(list.getByRole('button', { name: /MCP/ })).toHaveAttribute('aria-expanded', 'false');
    for (const [width, height, left, right] of [
      [1280, 800, 290, 268.8],
      [1440, 900, 316.8, 302.4],
      [1920, 1080, 380, 370],
    ]) {
      await page.setViewportSize({ width, height });
      expect((await list.boundingBox())!.width).toBeCloseTo(left, 1);
      expect((await page.getByRole('complementary', { name: 'Mission' }).boundingBox())!.width).toBeCloseTo(
        right,
        1,
      );
      expect(await page.locator('main').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
    }
  },
);

test(
  'Fil displays the actual question and keeps edits across projects without submitting',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const detail = page.locator('[data-part=decision-detail]');
    await expect(detail.getByRole('heading', { level: 1 })).toHaveText(
      'Sans droit d’export, on grise le bouton ?',
    );
    await expect(detail).toContainText('Deux agents attendent cette règle.');
    await expect(detail).toContainText('Contacts et Dossiers font déjà ce choix.');
    await detail.getByRole('radio', { name: /Griser/ }).check();
    await detail.getByRole('button', { name: 'Ajouter une précision' }).click();
    await detail.getByRole('textbox').fill('Même présentation');
    const list = page.getByRole('region', { name: 'Décisions par projet' });
    await list.getByRole('button', { name: /raccourcis/ }).click();
    await list.getByRole('button', { name: 'Exporter sans permission' }).click();
    await expect(detail.getByRole('radio', { name: /Griser/ })).toBeChecked();
    await expect(detail.getByRole('textbox')).toHaveValue('Même présentation');
    await detail.getByRole('button', { name: 'Continuer', exact: true }).click();
    await expect(detail.getByRole('heading', { level: 1 })).toHaveText('Comment expliquer la restriction ?');
    await expect(detail.getByRole('heading', { level: 1 })).toBeFocused();
    await detail.getByRole('button', { name: 'Retour' }).click();
    await expect(detail.getByRole('heading', { level: 1 })).toBeFocused();
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test(
  'Comparison uses option keys and enlarges without choosing or storing images',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1920, height: 1080 });
    const rig = await open(page, undefined, true, true, { compare: true });
    const detail = page.locator('[data-part=decision-detail]');
    const zoom = detail.getByRole('button', { name: /Agrandir.*Griser/ });
    const image = rig.chat.decisions.item.renders![1];
    await expect(zoom.locator('img')).toHaveAttribute('src', 'data:image/png;base64,' + image.png);
    await zoom.click();
    const dialog = page.getByRole('dialog', { name: /Griser/ });
    await expect(dialog.getByRole('img')).toBeVisible();
    await expect(dialog.getByRole('img')).toBeInViewport({ ratio: 1 });
    await page.keyboard.press('Escape');
    await expect(zoom).toBeFocused();
    await expect(detail.getByRole('radio', { checked: true })).toHaveCount(0);
    await detail.getByRole('radio', { name: /Griser/ }).check();
    const saved = await page.evaluate(() => JSON.stringify(localStorage));
    expect(saved).toContain(image.digest);
    expect(saved).not.toContain(image.png);
    expect(rig.chat.decisions.calls).toEqual([]);
    rig.chat.decisions.flags.change = 'replace';
    await rig.refresh();
    await expect(zoom).toHaveCount(0);
  },
);

test(
  'After confirmation a documented deadline beats a second choice on the same project',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(
      page,
      (b) => {
        const more = b.needsYou.questions.items.find((q) => q.id === 'q5')!;
        more.actionable = true;
        const urgent = b.needsYou.questions.items.find((q) => q.id === 'q2')!;
        urgent.actionable = true;
        if (!b.needsYou.questions.items.some((q) => q.id === 'group')) {
          urgent.priority = 0;
          urgent.priorityReason = 'deadline';
          urgent.deadline = Date.parse(b.at) + 60_000;
        }
      },
      true,
      true,
    );
    rig.chat.decisions.flags.deadline = Date.now() + 60_000;
    const dialog = await reviewChoices(page);
    await dialog.getByText('Envoyer les 3 réponses').click();
    await expect(dialog.getByText(/Zendesk.*échéance/)).toBeVisible();
    await dialog.getByText('Fermer').click();
    await expect(page.locator('[data-part=projects] [aria-current]')).toContainText('livraisons');
    await expect(page.locator('[data-part=decision-detail]')).toContainText('Échéance');
    expect(rig.chat.decisions.calls).toHaveLength(1);
  },
);

test(
  'A deferred review keeps the answers visible and one way back to review',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const dialog = await reviewChoices(page);
    await dialog.getByText('Plus tard').click();
    const detail = page.locator('[data-part=inline-decision]');
    await expect(detail).toContainText('Même présentation');
    await expect(detail).toContainText('Infobulle');
    await expect(detail).toContainText('Contacts');
    await detail.getByRole('button', { name: 'Reprendre la relecture' }).click();
    await expect(dialog.getByText('Relis tes réponses')).toBeVisible();
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);

test(
  'An outage keeps the focused draft editable without dispatching shortcuts',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const detail = page.locator('[data-part=inline-decision]');
    await detail.getByRole('radio', { name: /Griser/ }).check();
    await detail.getByRole('button', { name: 'Ajouter une précision' }).click();
    const field = detail.getByRole('textbox');
    await field.fill('Test ');
    rig.state.offline = true;
    await expect(page.locator('[data-part=status]')).toContainText('Nouvel essai', { timeout: 8000 });
    await expect(field).toBeFocused();
    await page.keyboard.type('p3');
    await expect(field).toHaveValue('Test p3');
    expect(rig.chat.decisions.calls).toEqual([]);
  },
);
