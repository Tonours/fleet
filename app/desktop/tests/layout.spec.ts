import { expect, test, type Locator, type Page } from '@playwright/test';
import { about, faint, focusMark, headline, open, readingLine, recall, request, seedMessages, stopped, visit } from './rig';
import { personal, personalPage } from './personal';

test('Wide windows keep a readable column after switching desks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1382 });
  await open(page, personal, true, true);
  for (const view of ['Fleet', 'Mes PR', 'Fleet', 'Reviews'] as const) {
    await visit(page, view);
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
        await expect(page.locator('[data-part=ask-decision]')).toBeVisible();
      }
      const title = request(page).getByRole('heading', { level: 2 });
      await expect(title).toHaveText(`${actionable ? 'Interface' : 'MCP'} attend ta décision.`);
      const body = request(page).locator('[data-part=request-text]');
      const whole = () => body.evaluate((e) => e.scrollHeight <= e.clientHeight + 1);
      await expect(body).toHaveText(text);
      expect(await whole()).toBe(false);
      // With columns its first lines stand over the answers, and the whole of it is beside.
      const beside = page.locator('#side-pane').getByText(text, { exact: true });
      await expect(beside).toBeInViewport({ ratio: 1 });
      // One rem at most: a large screen makes everything one eighth larger.
      const size = (e: Element) => parseFloat(getComputedStyle(e).fontSize);
      for (const words of [body, beside])
        expect(await words.evaluate(size)).toBeLessThanOrEqual(await page.locator('html').evaluate(size));
      expect(await title.evaluate((e) => e.scrollHeight <= e.clientHeight + 1)).toBe(true);
      await page.setViewportSize({ width: 900, height: 1382 });
      await expect.poll(whole, 'on one page').toBe(true);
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
        { ...first, text, deadline: Date.parse(board.at) - 3_600_000, actionable: false, options: [], recommended: undefined },
      ];
    },
    true,
    true,
  );
  await expect(page.getByRole('heading', { name: 'Relecture externe en attente' })).toBeVisible();
  await expect(page.locator('[data-part=request-from]')).toHaveText(/, à vérifier .*, échéance dépassée depuis .*\d\d:\d\d/);
  await expect(page.getByText(/L’agent.*alex/)).toBeVisible();
  await expect(page.getByText(text, { exact: true })).not.toBeVisible();
  for (const colorScheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme });
    await page.getByText('Rapport technique').press('Shift');
    // The colours change over a moment.
    await expect.poll(() => faint(page, 'texts'), `${colorScheme}, under the focus`).toEqual([]);
  }
  await page.getByText('Rapport technique').click();
  await expect(page.getByText(text, { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'M’en parler' }).click();
  await expect(about(page)).toContainText('À propos de « Relecture externe en attente »');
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
  await page.keyboard.press('3');
  await expect(page.getByText('Add filters').first()).toBeVisible();
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill('fix(auth):');
  await expect(page.getByRole('option', { name: /Refresh expired sessions/ })).toBeVisible();
});

test('An ordinary question keeps the agent’s wording and context', { tag: '@flow' }, async ({ page }) => {
  const context = 'Le journal mentionne Watchdog: les vérifications ne sont pas terminées. '.repeat(3).trim();
  const question = 'Faut-il attendre les résultats ?';
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [
        { ...b.needsYou.questions.items[0], text: `${context}\nFini. ${question}`, actionable: false },
      ];
    },
    true,
    true,
  );
  await expect(request(page).getByRole('heading', { name: question, exact: true })).toBeVisible();
  await expect(page.locator('#side-pane').getByText('Fini.')).toHaveText(`${context}\nFini. ${question}`);
  await page.setViewportSize({ width: 900, height: 720 });
  const why = request(page).locator('[data-part=request-why]');
  await expect(why).toBeVisible();
  expect(await why.textContent()).toBe(`${context}\nFini.`);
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
      },
      true,
      true,
    );
    await expect(page.getByRole('heading', { name: 'Activité de l’agent à vérifier' })).toBeVisible();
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
  await expect(request(page).getByRole('heading', { name: 'MCP attend ta décision.' })).toBeVisible();
  const whole = request(page).locator('[data-part=request-text]');
  await expect(whole).toBeVisible();
  expect(await whole.textContent()).toBe(text);
});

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

test('Fleet formats replies while keeping the original request literal', { tag: '@flow' }, async ({ page }) => {
  let tick = 0;
  const { chat, refresh } = await open(
    page,
    (b) => {
      b.at = new Date(Date.parse(b.at) + 1000 * ++tick).toISOString();
    },
    true,
    true,
  );
  chat.handle({
    message: {
      conversation: 'global',
      epoch: 'test',
      operation: 'format',
      previous: 0,
      message: '**Où en est-on ?**',
    },
  });
  chat.turns[0].reply = [
    '**Où on en est :** la mission `prd-42-export` avance.',
    '**Recommandation :** ouvrir **Suivre cette mission**.',
    '- Vérifier la CI\n- Relire les tests',
    'Commande à vérifier',
    '```sh\ngit status\n```',
    '---',
    '<img src="/external">\n\n![image](https://example.org/a) [lien](https://example.org)',
  ].join('\n\n');
  await refresh();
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
  'Desktop keeps one bar and nothing under the page across all 3 spaces, and marks its reading area for the keyboard only',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(page, personal, true, true);
    for (const view of ['Fleet', 'Mes PR', 'Reviews'] as const) {
      await visit(page, view);
      const state = await page.evaluate(() => {
        const bar = document.querySelector('header')!.getBoundingClientRect();
        const main = document.querySelector('main')!;
        const reading = document.querySelector('[data-part=split] > :first-child')!.getBoundingClientRect();
        return {
          bar: [bar.top, bar.bottom],
          reading: [reading.top, reading.bottom],
          pointerFocus: main.hasAttribute('data-pointer-focus'),
          outlineStyle: getComputedStyle(main).outlineStyle,
        };
      });
      expect(state, view).toEqual({
        bar: [0, 56],
        reading: [56, 900],
        pointerFocus: true,
        outlineStyle: 'none',
      });
      expect(await readingLine(page), view).toBeNull();
    }
    await page.keyboard.press('p');
    const main = page.getByRole('main');
    const focus = () =>
      main.evaluate((el) => ({
        pointerFocus: el.hasAttribute('data-pointer-focus'),
        focusVisible: el.matches(':focus-visible'),
        outlineStyle: getComputedStyle(el).outlineStyle,
      }));
    expect(await focus()).toEqual({ pointerFocus: false, focusVisible: true, outlineStyle: 'none' });
    expect(await readingLine(page)).toEqual({ height: '1px', ink: true });
    // The ring is for a system that asks for more contrast.
    await page.emulateMedia({ contrast: 'more' });
    expect(await focus()).toMatchObject({ focusVisible: true, outlineStyle: 'solid' });
    // A pointer leaves neither of them behind it.
    await main.evaluate((el) => el.setAttribute('data-pointer-focus', ''));
    expect(await focus()).toMatchObject({ focusVisible: true, outlineStyle: 'none' });
    expect(await readingLine(page)).toBeNull();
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
    await expect(panel).toContainText('CI partielle · 7 contrôles reçus · 3 en échec · 1 réussi · 1 autre · 2 ignorés');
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
  'Reviews filter cleanly at scale and compact PR selection keeps keyboard focus',
  { tag: '@flow' },
  async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await open(
      page,
      (b) => {
        personal(b);
        const group = b.prs!.groups![0];
        b.prs!.read = 8;
        b.prs!.total = 20;
        group.items = Array.from({ length: 8 }, (_, i) => ({
          ...group.items[0],
          number: 50 + i,
          title: 'PR sujet ' + i,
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
    await visit(page, 'Reviews');
    const reviewsSection = page.getByRole('region', { name: 'Reviews' });
    await expect(reviewsSection.locator('[data-part=reviews-desk]')).toBeVisible();
    await reviewsSection.getByRole('button', { name: /À vérifier/ }).click();
    await expect(reviewsSection.locator('[data-item]')).toHaveCount(1);
    await reviewsSection.getByRole('button', { name: /Toutes/ }).click();
    await reviewsSection.getByRole('searchbox', { name: 'Filtrer les reviews' }).fill('collegue 5');
    await expect(reviewsSection.locator('[data-item]')).toHaveCount(1);

    // Partial read + PR filter never triggers false "PR absente du relevé partiel".
    await visit(page, 'Mes PR');
    const prSearch = page.getByRole('searchbox', { name: 'Filtrer mes PR' });
    await prSearch.fill('PR sujet 5');
    await expect(page.getByText(/PR absente du relevé partiel/)).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'PR sujet 0' })).toBeVisible();

    // Below 64rem, picking a PR via keyboard returns focus to the list toggle.
    await prSearch.fill('');
    await page.setViewportSize({ width: 900, height: 720 });
    const toggle = page.getByRole('button', { name: /Liste des PR/ });
    await toggle.click();
    const prRow = page.getByRole('button', { name: /PR sujet 2/ });
    await prRow.focus();
    await page.keyboard.press('Enter');
    await expect(toggle).toBeFocused();
    await expect(page.getByRole('heading', { name: 'PR sujet 2' })).toBeVisible();

    // Below 64rem with list collapsed, jumping via palette from Fleet or Mes PR focuses the new PR heading.
    for (const startKey of ['1', 'p'] as const) {
      await page.getByRole('main').focus();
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

const waits = (page: Page) => page.getByRole('complementary', { name: 'Ce qui t’attend' });
/** Opens all that waits, and goes to its last line. */
async function lastToCome(page: Page) {
  await request(page).getByRole('button', { name: 'cinq autres' }).press('Enter');
  await expect(waits(page).getByRole('heading', { level: 2 })).toBeFocused();
  const lines = waits(page).getByRole('listitem').getByRole('button');
  await expect(lines).toHaveCount(8);
  for (let i = 0; i < 8; i++) await page.keyboard.press('j');
  await expect(lines.last()).toBeFocused();
  return lines;
}

test('Fleet keeps a long queue one key away from the request', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const rig = await open(page, personal, true, true);
  const card = page.locator('[data-part=ask-decision]');
  await expect(card).toBeVisible();
  await expect(request(page).locator('[data-part=request-next]')).toHaveText('Ensuite : Navigation, Zendesk et cinq autres.');
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill('Mon brouillon');
  const choice = card.getByRole('radio').first();
  await choice.check();
  const lines = await lastToCome(page);
  await expect(lines.last()).toBeInViewport({ ratio: 0.99 });
  await page.keyboard.press('Enter');
  await expect(page.locator('[data-part=readonly-decision]')).toContainText('Autoriser une synchronisation manuelle');
  await expect(headline(page)).toBeFocused();
  await request(page).getByRole('button', { name: 'MCP', exact: true }).click();
  await expect(choice).toBeChecked();
  await expect(input).toHaveValue('Mon brouillon');
  expect(rig.chat.decisions.calls).toHaveLength(0);
  expect(rig.chat.state.dispatches).toBe(0);
});

/** What waits next is said after the button: a low window has it under the fold. */
for (const [width, height, compare, ends] of [[900, 720, false, [0]], [1280, 820, false, [0, 1]], [1280, 820, true, [0, 1]]] as const) {
  test(`Decision${compare ? ' with two images' : ''} and empty composer fit together at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, personal, true, true, { eligible: false, compare });
    const card = page.locator('[data-part=ask-decision]');
    const composer = page.locator('[data-part=composer]');
    await expect(page.getByRole('radio').first()).toBeVisible();
    const images = page.locator('main img, #side-pane img');
    await expect(images).toHaveCount(compare ? 2 : 0);
    await expect(page.locator('[data-part=return]')).toBeAttached();
    // With a wide font, as in CI, the sentence of the return takes two lines.
    await page.addStyleTag({ content: '[data-part=return] summary { min-height: 56px }' });
    const [answers, act] = [card.locator('[data-part^=option]'), card.locator('[data-part=request-acts]')];
    for (const end of ends) {
      await page.getByRole('main').evaluate((main, end) => { main.scrollTop = end * main.scrollHeight; }, end);
      for (const part of [card.getByRole('heading', { level: 2 }), ...(await answers.all()), act]) await expect(part).toBeInViewport({ ratio: 1 });
      await expect(composer).toBeInViewport({ ratio: 1 });
      await expect(stopped(page)).toBeInViewport({ ratio: 1 });
      for (const image of await images.all()) await expect(image).toBeInViewport({ ratio: 1 });
      // The composer is pinned over the page: in the window is not enough.
      const [last, button, field] = await Promise.all([answers.last(), act, composer].map(async (el) => (await el.boundingBox())!));
      expect(last.y + last.height).toBeLessThanOrEqual(button.y);
      expect(button.y + button.height).toBeLessThanOrEqual(field.y);
    }
  });
}

test('On one page a decision with two images starts on its first line, and one line brings it back from its button', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  await open(page, personal, true, true, { compare: true });
  const card = page.locator('[data-part=ask-decision]');
  const composer = page.locator('[data-part=composer]');
  const words = card.getByRole('heading', { level: 2 });
  const last = card.locator('[data-part=request-next]');
  await expect(card.locator('img')).toHaveCount(2);
  for (const shown of [words, card.locator('img').first(), card.locator('[data-part=option]').first(), composer])
    await expect(shown).toBeInViewport({ ratio: 1 });
  await expect(recall(page)).toHaveCount(0);
  await last.evaluate((el) => el.scrollIntoView({ block: 'end' }));
  for (const shown of [last, composer]) await expect(shown).toBeInViewport({ ratio: 1 });
  await expect(words).not.toBeInViewport();
  await recall(page).click();
  await expect(words).toBeInViewport({ ratio: 1 });
  await expect(recall(page)).toHaveCount(0);
});

for (const way of ['a click', 'a digit'])
  test(`An answer picked with ${way} brings its question back whole, its button clear of the field`, { tag: '@flow' }, async ({ page }) => {
    const height = 780;
    await page.setViewportSize({ width: 390, height });
    await open(page, undefined, true, true);
    const main = page.getByRole('main');
    const card = page.locator('[data-part=ask-decision]');
    const answers = card.getByRole('radio');
    const foot = page.locator('[data-part=composer]');
    const button = card.getByRole('button', { name: 'Continuer' });
    const box = async (el: Locator) => (await el.boundingBox())!;
    /** Between the button and what is pinned under it. */
    const gap = async () => (await box(foot)).y - (await box(button)).y - (await box(button)).height;
    /** The page scrolls a frame after a pick, and the second time the button is clear before it. */
    const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    await expect(answers).toHaveCount(2);
    await expect(foot.getByRole('textbox')).toBeVisible();
    // The question fits, and its button is under the fade at first.
    await page.setViewportSize({ width: 390, height: height - Math.round(await gap()) + 8 });
    for (const [at, answer] of [[0, 0], [140, 1]]) {
      await main.evaluate((el, at) => { el.scrollTop = at; }, at);
      if (at) await expect(card.getByRole('heading', { level: 2 })).not.toBeInViewport({ ratio: 1 });
      else expect(await gap()).toBeLessThan(24);
      if (way === 'a click') await card.locator('[data-part=option]').nth(answer).click();
      else {
        await answers.first().evaluate((el) => (el as HTMLElement).focus({ preventScroll: true }));
        await page.keyboard.press(String(answer + 1));
      }
      await expect(answers.nth(answer)).toBeChecked();
      await settled();
      await expect.poll(gap).toBeGreaterThanOrEqual(12);
      expect((await box(card)).y).toBeGreaterThanOrEqual((await box(main)).y);
    }
  });

// In a higher window the field is pinned: it never leaves the view.
for (const [entry, width, height] of [['/', 1280, 420], ['a click', 900, 420]] as const) {
  test(`A draft that grows after ${entry} keeps its button and why nothing can be sent in view`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, personal, true, true, { eligible: false });
    await expect(page.getByRole('radio').first()).toBeVisible();
    await expect(page.locator('[data-part=return]')).toBeVisible();
    const input = page.getByRole('textbox', { name: 'Message à Fleet' });
    const button = page.getByRole('button', { name: 'Envoyer', exact: true });
    if (entry === '/') {
      // Its text shows already and its button does not: the focus alone moves nothing.
      await input.evaluate((el) => {
        const main = el.closest('main')!;
        main.scrollTop += el.getBoundingClientRect().bottom - main.getBoundingClientRect().bottom;
      });
      await expect(input).toBeInViewport({ ratio: 1 });
      await expect(button).not.toBeInViewport();
      await page.keyboard.press('/');
    } else await input.click();
    await expect(input).toBeFocused();
    await expect(stopped(page)).toBeInViewport({ ratio: 1 });
    await expect(button).toBeInViewport({ ratio: 1 });
    // Key by key: each one measures the field again, so the page is shorter for a moment.
    for (const line of ['Vérifie les droits d’export.', 'Préviens-moi', 'quand le correctif', 'est prêt.']) {
      if (await input.inputValue()) await page.keyboard.press('Shift+Enter');
      await page.keyboard.type(line);
      await expect(stopped(page)).toBeInViewport({ ratio: 1 });
      await expect(button).toBeInViewport({ ratio: 1 });
    }
  });
}

test('Typing within a line leaves the reader where they scrolled, a new line brings the button back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  await open(page, personal, true, true, { eligible: false });
  await expect(page.getByRole('radio').first()).toBeVisible();
  await expect(page.locator('[data-part=return]')).toBeAttached();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.click();
  await page.keyboard.type('Vérifie les droits');
  await page.keyboard.press('Shift+Enter');
  await page.keyboard.type('Préviens-moi');
  const button = page.getByRole('button', { name: 'Envoyer', exact: true });
  await expect(button).toBeInViewport({ ratio: 1 });
  const main = page.getByRole('main');
  const top = () => main.evaluate((el) => el.scrollTop);
  const bottom = await top();
  await input.hover();
  await page.mouse.wheel(0, -40);
  await expect.poll(top).toBe(bottom - 40);
  await expect(input).toBeInViewport({ ratio: 1 });
  await expect(button).not.toBeInViewport({ ratio: 1 });
  for (const key of ['s', 'Backspace', 'Backspace']) {
    await page.keyboard.press(key);
    expect(await top(), key).toBe(bottom - 40);
  }
  await page.keyboard.press('Shift+Enter');
  await expect(button).toBeInViewport({ ratio: 1 });
});

for (const tall of [420, 900]) test(`A line removed leaves a reader near the end where they are, in a window of ${tall} px`, { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: tall });
  await open(page, personal, true, true, { prepare: (chat) => seedMessages(chat, 9) });
  await expect(page.getByText('Tour 8')).toBeAttached();
  await expect(page.getByRole('radio').first()).toBeAttached();
  await expect(page.locator('[data-part=return]')).toBeAttached();
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.click();
  if (tall === 420) await expect(recall(page)).toBeVisible();
  await page.keyboard.type('Vérifie les droits');
  await page.keyboard.press('Shift+Enter');
  const main = page.getByRole('main');
  const place = await main.evaluate((el) => (el.scrollTop = el.scrollHeight - el.clientHeight - 40));
  await expect(input).toBeInViewport({ ratio: 1 });
  const height = (await input.boundingBox())!.height;
  await page.keyboard.press('Backspace');
  // The field is shorter, so the end of the page comes nearer.
  await expect.poll(async () => (await input.boundingBox())!.height).toBeLessThan(height);
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  expect(await main.evaluate((el) => el.scrollTop)).toBe(place);
});

for (const height of [420, 900])
  test(`A reader who goes up as soon as a line is added stays there, in a window of ${height} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height });
    await open(page, personal, true, true, { prepare: (chat) => seedMessages(chat, 9) });
    await expect(page.getByText('Tour 8')).toBeAttached();
    await expect(page.getByRole('radio').first()).toBeAttached();
    await expect(page.locator('[data-part=return]')).toBeAttached();
    await page.getByRole('textbox', { name: 'Message à Fleet' }).click();
    await page.keyboard.type('Vérifie les droits');
    /** The key has done its work but its frame has not come: the browser tells of the new line after the scroll. */
    const [place, then] = await page.getByRole('main').evaluate(async (main) => {
      document.execCommand('insertText', false, '\n');
      await null;
      const place = (main.scrollTop = main.scrollHeight - main.clientHeight - 40);
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      return [place, main.scrollTop];
    });
    expect(place).toBeGreaterThan(0);
    expect(then).toBe(place);
  });

// As when a lost message is found: a notice above the messages leaves, and the field under them gets shorter.
async function noticeLeaves(page: Page, gap: number, early = false) {
  await page.setViewportSize({ width: 1280, height: 420 });
  await open(page, personal, true, true, { prepare: (chat) => seedMessages(chat, 1) });
  const message = page.locator('[data-part=message]');
  await expect(message).toContainText('Tour 0');
  await expect(page.getByRole('radio').first()).toBeAttached();
  await expect(page.locator('[data-part=return]')).toBeAttached();
  await page.addStyleTag({
    content: 'main[data-notice] [data-part=transcript] { margin-top: 60px } main[data-high] [data-part=composer] { padding-bottom: 96px }',
  });
  const main = page.getByRole('main');
  const settled = () => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  const read = async () => {
    await main.evaluate((el, gap) => { el.scrollTop = el.scrollHeight - el.clientHeight - gap; }, gap);
    await settled();
  };
  await main.evaluate((el, early) => {
    el.toggleAttribute('data-high', true);
    el.toggleAttribute('data-notice', !early);
  }, early);
  await read();
  // On the way, a line says what waits.
  await expect(recall(page)).toBeVisible();
  await read();
  const { y } = (await message.boundingBox())!;
  await main.evaluate(async (el) => {
    const workspace = el.querySelector('[data-part=workspace]')!;
    if (!el.hasAttribute('data-notice')) {
      el.toggleAttribute('data-notice', true);
      // A new node tells the page at once, before the browser tells any scroll.
      workspace.append('');
      await null;
    }
    el.removeAttribute('data-notice');
    el.removeAttribute('data-high');
    workspace.append('');
  });
  await settled();
  return Math.abs((await message.boundingBox())!.y - y);
}

for (const when of ['after a scroll', 'as soon as it came'])
  test(`A notice that leaves ${when}, with a shorter field, keeps the messages in place`, { tag: '@flow' }, async ({ page }) => {
    // The new end is above the reader and above the message, by less than the height of the notice.
    expect(await noticeLeaves(page, 90, when === 'as soon as it came')).toBeLessThan(1);
  });

test('A notice that leaves, with a shorter field, keeps a reader further up in place too', { tag: '@flow' }, async ({ page }) => {
  expect(await noticeLeaves(page, 120)).toBeLessThan(1);
});

// Only a window too low to pin the field lets it leave the view.
for (const [way, height] of [
  ['by scrolling up', 900],
  ['by scrolling up in a low window', 420],
  ['but for its edge', 420],
  ['for the decision', 900],
] as const) {
  test(`A lost message found again does not move a reader who left the field ${way}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height });
    await page.clock.install();
    const rig = await open(page, personal, true, true);
    await expect(page.getByRole('radio').first()).toBeVisible();
    await expect(page.locator('[data-part=return]')).toBeAttached();
    const input = page.getByRole('textbox', { name: 'Message à Fleet' });
    await input.fill('Classe le dossier.\nPréviens-moi.');
    rig.chat.state.failAck = true;
    const held = rig.holdRequest('operation');
    await input.press('Enter');
    await expect(page.getByText('Envoi à vérifier')).toBeAttached();
    await expect(page.locator('[data-part=message]')).toContainText('Classe le dossier.');
    const main = page.getByRole('main');
    await main.evaluate((el) => { el.scrollTop = 0; });
    if (way === 'for the decision') {
      await page.getByRole('radio').first().focus();
      await expect(input).not.toBeFocused();
      await expect(input).toBeInViewport({ ratio: 1 });
    } else {
      await expect(input).toBeFocused();
      if (height < 480) await expect(input).not.toBeInViewport();
      else await expect(input).toBeInViewport({ ratio: 1 });
    }
    if (way === 'but for its edge') {
      // The top of the field shows at the bottom of the view, on 10 px. On the way, the line above it says what waits.
      const show = () => main.evaluate((el) => {
        el.scrollTop += el.querySelector('[data-part=composer] textarea')!.getBoundingClientRect().top - el.getBoundingClientRect().bottom + 10;
      });
      await show();
      await expect(page.locator('[data-part=line]')).not.toBeEmpty();
      await show();
      await expect(input).toBeInViewport();
      await expect(input).not.toBeInViewport({ ratio: 0.5 });
    }
    /** The field and its line are smaller once the message is found: what is read keeps its place in the window. */
    const read = height < 480 ? headline(page) : page.locator('[data-part=return]');
    const place = (await read.boundingBox())!.y;
    held.release('timeout');
    await page.clock.fastForward(5100);
    await expect(input).toHaveValue('');
    expect((await read.boundingBox())!.y).toBeCloseTo(place, 0);
  });
}

const kept = ['Classe le dossier.', 'Préviens-moi', 'quand c’est fait,', 'puis reprends l’export.'].join('\n');

test('A kept draft of several lines does not move the page when Fleet opens', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  await open(page, personal, true, true);
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill(kept);
  await page.reload();
  await expect(input).toHaveValue(kept);
  await expect(input).not.toBeInViewport();
  expect(await page.getByRole('main').evaluate((el) => el.scrollTop)).toBe(0);
});

test('A longer draft from another window does not move a reader who left the field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 420 });
  await page.clock.install();
  const rig = await open(page, personal, true, true);
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await input.fill('Classe le dossier.');
  rig.chat.state.failAck = true;
  const held = rig.holdRequest('operation');
  await input.press('Enter');
  await expect(page.getByText('Envoi à vérifier')).toBeAttached();
  const main = page.getByRole('main');
  await main.evaluate((el) => { el.scrollTop = 0; });
  await page.evaluate((text) => {
    const key = Object.keys(localStorage).find((name) => name.endsWith(':draft'))!;
    localStorage.setItem(key, text);
  }, kept);
  held.release('timeout');
  await page.clock.fastForward(5100);
  await expect(input).toHaveValue(kept);
  expect(await main.evaluate((el) => el.scrollTop)).toBe(0);
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`Keyboard focus stays visible in the PR and review lists, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await open(page, personal, true, true);
    for (const view of ['Mes PR', 'Reviews'] as const) {
      await visit(page, view);
      await page.keyboard.press('j');
      const row = page.locator('aside [data-item]:focus-visible');
      await expect(row).toBeVisible({ timeout: 2000 });
      expect(await focusMark(page, row)).toMatchObject({ ring: { width: 2 }, asked: { width: 2, ink: true } });
    }
  });
}

test('Search keeps one scroll area and one search row at large text sizes', { tag: '@flow' }, async ({ page }) => {
  await open(page, personal, true, true);
  await page.keyboard.press('Control+k');
  const dialog = page.getByRole('dialog', { name: 'Rechercher' });
  const input = dialog.getByRole('searchbox');
  await expect(input).toBeFocused();
  for (const [width, height, size] of [[1280, 820, 16], [360, 640, 32], [900, 320, 24]]) {
    await page.setViewportSize({ width, height });
    await page.evaluate((px) => { document.documentElement.style.fontSize = px + 'px'; }, size);
    const scrollers = await dialog.evaluate((d) => [d, ...d.querySelectorAll('*')].filter(
      (el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1,
    ).length);
    expect.soft(scrollers).toBe(1);
    const dismiss = await dialog.getByRole('button', { name: 'Fermer' }).boundingBox();
    const search = await input.boundingBox();
    expect.soft(Math.abs(dismiss!.y + dismiss!.height / 2 - search!.y - search!.height / 2)).toBeLessThan(2);
  }
  await page.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
});

test('A decision put first from the list leaves navigation shortcuts to Fleet', { tag: '@flow' }, async ({ page }) => {
  await open(page, personal, true, true);
  await lastToCome(page);
  await page.keyboard.press('Enter');
  await expect(waits(page)).toHaveCount(0);
  await expect(headline(page)).toBeFocused();
  const question = page.locator('[data-part=readonly-decision]');
  await expect(question).toContainText('Autoriser une synchronisation manuelle');
  await page.keyboard.press('p');
  await expect(page.locator('nav [aria-current]')).toHaveAccessibleName('Mes PR');
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(question).toContainText('Autoriser une synchronisation manuelle');
});

test('Keyboard focus draws one ring, around the whole message', { tag: '@flow' }, async ({ page }) => {
  await open(page, personal, true, true);
  const form = page.locator('[data-part=composer] form');
  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  await page.getByRole('main').focus();
  const [ring, ink] = await page.evaluate(() => {
    const probe = document.body.appendChild(document.createElement('i'));
    probe.style.color = 'var(--ring)';
    const { color } = getComputedStyle(probe);
    probe.remove();
    return [color, getComputedStyle(document.body).color];
  });
  for (const part of [form, input]) await expect(part).toHaveCSS('outline-style', 'none');
  await input.focus();
  await expect(form).toHaveCSS('outline', `2px solid ${ring}`);
  await expect(input).toHaveCSS('outline-style', 'none');
  // With more contrast asked, the same one in ink.
  expect(ring).not.toBe(ink);
  await page.emulateMedia({ contrast: 'more' });
  await expect(form).toHaveCSS('outline', `2px solid ${ink}`);
  await expect(input).toHaveCSS('outline-style', 'none');
});
