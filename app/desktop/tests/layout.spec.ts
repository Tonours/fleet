import { expect, test } from '@playwright/test';
import { open } from './rig';
import { personal, personalPage } from './personal';

test('Wide windows keep a readable column after switching desks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1382 });
  await open(page, personal, true, true);
  for (const key of ['1', '2', '1', '3', 'p', '4']) {
    await page.locator(`nav [aria-keyshortcuts="${key}" i]`).click();
    const section = page.locator('[data-part=workspace] > section:not([hidden])');
    expect(await section.evaluate((e) => e.clientWidth)).toBeGreaterThan(650);
    expect(await page.locator('main').evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  }
});

for (const actionable of [false, true])
  test(
    `A long decision remains readable in full (actionable: ${actionable})`,
    { tag: '@flow' },
    async ({ page }) => {
      await page.setViewportSize({ width: 2560, height: 1382 });
      const text = 'Une relecture externe reste en attente. '.repeat(11).trim();
      const rig = await open(
        page,
        (board) => {
          board.needsYou.questions.items = [{ ...board.needsYou.questions.items[0], text, actionable }];
        },
        true,
        true,
      );
      if (actionable) {
        rig.chat.decisions.item.text = text;
        await page.reload();
        await expect(page.locator('[data-part=inline-decision]')).toBeVisible();
      }
      const title = page.getByRole('heading', { level: 1 }).first();
      await expect(title).toHaveText('Question de l’agent');
      const body = title
        .locator('..')
        .locator('p')
        .filter({ hasText: text.slice(0, 20) })
        .first();
      await expect(body).toHaveText(text);
      expect(await body.evaluate((e) => parseFloat(getComputedStyle(e).fontSize))).toBeLessThanOrEqual(16);
      expect(await title.evaluate((e) => e.scrollHeight <= e.clientHeight + 1)).toBe(true);
    },
  );

test(
  'PR descriptions render headings and tables without loading external content',
  { tag: '@flow' },
  async ({ page }) => {
    const rig = await open(page, personal, true);
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in reply)) throw new Error('Missing PR fixture');
    reply.detail.body =
      '## What\n\n| File | Change |\n| --- | --- |\n| `api.ts` | Fix |\n\n> first\n> second\n\nfoo\\_bar\n\n<details>\nexample\n</details>\n\n![image](https://example.org/a)\n\n<img src="/external">';
    request.release(reply);
    const panel = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(panel.getByRole('heading', { name: 'What' })).toBeVisible();
    await expect(panel.getByRole('cell', { name: 'api.ts' })).toBeVisible();
    await expect(panel.locator('blockquote')).toHaveText('first second');
    await expect(panel.getByText('foo_bar')).toBeVisible();
    await expect(panel.getByText('<details> example </details>')).toHaveCSS('white-space', 'pre-wrap');
    await expect(panel.locator('img,iframe,script,details')).toHaveCount(0);
  },
);

test('Fleet separates a watchdog alert from the original report', { tag: '@flow' }, async ({ page }) => {
  const text =
    'Watchdog: prd-42-export (abc) needs attention. Both observations are identical. The agent reports it is done and waiting on an external re-review from alex, with no code left to write. Inspect its task and current session before deciding how to continue.';
  await open(
    page,
    (board) => {
      const first = board.needsYou.questions.items[0];
      board.needsYou.questions.items = [
        { ...first, text, actionable: false, options: [], recommended: undefined },
      ];
      const mission = board.desktop.missions[0];
      mission.name = 'prd-42-export';
      mission.fact = 'Answer question';
    },
    true,
    true,
  );
  await expect(page.getByRole('heading', { name: 'Relecture externe en attente' })).toBeVisible();
  await expect(page.getByText(/L’agent.*alex/)).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Export · PRD-42' })).toBeVisible();
  await expect(page.getByText('Réponse attendue')).toBeVisible();
  await expect(page.getByText(text, { exact: true })).not.toBeVisible();
  await page.getByText('Rapport technique').click();
  await expect(page.getByText(text, { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'En parler' }).click();
  await expect(page.getByRole('heading', { name: 'Export · PRD-42' })).toBeVisible();
});

test('PR headings distinguish the change from its scope', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      personal(b);
      b.prs!.groups![0].items[0].title = 'fix(auth): Refresh expired sessions';
      b.prs!.requests![0].title = 'feat(api): Add filters';
    },
    true,
    true,
  );
  await page.keyboard.press('p');
  await expect(page.getByRole('heading', { name: 'Refresh expired sessions', exact: true })).toBeVisible();
  await expect(page.getByText('Correction · auth').first()).toBeVisible();
  await page.keyboard.press('4');
  await expect(page.getByText('Add filters')).toBeVisible();
});

test('An ordinary question keeps the agent’s wording and context', { tag: '@flow' }, async ({ page }) => {
  const context = 'Le journal mentionne Watchdog: les vérifications ne sont pas terminées. '.repeat(3).trim();
  const question = 'Faut-il attendre les résultats ?';
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [
        { ...b.needsYou.questions.items[0], text: context + '\n' + question, actionable: false },
      ];
    },
    true,
    true,
  );
  await expect(page.getByRole('heading', { name: question })).toBeVisible();
  await expect(page.locator('p').filter({ hasText: context })).toBeVisible();
  await expect(page.getByText('Rapport technique')).toHaveCount(0);
});

for (const reason of [
  'CI failed. The agent reports it is done and waiting on an external re-review from alex.',
  'The agent reports it is done and waiting on an external re-review from alex, but CI is failing.',
]) {
  test('Keep the full conflicting watchdog observation: ' + reason, { tag: '@flow' }, async ({ page }) => {
    await open(
      page,
      (b) => {
        b.needsYou.questions.items = [
          {
            ...b.needsYou.questions.items[0],
            text:
              'Watchdog: utf-8-support (abc) needs attention. ' +
              reason +
              ' Inspect its task and current session before deciding how to continue.',
            actionable: false,
          },
        ];
        b.desktop.missions[0].name = 'utf-8-support';
      },
      true,
      true,
    );
    await expect(page.getByRole('heading', { name: 'Activité de l’agent à vérifier' })).toBeVisible();
    await expect(page.getByRole('heading', { name: 'utf-8-support' })).toBeVisible();
    await expect(page.getByText(reason, { exact: true })).toBeVisible();
  });
}
test('A numbered option is never promoted to a decision', { tag: '@flow' }, async ({ page }) => {
  const text = 'Que faire de la PR ?\n1. Fusionner maintenant ?\n2. Attendre la revue ?';
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [{ ...b.needsYou.questions.items[0], text, actionable: false }];
    },
    true,
    true,
  );
  await expect(page.getByRole('heading', { name: 'Question de l’agent' })).toBeVisible();
  await expect(page.locator('p').filter({ hasText: text })).toBeVisible();
});

test(
  'Mission search still matches the raw slug and the translated status',
  { tag: '@flow' },
  async ({ page }) => {
    await open(
      page,
      (b) => {
        b.desktop.missions[0].name = 'prd-42-export';
        b.desktop.missions[0].fact = 'Answer question';
      },
      true,
      true,
    );
    await page.keyboard.press('Control+k');
    const box = page.getByRole('searchbox', { name: 'Rechercher une destination' });
    await box.fill('prd-42-export');
    await expect(page.getByRole('group', { name: 'Agents' }).getByRole('option').first()).toBeVisible();
    await box.fill('Réponse attendue');
    await expect(
      page.getByRole('group', { name: 'Missions' }).getByRole('option', { name: /Export/ }),
    ).toBeVisible();
  },
);
