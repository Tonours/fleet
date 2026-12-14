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
  await expect(page.getByText('Add filters').first()).toBeVisible();
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill('fix(auth):');
  await expect(page.getByRole('option', { name: /Refresh expired sessions/ })).toBeVisible();
});

test('An ordinary question keeps the agent’s wording and context', { tag: '@flow' }, async ({ page }) => {
  const context = 'Le journal mentionne Watchdog: les vérifications ne sont pas terminées. '.repeat(3).trim();
  const question = 'Fini. Faut-il attendre les résultats ?';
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
test(
  'A long PR keeps both sidebars visible and switching PRs resets only the detail',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 800 });
    const rig = await open(
      page,
      (b) => {
        personal(b);
        const group = b.prs!.groups![0];
        group.items = Array.from({ length: 40 }, (_, i) => ({
          ...group.items[0],
          number: i + 1,
          title: 'Modification ' + (i + 1),
        }));
      },
      true,
      true,
    );
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in reply)) throw new Error('Missing PR fixture');
    reply.detail.body = 'Une longue description.\n\n'.repeat(200);
    request.release(reply);
    const main = page.locator('main');
    const list = page.getByRole('complementary', { name: 'Liste des PR' });
    const status = page.getByRole('complementary', { name: 'État de la PR' });
    const y = async () =>
      Promise.all([list, status].map((side) => side.evaluate((e) => e.getBoundingClientRect().top)));
    await expect(status.getByText(/Build/)).toBeVisible();
    const top = await y();
    const offset = await list.evaluate((e) => (e.scrollTop = 500));
    await main.evaluate((e) => (e.scrollTop = 1600));
    expect(await main.evaluate((e) => e.scrollTop)).toBeGreaterThan(1000);
    await expect.poll(y).toEqual(top);
    await list.getByText('Modification 10', { exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Modification 10' })).toBeVisible();
    expect(await list.evaluate((e) => e.scrollTop)).toBe(offset);
    expect(await main.evaluate((e) => e.scrollTop)).toBe(0);
  },
);

test(
  'A short decision leaves room for recent activity on a large display',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 2560, height: 1382 });
    await open(
      page,
      (b) => {
        b.needsYou.questions.items = [
          { ...b.needsYou.questions.items[0], text: 'Comment poursuivre ?', actionable: false },
        ];
      },
      true,
      true,
    );
    await expect(page.getByRole('heading', { name: 'Activité récente' })).toBeInViewport();
    const gap = await page
      .locator('[data-part=decision-detail]')
      .evaluate(
        (el) =>
          el.querySelector('time')!.getBoundingClientRect().top -
          el.querySelector('[data-action=discuss]')!.getBoundingClientRect().bottom,
      );
    expect(gap).toBeLessThan(80);
  },
);

test(
  'A large mission directory keeps the conversation reachable and filters locally',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1920, height: 900 });
    await open(
      page,
      (b) => {
        const m = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: 50 }, (_, i) => ({
          ...m,
          id: 'thread:t' + i,
          name: 'prd-' + (i + 1) + '-export',
          members: [{ ...m.members[0], id: 't' + i, pane: null, slug: 'prd-' + (i + 1) + '-export' }],
        }));
      },
      true,
      true,
    );
    await page.keyboard.press('2');
    const field = page.getByRole('searchbox', { name: 'Filtrer les missions' });
    const message = page.getByLabel('Message à Fleet');
    await expect(field).toBeVisible();
    await expect(message).toBeInViewport();
    expect((await field.boundingBox())!.x).toBeLessThan((await message.boundingBox())!.x);
    await message.fill('Brouillon');
    await field.fill('prd-49-export');
    const rows = page.locator('[data-part=missions] button[data-item]');
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toHaveText(/Export · PRD-49/);
    await page.locator('nav [aria-keyshortcuts="3"]').click();
    await expect(page.locator('[aria-label="Flotte"] [data-mission]')).toHaveCount(50);
    expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBe(900);
    await page.locator('nav [aria-keyshortcuts="2"]').click();
    await expect(field).toHaveValue('prd-49-export');
    await page.setViewportSize({ width: 900, height: 720 });
    await expect(message).toHaveValue('Brouillon');
    await expect(message).toBeInViewport();
    await expect(field).toBeHidden();
    await page.getByRole('button', { name: /Missions · 50/ }).click();
    await expect(field).toHaveValue('prd-49-export');
    await rows.first().click();
    await expect(page.getByRole('heading', { name: 'Export · PRD-49' })).toBeVisible();
  },
);

test('Fleet formats replies while keeping the original request literal', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, undefined, true, true);
  chat.handle({ message: {
    conversation: 'global', epoch: 'test', operation: 'format', previous: 0,
    message: '**Où en est-on ?**',
  } });
  chat.turns[0].reply = [
    '**Où on en est :** la mission `prd-42-export` avance.',
    '**Recommandation :** ouvrir **Suivre cette mission**.',
    '- Vérifier la CI\n- Relire les tests',
    'Commande à vérifier',
    '```sh\ngit status\n```',
    '---',
    '<img src="/external">\n\n![image](https://example.org/a) [lien](https://example.org)',
  ].join('\n\n');
  await page.keyboard.press('2');
  const message = page.locator('[data-part=message]');
  await expect(message.getByText('**Où en est-on ?**', { exact: true })).toBeVisible();
  await expect(message.locator('strong')).toHaveText(['Où on en est :', 'Recommandation :', 'Suivre cette mission']);
  await expect(message.locator('code')).toHaveText('prd-42-export');
  await expect(message.getByRole('listitem')).toHaveCount(2);
  await expect(message.locator('pre')).toHaveText('git status');
  await expect(message.locator('p + pre')).toHaveCSS('margin-top', '12px');
  await expect(message.getByRole('separator')).toHaveCount(1);
  await expect(message.locator('img,iframe,a,script')).toHaveCount(0);
});

test(
  'Desktop keeps a constant bottom status bar across all 5 spaces and hides focus ring on pointer clicks',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, personal, true, true);
    for (const key of ['1', '2', '3', 'p', '4']) {
      await page.locator(`nav [aria-keyshortcuts="${key}" i]`).click();
      const state = await page.evaluate(() => {
        const status = document.querySelector('[data-part=status]')!;
        const main = document.querySelector('main')!;
        return {
          order: getComputedStyle(status).order,
          belowMain: status.getBoundingClientRect().top >= main.getBoundingClientRect().bottom - 1,
          pointerFocus: main.hasAttribute('data-pointer-focus'),
          outlineStyle: getComputedStyle(main).outlineStyle,
        };
      });
      expect(state, key).toEqual({
        order: '1',
        belowMain: true,
        pointerFocus: true,
        outlineStyle: 'none',
      });
    }
    await page.keyboard.press('3');
    const kb = await page.evaluate(() => {
      const main = document.querySelector('main')!;
      const before = {
        pointerFocus: main.hasAttribute('data-pointer-focus'),
        focusVisible: main.matches(':focus-visible'),
        outlineStyle: getComputedStyle(main).outlineStyle,
      };
      // Prove the utilities-layer rule suppresses focus-visible even when WebKit matches :focus-visible on pointer click.
      main.setAttribute('data-pointer-focus', '');
      const suppressed = {
        focusVisible: main.matches(':focus-visible'),
        outlineStyle: getComputedStyle(main).outlineStyle,
      };
      main.removeAttribute('data-pointer-focus');
      return { before, suppressed };
    });
    expect(kb).toEqual({
      before: { pointerFocus: false, focusVisible: true, outlineStyle: 'solid' },
      suppressed: { focusVisible: true, outlineStyle: 'none' },
    });
  },
);

test(
  'PR detail renders Markdown comments, prioritizes CI, folds skipped checks, and avoids letter-breaking tables',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 949 });
    const rig = await open(page, personal, true);
    const request = rig.holdRequest('personal');
    await page.keyboard.press('p');
    await expect.poll(request.calls).toBe(1);
    const reply = personalPage({ head: 'a'.repeat(40) }, Date.now());
    if (!('detail' in reply)) throw new Error('Missing PR fixture');
    reply.detail.body = 'Texte normal.\n\n| Fichier | État |\n| --- | --- |\n| `very_long_component_file.test.ts` | OK |';
    reply.detail.comments = {
      partial: false,
      items: [
        {
          author: 'lea',
          at: '2026-04-01T09:00:00Z',
          text: '**Point important** : vérifier `api.ts`.\n\n![ext](https://example.org/x)',
        },
      ],
    };
    reply.detail.checks = {
      partial: true,
      summary: null,
      items: [
        { name: 'Skip A', status: 'SKIPPED' },
        { name: 'Skip B', status: 'SKIPPED' },
        { name: 'Lint', status: 'SUCCESS' },
        { name: 'Cancelled job', status: 'CANCELLED' },
        { name: 'Boot failure', status: 'STARTUP_FAILURE' },
        { name: 'Needs approval', status: 'ACTION_REQUIRED' },
        { name: 'Unit tests', status: 'FAILURE' },
      ],
    };
    request.release(reply);
    const panel = page.getByRole('region', { name: 'Détail GitHub' });
    await expect(panel.getByRole('cell', { name: 'very_long_component_file.test.ts' })).toBeVisible();
    const inks = await page.evaluate(() => {
      const fg = getComputedStyle(document.body).color;
      const h2 = document.querySelector('[aria-label="Détail GitHub"] h2')!;
      const p = [...document.querySelectorAll('[aria-label="Détail GitHub"] p')].find(
        (el) => el.textContent?.includes('Texte normal.'),
      )!;
      const td = document.querySelector('[aria-label="Détail GitHub"] td')!;
      return {
        h2Fg: getComputedStyle(h2).color === fg,
        pFg: getComputedStyle(p).color === fg,
        tdWrap: getComputedStyle(td).overflowWrap,
      };
    });
    expect(inks).toEqual({ h2Fg: true, pFg: true, tdWrap: 'break-word' });

    await panel.getByRole('button', { name: 'Commentaires', exact: true }).click();
    await expect(panel.locator('strong', { hasText: 'Point important' })).toBeVisible();
    await expect(panel.locator('code', { hasText: 'api.ts' })).toBeVisible();
    await expect(panel.locator('img')).toHaveCount(0);

    const ciTab = panel.getByRole('button', { name: 'CI', exact: true });
    await expect(ciTab).toContainText('1/5+');
    await ciTab.click();
    const unitY = (await panel.getByText('Unit tests').boundingBox())!.y;
    const bootY = (await panel.getByText('Boot failure').boundingBox())!.y;
    const actionY = (await panel.getByText('Needs approval').boundingBox())!.y;
    const lintY = (await panel.getByText('Lint').boundingBox())!.y;
    expect(unitY).toBeLessThan(lintY);
    expect(bootY).toBeLessThan(lintY);
    expect(actionY).toBeLessThan(lintY);
    await expect(panel.getByText(/3 en échec.*1 réussi.*1 autre.*2 ignorés/)).toBeVisible();
    await expect(panel.getByText('Skip A')).toBeHidden();
    await panel.getByText('2 contrôles ignorés').click();
    await expect(panel.getByText('Skip A')).toBeVisible();
  },
);

test(
  'Flotte and Reviews filter cleanly at scale and Flotte keeps dividers between single-member missions',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(
      page,
      (b) => {
        const m = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: 10 }, (_, i) => ({
          ...m,
          id: 'thread:m' + i,
          name: i === 0 ? 'MCP' : 'prd-' + i + '-task',
          members: [
            {
              ...m.members[0],
              id: 'm' + i,
              project: i === 0 ? 'MCP' : 'Portail',
              slug: i === 0 ? 'MCP' : 'prd-' + i + '-task',
              state: i === 1 ? 'failed' : 'running',
              pane: null,
            },
          ],
        }));
        b.prs!.requests = Array.from({ length: 8 }, (_, i) => ({
          repo: 'atelier/app',
          number: 100 + i,
          title: 'PR collegue ' + i,
        }));
        b.desktop.history.items = [
          {
            ...b.desktop.history.items[0],
            id: 'h-fail',
            repo: 'atelier/app',
            number: 100,
            state: 'failed',
            delivery: 'unavailable',
          },
        ];
      },
      true,
      true,
    );
    await page.keyboard.press('3');
    const fleetSection = page.getByRole('region', { name: 'Flotte' });
    await expect(fleetSection.locator('[data-part=fleet-desk]')).toBeVisible();
    await fleetSection.getByRole('button', { name: /À vérifier/ }).click();
    await expect(fleetSection.locator('[data-mission]')).toHaveCount(1);
    await fleetSection.getByRole('button', { name: /Toutes/ }).click();
    await fleetSection.getByRole('searchbox', { name: 'Filtrer la flotte' }).fill('prd-7');
    await expect(fleetSection.locator('[data-mission]')).toHaveCount(1);

    await page.locator('nav [aria-keyshortcuts="4"]').click();
    const reviewsSection = page.getByRole('region', { name: 'Reviews' });
    await expect(reviewsSection.locator('[data-part=reviews-desk]')).toBeVisible();
    await reviewsSection.getByRole('button', { name: /À vérifier/ }).click();
    await expect(reviewsSection.locator('[data-item]')).toHaveCount(1);
    await reviewsSection.getByRole('button', { name: /Toutes/ }).click();
    await reviewsSection.getByRole('searchbox', { name: 'Filtrer les reviews' }).fill('collegue 5');
    await expect(reviewsSection.locator('[data-item]')).toHaveCount(1);
  },
);

test(
  'MissionDirectory omits identical project subtitles, Feed avoids duplicate Session lines, and Avec Fleet keeps its title on 900x720',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const { chat } = await open(
      page,
      (b) => {
        const m = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: 8 }, (_, i) => ({
          ...m,
          id: 'thread:d' + i,
          name: i === 0 ? 'MCP' : 'mission-' + i,
          members: [
            {
              ...m.members[0],
              id: 'd' + i,
              project: i === 0 ? 'MCP' : 'AutreProjet',
              slug: i === 0 ? 'MCP' : 'mission-' + i,
              pane: null,
            },
          ],
        }));
        b.desktop.feed.events = [
          {
            seq: 99,
            at: b.at,
            kind: 'session',
            mission: null,
            thread: null,
            root: null,
            slug: null,
            project: null,
            subject: '',
            text: '',
            incomplete: false,
          },
        ];
      },
      true,
      true,
    );
    const sessionRow = page.locator('[data-seq="99"] summary');
    await expect(sessionRow).toBeVisible();
    expect((await sessionRow.textContent())!.match(/Session/g)?.length).toBe(1);

    chat.handle({
      message: {
        conversation: 'global',
        epoch: 'test',
        operation: 'short-1',
        previous: 0,
        message: 'Bonjour',
      },
    });
    await page.keyboard.press('2');
    await expect(page.getByText('Bonjour', { exact: true })).toBeVisible();
    const mcpButton = page.locator('[data-part=missions] button[data-item]').first();
    await expect(mcpButton).toHaveText('MCP');

    await page.setViewportSize({ width: 900, height: 720 });
    await page.keyboard.press('1');
    await page.keyboard.press('2');
    await expect(page.getByText('Bonjour', { exact: true })).toBeVisible();
    await expect(page.getByRole('heading', { level: 1, name: 'Avec Fleet' })).toBeInViewport();
  },
);

test(
  'Filters stay clearable after refreshes, palette clears active filters, and compact PR selection keeps keyboard focus',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    let count = 8;
    const rig = await open(
      page,
      (b) => {
        personal(b);
        const m = b.desktop.missions[0];
        b.desktop.missions = Array.from({ length: count }, (_, i) => ({
          ...m,
          id: 'thread:f' + i,
          name: 'mission-filter-' + i,
          members: [
            {
              ...m.members[0],
              id: 'f' + i,
              slug: 'mission-filter-' + i,
              pane: null,
            },
          ],
        }));
        const group = b.prs!.groups![0];
        b.prs!.read = count;
        b.prs!.total = 20;
        group.items = Array.from({ length: count }, (_, i) => ({
          ...group.items[0],
          number: 50 + i,
          title: 'PR sujet ' + i,
        }));
      },
      true,
      true,
    );
    // Filter Flotte, shrink below threshold on refresh, ensure filter input stays visible to clear.
    await page.keyboard.press('3');
    const fleetSearch = page.getByRole('searchbox', { name: 'Filtrer la flotte' });
    await fleetSearch.fill('mission-filter-7');
    count = 4;
    await rig.refresh();
    await expect(fleetSearch).toBeVisible();
    await expect(page.getByText('Aucune mission ne correspond à ce filtre.')).toBeVisible();
    // Palette jump to an existing mission clears the Flotte filter instead of reporting absent.
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill('mission-filter-2');
    await page.getByRole('option', { name: /mission-filter-2/ }).first().click();
    await expect(page.getByText('Absent du dernier relevé')).toHaveCount(0);
    await expect(fleetSearch).toHaveCount(0);

    // Partial read + PR filter never triggers false "PR absente du relevé partiel" or drops selection.
    count = 8;
    await rig.refresh();
    await page.keyboard.press('p');
    const prSearch = page.getByRole('searchbox', { name: 'Filtrer mes PR' });
    await prSearch.fill('PR sujet 5');
    await expect(page.getByText(/PR absente du relevé partiel/)).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'PR sujet 0' })).toBeVisible();

    // Below 64rem, picking a PR via keyboard returns focus to the list toggle (never body).
    await prSearch.fill('');
    await page.setViewportSize({ width: 900, height: 720 });
    const toggle = page.getByRole('button', { name: /Liste des PR/ });
    await toggle.click();
    const prRow = page.getByRole('button', { name: /PR sujet 2/ });
    await prRow.focus();
    await page.keyboard.press('Enter');
    await expect(toggle).toBeFocused();
    await expect(page.getByRole('heading', { name: 'PR sujet 2' })).toBeVisible();

    // Below 64rem with list collapsed, jumping via palette from Fil or Mes PR focuses the new PR heading (never body/main).
    for (const startKey of ['1', 'p'] as const) {
      await page.keyboard.press(startKey);
      const targetName = startKey === '1' ? 'PR sujet 5' : 'PR sujet 6';
      await page.keyboard.press('Control+k');
      await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill(targetName);
      await page.getByRole('option', { name: new RegExp(targetName) }).first().click();
      const targetHeading = page.getByRole('heading', { name: targetName });
      await expect(targetHeading).toBeVisible();
      await expect(targetHeading).toBeFocused();
    }
  },
);

test(
  'Resolved missions stay out of À vérifier, PR titles cross-link, spawn-failed surfaces, and Enter sends',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(
      page,
      (b) => {
        personal(b);
        const m0 = b.desktop.missions[0];
        const linkedPr = b.prs!.groups![0].items[0];
        linkedPr.title = 'feat(navigation-bar): switch environment from the account menu';
        linkedPr.number = 10519;
        b.desktop.missions = [
          {
            ...m0,
            id: 'thread:live0',
            name: 'forestadmin-10519-ci',
            members: [
              {
                ...m0.members[0],
                id: 'live0',
                project: 'product',
                slug: 'forestadmin-10519-ci',
                state: 'working',
                stage: 'progress',
                pane: null,
                pr: { number: 10519, state: 'OPEN', url: null },
              },
            ],
          },
          ...Array.from({ length: 7 }, (_, i) => ({
            ...m0,
            id: 'thread:done' + i,
            name: 'resolved-task-' + i,
            members: [
              {
                ...m0.members[0],
                id: 'done' + i,
                project: 'offload',
                slug: 'resolved-task-' + i,
                state: 'resolved',
                stage: 'failed',
                pane: null,
                pr: null,
              },
            ],
          })),
        ];
        b.desktop.feed.events = [
          {
            ...b.desktop.feed.events.at(-1)!,
            kind: 'session',
            text: 'ended spawn-failed',
          },
        ];
      },
      true,
      true,
    );
    // spawn-failed surfaces as destructive badge instead of generic "Session".
    await expect(page.locator('[data-seq] [data-tone=destructive]').first()).toContainText('Session en échec');
    // Fil promotes linked PR human title over raw slug.
    await expect(page.getByText('switch environment from the account menu').first()).toBeVisible();

    // Flotte defaults to En cours (hiding the 7 resolved-only missions) and reports 0 À vérifier.
    await page.keyboard.press('3');
    const fleet = page.getByRole('region', { name: 'Flotte' });
    await expect(fleet.locator('[data-mission]')).toHaveCount(1);
    await expect(fleet.getByRole('button', { name: 'À vérifier (0)' })).toBeVisible();
    await expect(fleet.getByRole('button', { name: 'Terminées (7)' })).toBeVisible();
    await expect(fleet.getByText('switch environment from the account menu').first()).toBeVisible();

    // Avec Fleet: Shift+Enter adds a newline, Enter sends the message.
    await page.keyboard.press('2');
    const box = page.getByRole('textbox', { name: 'Message à Fleet' });
    await box.fill('Ligne 1');
    await box.press('Shift+Enter');
    await box.type('Ligne 2');
    await expect(box).toHaveValue('Ligne 1\nLigne 2');
    await box.press('Enter');
    await expect(page.locator('[data-part=message]').last()).toContainText('Ligne 1');
    await expect(box).toHaveValue('');
  },
);
