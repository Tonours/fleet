import { expect, test, type Page } from '@playwright/test';
import { open } from './rig';

const fleet = (page: Page) => page.getByRole('region', { name: 'Flotte' });

/** Text of the space rows in order: headings, then the first words of each line. */
const outline = (page: Page, name: string) =>
  page
    .getByRole('region', { name })
    .evaluate((section) =>
      [...section.children].map(
        (el) => el.querySelector('h2, strong')?.textContent ?? el.textContent!.trim(),
      ),
    );

test('Flotte groups agents by mission, then lists what has none', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    const d = b.desktop;
    const [mcp, navigation] = d.missions;
    mcp.members[0].state = 'failed';
    mcp.members.push({ ...navigation.members[0], pane: null, slug: 'relecture' });
    d.missions = [mcp, { ...navigation, name: 'Sans agent', fact: 'Ticket à préparer', members: [] }];
    d.agents = [
      { name: 'Agent 1', project: 'MCP', state: 'running', fact: 'Contrôle' },
      { name: 'Veilleur', project: null, state: 'error', fact: 'Délai dépassé' },
    ];
    d.others = [{ session: 'pane-9', name: 'Essai libre', state: 'idle' }];
  });
  await page.keyboard.press('3');
  expect(await outline(page, 'Flotte')).toEqual([
    'Flotte',
    ...['MCP', 'Agent 1', 'relecture'],
    ...['Sans agent', 'Ticket à préparer'],
    ...['Sessions sans mission', 'Essai libre'],
    ...['2 agents dans le relevé', 'Agent 1', 'Veilleur'],
  ]);
  const row = (text: string) => fleet(page).locator('summary').filter({ hasText: text });
  await expect(row('Agent 1').first().locator('[data-tone=destructive]')).toHaveText('En échec');
  await expect(row('relecture')).toContainText('En cours');
  await expect(row('Essai libre')).toContainText('Disponible');
  await expect(row('Agent 1').last()).toContainText('MCP · MCP');
  await expect(row('Veilleur')).toContainText('Sans mission');
  await expect(row('Veilleur')).toContainText('Dernier passage en échec');
  // A mission without agents is still on the J and K path and can be discussed.
  await fleet(page).getByRole('button', { name: 'En parler' }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Sans agent' })).toBeVisible();
});

for (const ok of [true, false])
  test(
    `T18 · a session id is copied ${ok ? 'and said so afterwards' : 'or shown when refused'}`,
    {
      tag: '@flow',
    },
    async ({ page }) => {
      await open(page);
      await page.evaluate((ok) => {
        const held = window as unknown as { settle: () => void; text: string };
        Object.defineProperty(navigator, 'clipboard', {
          value: {
            writeText: (text: string) =>
              new Promise<void>((done, fail) => {
                held.text = text;
                held.settle = () => (ok ? done() : fail(new Error('denied')));
              }),
          },
        });
      }, ok);
      await page.keyboard.press('3');
      await fleet(page).locator('summary').first().click();
      const copy = fleet(page).locator('[data-part=copy]').first();
      await copy.getByRole('button', { name: 'Copier l’ID' }).click();
      expect(await page.evaluate(() => (window as unknown as { text: string }).text)).toBe('s0');
      await page.waitForTimeout(100);
      await expect(copy).toHaveText('Copier l’ID');
      await page.evaluate(() => (window as unknown as { settle: () => void }).settle());
      if (ok) await expect(copy).toContainText('Copié');
      else {
        await expect(copy).toContainText('Copie impossible. Sélectionne ce texte : s0');
        await expect(copy).not.toContainText('Copié');
      }
    },
  );

const own = (page: Page) => page.getByRole('region', { name: 'Mes PR' });

test(
  'Mes PR shows the title, the fact and who is expected without opening a row',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, (b) => {
      b.prs!.groups![0].items[1].forYou = false;
      b.prs!.groups![0].items[1].fact = 'Prête à fusionner';
    });
    await page.keyboard.press('p');
    const rows = own(page).locator('summary');
    await expect(rows).toHaveCount(3);
    await expect(rows.nth(0).locator('strong')).toHaveText('Affiner les droits');
    await expect(rows.nth(0)).toContainText('atelier/portail #42');
    await expect(rows.nth(0)).toContainText('Retour de review');
    await expect(rows.nth(0).getByText('Pour toi')).toBeVisible();
    await expect(rows.nth(1)).toContainText('Prête à fusionner');
    await expect(rows.nth(1).getByText('Pour toi')).toHaveCount(0);
  },
);

test('H toggles the last hour in Mes PR and nowhere else', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true);
  const box = page.getByRole('checkbox', { name: 'Dernière heure' });
  await page.keyboard.press('h');
  await page.keyboard.press('p');
  await expect(box).not.toBeChecked();
  await expect(box).toHaveAttribute('aria-keyshortcuts', 'H');
  await page.keyboard.press('h');
  await expect(box).toBeChecked();
  await expect(own(page).locator('summary')).toHaveCount(2);
  // Neither behind a dialog, nor with a modifier, nor while typing.
  await page.keyboard.press('?');
  await page.keyboard.press('h');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+h');
  await expect(box).toBeChecked();
  await page.keyboard.press('2');
  await page.getByRole('textbox', { name: 'Message à Fleet' }).pressSequentially('hh');
  await page.keyboard.press('Escape');
  await page.getByRole('button', { name: 'Mes PR', exact: true }).click();
  await expect(box).toBeChecked();
  await page.keyboard.press('h');
  await expect(box).not.toBeChecked();
});
