import { expect, test, type Page } from '@playwright/test';
import type { Attempt, Reading } from '../src/desktop';
import { goBack, pocket, small } from './phone';
import { open, poll, seedMessages, visit } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
const sha = (c: string) => c.repeat(40);
const reviewSheet = (page: Page) => page.getByRole('region', { name: 'Détail de la review' });

function colleaguePage(head: string, { files }: { files?: boolean } = {}) {
  return {
    version: 1,
    state: 'ok',
    at: new Date(now - 2 * 60_000).toISOString(),
    head,
    base: sha('c'),
    ...(files
      ? {
          files: [
            {
              path: 'exemples/connexion.md',
              status: 'modified',
              partial: false,
              patch: '@@ -4,3 +4,3 @@\n ```ts\n-const client = connect(\'demo\');\n+const client = await connect({ name: \'demo\' });\n ```',
            },
            {
              path: 'exemples/envoi.md',
              status: 'modified',
              partial: false,
              patch: '@@ -1,2 +1,2 @@\n-send(msg);\n+await send(msg);',
            },
          ],
        }
      : {
          detail: {
            author: 'lea',
            branch: 'docs/exemples',
            baseBranch: 'main',
            changed: 2,
            body: 'Les exemples de la page d’accueil ne marchent plus.',
            checks: {
              partial: false,
              summary: 'SUCCESS',
              items: [
                { name: 'build', status: 'SUCCESS', url: 'https://github.com/atelier/docs/runs/1' },
                { name: 'tests', status: 'SUCCESS', url: 'https://github.com/atelier/docs/runs/2' },
              ],
            },
            comments: {
              partial: false,
              items: [
                {
                  author: 'tom',
                  at: new Date(now - 5 * 60_000).toISOString(),
                  text: 'Bien vu pour le await dans la doc.',
                  url: 'https://github.com/atelier/docs/pull/17#issuecomment-1',
                },
              ],
            },
            threads: [
              {
                path: 'exemples/connexion.md',
                line: 5,
                resolved: false,
                outdated: false,
                discussion: {
                  partial: false,
                  items: [
                    {
                      author: 'lea',
                      at: new Date(now - 10 * 60_000).toISOString(),
                      text: 'Tu peux vérifier la nouvelle signature ?',
                      url: 'https://github.com/atelier/docs/pull/17#discussion_r1',
                    },
                  ],
                },
              },
            ],
            partial: false,
          },
        }),
  };
}

function setupReview(
  board: Reading,
  {
    head = sha('a'),
    personalDetail = true,
    stale = false,
    extraRequests = [],
    attempts,
    alsoInMerge = false,
  }: {
    head?: string | null;
    personalDetail?: boolean;
    stale?: boolean;
    extraRequests?: { repo: string; number: number; title?: string; author?: string }[];
    attempts?: Partial<Attempt>[];
    alsoInMerge?: boolean;
  } = {},
) {
  board.desktop.personalDetail = personalDetail;
  board.desktop.proofs = true;
  board.desktop.reviewRequest = true;
  board.needsYou.questions.items = [];
  board.prs!.requests = [
    { repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' },
    ...extraRequests,
  ];
  board.desktop.watch = head
    ? [{ repo: 'atelier/docs', number: 17, sha: head, seenSha: head, seenAt: new Date(now - 3 * 60_000).toISOString(), updatedAt: null, state: 'done' }]
    : [];
  const base = board.desktop.history.items[0];
  board.desktop.history.items = attempts
    ? attempts.map((a, i) => ({ ...base, id: 'att-' + i, repo: 'atelier/docs', number: 17, head: head ?? sha('a'), at: new Date(now - (i + 1) * 60_000).toISOString(), ...a }))
    : head
      ? [{ ...base, id: 'att-1', repo: 'atelier/docs', number: 17, head, at: new Date(now - 3 * 60_000).toISOString(), state: 'resolved', verdict: 'commented', approved: false, posted: true, delivery: 'done', note: 'Deux exemples vérifiés.' }]
      : [];
  if (alsoInMerge) {
    board.prs!.groups = [
      {
        key: 'merge',
        items: [{ repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', fact: 'Ready to merge', head: head ?? sha('a'), updatedAt: new Date(now).toISOString(), forYou: true }],
      },
    ];
  }
  if (stale) {
    board.sources = [{ name: 'github', stale: true, readAt: new Date(now - 10 * 60_000).toISOString() }];
  }
}

test('Colleague PR opens on the shared work sheet with files, checks, comments, L read-tracking, and never Fusionner', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  const rig = await open(
    page,
    (board) => setupReview(board, { head, alsoInMerge: true }),
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) =>
          q.personal && q.personal.repo === 'atelier/docs' && q.personal.number === 17
            ? (colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>)
            : handle(q);
      },
    },
  );
  void rig;
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');
  await expect(list).toBeVisible();
  await list.getByRole('button', { name: /Corriger les exemples/ }).click();

  const sheet = reviewSheet(page);
  await expect(sheet).toBeVisible();
  await expect(list).toBeHidden();
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Corriger les exemples');
  await expect(sheet.locator('[data-step=ask]')).toContainText('lea');
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/envoi.md');
  await expect(sheet.locator('[data-step=checking]')).toContainText('build');
  await expect(sheet.locator('[data-step=reviewing]')).toContainText('Bien vu pour le await');
  await expect(sheet.locator('[data-step=reviewing]')).toContainText('Deux exemples vérifiés.');
  await expect(sheet.locator('[data-step=description]')).toContainText('Les exemples de la page d’accueil ne marchent plus.');

  // File-by-file reading with L works, and no line-correction '+' button is offered.
  await expect(sheet.locator('[data-to=building]')).toContainText('2 à lire');
  await expect(sheet.locator('[data-part=line-add]')).toHaveCount(0);
  await sheet.locator('[data-step=building] summary').first().focus();
  await page.keyboard.press('l');
  await expect(sheet.locator('[data-to=building]')).toContainText('1 à lire');

  // Never Fusionner, never owner-only actions, primary action opens GitHub to review.
  await expect(sheet.getByRole('button', { name: /Fusionner/i })).toHaveCount(0);
  await expect(sheet.getByRole('link', { name: /Fusionner/i })).toHaveCount(0);
  await expect(sheet.locator('[data-to=ready]')).toContainText('Ta relecture');
  await expect(sheet.locator('[data-to=ready]')).not.toContainText('Fusion');
  await expect(sheet.getByRole('button', { name: /Demander une relecture/i })).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: /Confier à Fleet/i })).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: /Voir le résultat/i })).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: /Chercher une démo/i })).toHaveCount(0);
  const reviewBtn = sheet.locator('[data-part=act]').getByRole('link', { name: /Relire #17/ });
  await expect(reviewBtn).toBeVisible();

  // Clicking « En parler à Fleet » hands the review canonical reference to the Chief.
  await sheet.locator('[data-part=act]').getByRole('button', { name: /En parler à Fleet|Préparer un brouillon/ }).click();
  await expect(page.getByText('À propos de la PR atelier/docs #17')).toBeVisible();
});

test('Colleague PR degrades calmly to GitHub files link when personal RPC returns unavailable or head is unknown', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await open(
    page,
    (board) =>
      setupReview(board, {
        head: sha('a'),
        personalDetail: true,
        extraRequests: [{ repo: 'atelier/vide', number: 22, title: 'Sans révision connue', author: 'nora' }],
      }),
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => (q.personal ? ({ version: 1, state: 'unavailable' } as ReturnType<typeof handle>) : handle(q));
      },
    },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet).toBeVisible();
  await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 17 sur GitHub/ })).toBeVisible();
  await expect(sheet.getByText(/La lecture de cette PR a échoué|Lecture GitHub incomplète/)).toHaveCount(0);
  await expect(sheet.locator('[data-part=act]').getByRole('link', { name: /Relire #17/ })).toBeVisible();

  await sheet.locator('[data-part=up]').click();
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Sans révision connue/ }).click();
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Sans révision connue');
  await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 22 sur GitHub/ })).toBeVisible();
  await expect(sheet.locator('[data-step=ask]')).toContainText('nora');
});

test('Opening a colleague PR from Aujourd’hui, À ton retour, and Reviews returns to each origin with scroll and focus', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  await open(
    page,
    (board) =>
      setupReview(board, {
        head: sha('a'),
        personalDetail: false,
        extraRequests: Array.from({ length: 14 }, (_, i) => ({
          repo: 'atelier/docs',
          number: 30 + i,
          title: `Relire le guide ${i + 1}`,
          author: 'lea',
        })),
      }),
    true,
    false,
    { now, today: true },
  );

  // 1. From scrolled Aujourd’hui -> Escape returns to Aujourd’hui with scroll and focus on the row.
  const day = page.locator('[data-part=day]');
  await day.getByRole('button', { name: /\d+ autres/ }).first().click();
  const dayRow = day.getByRole('button', { name: /Relire le guide 12\b/ });
  await dayRow.scrollIntoViewIfNeeded();
  const dayScroll = await day.evaluate((el) => el.scrollTop);
  expect(dayScroll).toBeGreaterThan(100);
  await dayRow.click();
  await expect(reviewSheet(page)).toBeVisible();
  await expect(reviewSheet(page).locator('[data-part=up]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(day).toBeVisible();
  await expect(dayRow).toBeFocused();
  await expect.poll(async () => Math.abs((await day.evaluate((el) => el.scrollTop)) - dayScroll)).toBeLessThanOrEqual(2);

  // 2. From scrolled À ton retour -> Escape returns to À ton retour with scroll and focus on the row.
  await day.getByRole('button', { name: 'À ton retour' }).click();
  const backPage = page.locator('[data-part=back]');
  await expect(backPage).toBeVisible();
  await backPage.getByRole('button', { name: /\d+ autres/ }).first().click();
  const backRow = backPage.getByRole('button', { name: /Relire le guide 12\b/ });
  await backRow.scrollIntoViewIfNeeded();
  const backScroll = await backPage.evaluate((el) => el.scrollTop);
  expect(backScroll).toBeGreaterThan(100);
  await backRow.click();
  await expect(reviewSheet(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(backPage).toBeVisible();
  await expect(backRow).toBeFocused();
  await expect.poll(async () => Math.abs((await backPage.evaluate((el) => el.scrollTop)) - backScroll)).toBeLessThanOrEqual(2);

  // 3. From Reviews (scrolled list) -> Escape returns to Reviews with scroll & row focus.
  await visit(page, 'Reviews');
  const main = page.getByRole('main');
  const list = page.locator('[data-part=reviews-desk]');
  const targetRow = list.getByRole('button', { name: /Relire le guide 12\b/ });
  await targetRow.scrollIntoViewIfNeeded();
  const scrollBefore = await main.evaluate((el) => el.scrollTop);
  expect(scrollBefore).toBeGreaterThan(100);
  await targetRow.click();
  await expect(reviewSheet(page)).toBeVisible();
  await expect(reviewSheet(page).locator('[data-part=up]')).toContainText('Reviews');
  await page.keyboard.press('Escape');
  await expect(list).toBeVisible();
  await expect(targetRow).toBeFocused();
  await expect.poll(() => main.evaluate((el) => el.scrollTop)).toBe(scrollBefore);
});

test('Stale GitHub reading dates the colleague PR sheet head and foot', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await open(page, (board) => setupReview(board, { head: sha('a'), personalDetail: false, stale: true }), true, false, { now, today: true });
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.locator('.order-head')).toContainText(/état de \d{2}:\d{2}/);
  await expect(sheet.locator('[data-part=act]')).toContainText(/À relire, d’après l’état de \d{2}:\d{2}/);
});

test('Removed colleague PR while open on the sheet shows missing status and Escape leads back to Reviews', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  let present = true;
  await open(
    page,
    (board) => {
      setupReview(board, { head: sha('a'), personalDetail: false });
      if (!present) {
        board.prs!.requests = [];
        board.desktop.watch = [];
        board.desktop.history.items = [];
      }
    },
    true,
    false,
    { now, today: true },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(reviewSheet(page)).toBeVisible();
  present = false;
  await poll(page);
  await expect(page.locator('[data-part=missing-pull]')).toContainText('atelier/docs #17 est absente du dernier relevé');
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=reviews-desk]')).toBeVisible();
});

for (const [label, width, height] of [
  ['1440×900', 1440, 900],
  ['1024×768', 1024, 768],
  ['390×844', 390, 844],
  ['844×390', 844, 390],
] as const) {
  test(`Colleague PR sheet fits without overflow or stray column border at ${label}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const head = sha('a');
    await open(
      page,
      (board) => setupReview(board, { head, personalDetail: true }),
      true,
      false,
      {
        now,
        today: true,
        prepare: (chat) => {
          const handle = chat.handle;
          chat.handle = (q) =>
            q.personal ? (colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>) : handle(q);
        },
      },
    );
    await visit(page, 'Reviews');
    await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
    const sheet = reviewSheet(page);
    await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
    const metrics = await sheet.evaluate((el) => {
      const main = el.querySelector<HTMLElement>('.lone-main');
      const margin = el.querySelector<HTMLElement>('.order-margin');
      const sheetRect = el.getBoundingClientRect();
      return {
        overflow: el.scrollWidth - el.clientWidth,
        docOverflow: document.documentElement.scrollWidth - innerWidth,
        mainBorderLeft: main ? getComputedStyle(main).borderLeftWidth : '0px',
        sheetRight: Math.round(sheetRect.right),
        marginVisible: margin ? getComputedStyle(margin).display !== 'contents' : false,
        marginRight: margin ? Math.round(margin.getBoundingClientRect().right) : 0,
        clientRight: Math.round(sheetRect.left + el.clientWidth),
      };
    });
    expect(metrics.overflow).toBe(0);
    expect(metrics.docOverflow).toBe(0);
    expect(metrics.mainBorderLeft).toBe('0px');
    expect(metrics.sheetRight).toBe(width);
    if (metrics.marginVisible) expect(Math.abs(metrics.clientRight - metrics.marginRight)).toBeLessThanOrEqual(1);
  });
}

test.describe('Phone back navigation for colleague PR', () => {
  test.use({ ...small, timezoneId: 'Europe/Paris' });

  test('Phone Back returns to Reviews, Aujourd’hui, À ton retour, and Échange', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await open(
      page,
      (board) => setupReview(board, { head: sha('a'), personalDetail: false }),
      true,
      false,
      { now, today: true, prepare: (chat) => seedMessages(chat, 6) },
    );

    // From Aujourd’hui
    const day = page.locator('[data-part=day]');
    await day.getByRole('button', { name: /Corriger les exemples/ }).tap();
    await expect(reviewSheet(page)).toBeVisible();
    await goBack(page);
    await expect(day).toBeVisible();

    // From À ton retour
    await day.getByRole('button', { name: 'À ton retour' }).tap();
    const backPage = page.locator('[data-part=back]');
    await expect(backPage).toBeVisible();
    await backPage.getByRole('button', { name: /Corriger les exemples/ }).tap();
    await expect(reviewSheet(page)).toBeVisible();
    await goBack(page);
    await expect(backPage).toBeVisible();
    await goBack(page);
    await expect(day).toBeVisible();

    // From Reviews
    await visit(page, 'Reviews');
    const list = page.locator('[data-part=reviews-desk]');
    await list.getByRole('button', { name: /Corriger les exemples/ }).tap();
    await expect(reviewSheet(page)).toBeVisible();
    await goBack(page);
    await expect(list).toBeVisible();

    // From phone Échange (opened via search) -> Back returns to Échange
    await goBack(page);
    await expect(day).toBeVisible();
    await page.locator('[data-part=open-exchange]').tap();
    await expect(page.locator('[data-part=workspace][data-exchange]')).toBeVisible();
    await page.keyboard.press('Control+k');
    const search = page.getByRole('searchbox', { name: 'Rechercher une destination' });
    await search.fill('Corriger les exemples');
    await page.keyboard.press('Enter');
    await expect(reviewSheet(page)).toBeVisible();
    await goBack(page);
    await expect(page.locator('[data-part=workspace][data-exchange]')).toBeVisible();
  });
});

test('Sticky Steps buttons jump cleanly with page.mouse and a slow reply from another PR never leaks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  const head1 = sha('a');
  const head2 = sha('b');
  let releaseFirst!: () => void;
  const firstPending = new Promise<void>((resolve) => {
    releaseFirst = resolve;
  });
  await open(
    page,
    (board) => {
      setupReview(board, {
        head: head1,
        personalDetail: true,
        extraRequests: [{ repo: 'atelier/docs', number: 18, title: 'Traduire la page', author: 'tom' }],
      });
      board.desktop.watch.push({
        repo: 'atelier/docs',
        number: 18,
        sha: head2,
        seenSha: head2,
        seenAt: new Date(now - 2 * 60_000).toISOString(),
        updatedAt: null,
        state: 'done',
      });
    },
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (q.personal && q.personal.number === 17) {
            return firstPending.then(() => colleaguePage(q.personal!.head, { files: !!q.personal!.files })) as unknown as ReturnType<typeof handle>;
          }
          if (q.personal && q.personal.number === 18) {
            const p = colleaguePage(q.personal.head, { files: !!q.personal.files });
            if ('detail' in p && p.detail) p.detail.body = 'Description de la PR 18 uniquement.';
            return p as ReturnType<typeof handle>;
          }
          return handle(q);
        };
      },
    },
  );
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');
  await list.getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(reviewSheet(page).getByRole('heading', { level: 1 })).toHaveText('Corriger les exemples');
  await page.keyboard.press('Escape');
  await list.getByRole('button', { name: /Traduire la page/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Traduire la page');
  await expect(sheet.locator('[data-step=description]')).toContainText('Description de la PR 18 uniquement.');

  // Release PR #17's slow reply while viewing PR #18: PR #18 must keep its own description and never leak #17's.
  releaseFirst();
  await expect(sheet.locator('[data-step=description]')).toContainText('Description de la PR 18 uniquement.');
  await expect(sheet.locator('[data-step=description]')).not.toContainText('page d’accueil');

  // Press sticky Steps button with page.mouse (WebKit-safe, no Playwright auto-scroll before click).
  const stepBox = (await sheet.locator('[data-to=reviewing]').boundingBox())!;
  await page.mouse.click(stepBox.x + stepBox.width / 2, stepBox.y + stepBox.height / 2);
  await expect(sheet.locator('[data-to=reviewing]')).toHaveAttribute('aria-current', 'true');
  await expect(sheet.locator('[data-step=reviewing] h2')).toBeFocused();
});
