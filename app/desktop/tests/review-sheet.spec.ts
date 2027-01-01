import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { Attempt } from '../src/desktop';
import { goBack, pocket, small } from './phone';
import { open, poll, seedMessages, visit } from './rig';
import { read as readOrder, ready as readyOrder, sheet as orderSheet } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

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
  await expect(sheet.locator('.order-head')).toContainText('Auteur de la PR : lea');
  await expect(sheet.locator('[data-step=ask]')).toContainText('Une relecture t’est demandée.');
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
  await expect(sheet.locator('.order-head')).toContainText('Auteur de la PR : nora');
  await expect(sheet.locator('[data-step=ask]')).toContainText('Une relecture t’est demandée.');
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

  test('Predictive back gesture from a colleague PR sheet opened from Aujourd’hui shows Aujourd’hui behind it', { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' });
    const head = sha('a');
    await pocket(page);
    await open(
      page,
      (board) => {
        setupReview(board, { head, personalDetail: false });
      },
      true,
      false,
      { now, today: true },
    );

    const day = page.locator('[data-part=day]');
    await expect(day).toBeVisible();
    await day.locator('[data-work]').filter({ hasText: 'Corriger les exemples' }).getByRole('button').first().tap();
    await expect(reviewSheet(page)).toBeVisible();

    await page.evaluate(() => {
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'start', progress: 0, edge: 1, y: 300 } }));
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'progress', progress: 0.5, edge: 1, y: 300 } }));
    });
    const mid = await page.evaluate(() => {
      const front = document.querySelector<HTMLElement>('[data-layer=front]');
      const under = document.querySelector<HTMLElement>('[data-layer=under]');
      return {
        frontId: front?.id ?? null,
        underId: under?.id ?? null,
        underHasDay: !!under?.querySelector('[data-part=day][data-peek-shown]'),
        underHeight: under ? Math.round(under.getBoundingClientRect().height) : 0,
      };
    });
    expect(mid.frontId).toBe('main-pane');
    expect(mid.underId).toBe('day-pane');
    expect(mid.underHasDay).toBe(true);
    expect(mid.underHeight).toBeGreaterThan(300);

    await page.evaluate(async () => {
      await new Promise((told) => setTimeout(told, 250));
      window.dispatchEvent(new CustomEvent('fleet:back', { detail: { phase: 'commit' } }));
      const moved = new Promise((heard) => addEventListener('popstate', heard, { once: true }));
      history.back();
      await moved;
    });
    await expect(day).toBeVisible();
    await expect(page.locator('[data-back-shade]')).toHaveCount(0);
  });
});

test('Sticky Steps buttons jump cleanly with page.mouse and a slow reply from another PR never leaks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  const head1 = sha('a');
  const head2 = sha('b');
  let asked = 0;
  let given = 0;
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
            asked++;
            return firstPending.then(() => { given++; return colleaguePage(q.personal!.head, { files: !!q.personal!.files }); }) as unknown as ReturnType<typeof handle>;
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
  expect(asked).toBeGreaterThan(0);
  releaseFirst();
  await expect.poll(() => given).toBe(asked);
  await poll(page);
  await expect(sheet.locator('[data-step=description]')).toContainText('Description de la PR 18 uniquement.');
  await expect(sheet.locator('[data-step=description]')).not.toContainText('page d’accueil');

  // Press sticky Steps button with page.mouse (WebKit-safe, no Playwright auto-scroll before click).
  const stepBox = (await sheet.locator('[data-to=reviewing]').boundingBox())!;
  await page.mouse.click(stepBox.x + stepBox.width / 2, stepBox.y + stepBox.height / 2);
  await expect(sheet.locator('[data-to=reviewing]')).toHaveAttribute('aria-current', 'true');
  await expect(sheet.locator('[data-step=reviewing] h2')).toBeFocused();
});

test('Point 1 · colleague PR sheet gives margin no agent, field, correction, or send key on desk and phone, while keeping Mes PR corrections untouched', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  let attachAgent = false;
  const sent: unknown[] = [];
  await open(
    page,
    (board) => {
      setupReview(board, { head, alsoInMerge: true });
      board.desktop.agentSend = true;
      board.desktop.agentDialogue = true;
      if (attachAgent) {
        Object.assign(board.desktop.missions[0].members[0], {
          state: 'working',
          stage: 'active',
          pane: { agent: 'codex', state: 'waiting', harness: 'codex' },
          generation: 'g1',
          privateRoot: '/tmp/agent-root',
          pr: { number: 17, url: 'https://github.com/atelier/docs/pull/17', state: 'OPEN' },
        });
      }
    },
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (q.personal) return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
          if ('agent-message' in q || ('message' in q && q.message)) sent.push(q);
          return handle(q);
        };
      },
    },
  );

  // First attach the agent and write a line correction from the owner PR sheet on the same PR #17.
  attachAgent = true;
  await poll(page);
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Corriger les exemples Ta PR');
  await search.getByRole('option', { name: /Corriger les exemples/ }).first().click();
  const ownSheet = page.getByRole('region', { name: 'Détail GitHub' });
  await expect(ownSheet).toContainText('exemples/connexion.md');
  await ownSheet.locator('[data-line]').filter({ hasText: "connect({ name: 'demo' })" }).first().click();
  await ownSheet.locator('[data-remark] textarea').first().fill('Renomme cette variable');
  await expect(ownSheet.locator('[data-part=send-back]')).toBeVisible();

  // Open the same PR from Reviews: margin must get no agent dialogue, no field, no correction, no Échange, no send key,
  // and must name the agent holding the PR instead of falsely saying « Personne n’est dessus ».
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet).toContainText('exemples/connexion.md');
  await expect(sheet.locator('aside')).toContainText('Codex');
  await expect(sheet.locator('aside')).not.toContainText('Personne n’est dessus');
  await expect(sheet.locator('textarea')).toHaveCount(0);
  await expect(sheet.locator('[data-part=send-back]')).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: 'Échange', exact: true })).toHaveCount(0);
  await expect(sheet).not.toContainText(/Message direct|Renvoyer \d+ correction/);

  // Keyboard shortcuts on the review sheet never send to the agent.
  await sheet.getByRole('heading', { level: 1 }).focus();
  await page.keyboard.press('c');
  await expect(sheet.locator('textarea')).toHaveCount(0);

  // Same guarantee on phone viewport (390x844), even after a live poll with the agent attached.
  await page.setViewportSize({ width: 390, height: 844 });
  await poll(page);
  await expect(sheet.locator('textarea')).toHaveCount(0);
  await expect(sheet.locator('[data-part=send-back]')).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: 'Échange', exact: true })).toHaveCount(0);
  expect(sent).toEqual([]);

  // Returning to the owner PR sheet still holds the kept correction untouched, and sending it proves our interceptor catches agent-message.
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.keyboard.press('Control+k');
  await search.getByRole('searchbox').fill('Corriger les exemples Ta PR');
  await search.getByRole('option', { name: /Corriger les exemples/ }).first().click();
  const sendBack = ownSheet.locator('[data-part=send-back]');
  await expect(sendBack).toBeVisible();
  await sendBack.click();
  await expect.poll(() => sent.length).toBeGreaterThan(0);
  expect(sent.some((q) => typeof q === 'object' && q !== null && 'agent-message' in q)).toBe(true);
});

test('Point 2 · unavailable requests keep tab word and warning tip, preserve 10:40 hour over 11:00 readAt, and never resurrect removed requests', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  const read1040 = '2026-12-15T09:40:00Z';
  const read1100 = '2026-12-15T10:00:00Z';
  let requestsMode: 'present' | 'null' | 'empty' = 'present';
  let readAt = read1040;
  await open(
    page,
    (board) => {
      setupReview(board, { head, personalDetail: false });
      board.at = readAt;
      board.prs!.readAt = readAt;
      if (requestsMode === 'null') board.prs!.requests = null;
      else if (requestsMode === 'empty') board.prs!.requests = [];
    },
    true,
    false,
    { now: Date.parse(read1100), today: true },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Corriger les exemples');

  // requests becomes null at 11:00 after a 10:40 reading:
  // sheet keeps 10:40 (not 11:00), tab keeps « À relire » (not Suivie/Introuvable/Relue) with warning tip.
  requestsMode = 'null';
  readAt = read1100;
  await poll(page);
  await expect(sheet.getByRole('heading', { level: 1 })).toHaveText('Corriger les exemples');
  await expect(sheet).toContainText('Demandes GitHub indisponibles');
  await expect(sheet).toContainText('état de 10:40');
  await expect(sheet).not.toContainText('état de 11:00');
  await expect(sheet).toContainText('Auteur de la PR : lea');
  await expect(sheet).not.toContainText(/\bRelue\b/);
  await expect(sheet).not.toContainText('Aucune alerte dans ce relevé');
  const activeTab = page.locator('nav [aria-current=page]');
  await expect(activeTab).toContainText('À relire');
  await expect(activeTab).not.toContainText(/\b(Relue|Suivie|Introuvable)\b/);
  await expect(activeTab).toHaveAttribute('title', /demandes de review n’ont pas pu être lues/i);

  // Complete reading with empty requests: now Relue is truthful.
  requestsMode = 'empty';
  await poll(page);
  await expect(sheet).toContainText('Relue');
  await expect(sheet).not.toContainText('Demandes GitHub indisponibles');
  await expect(activeTab).toContainText('Relue');
});

test('Point D1 & A · requests-only review keeps tab word on null, and once removed by a complete reading never comes back on a later null', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const read1040 = '2026-12-15T09:40:00Z';
  const read1100 = '2026-12-15T10:00:00Z';
  let requestsMode: 'present' | 'null' | 'empty' = 'present';
  let readAt = read1040;
  await open(
    page,
    (board) => {
      board.desktop.personalDetail = false;
      board.needsYou.questions.items = [];
      board.desktop.watch = [];
      board.desktop.history.items = [];
      board.desktop.history.total = 0;
      board.at = readAt;
      board.prs!.readAt = readAt;
      board.prs!.requests =
        requestsMode === 'present'
          ? [{ repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' }]
          : requestsMode === 'empty'
            ? []
            : null;
    },
    true,
    false,
    { now: Date.parse(read1100), today: true },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  const activeTab = page.locator('nav [aria-current=page]');
  await expect(sheet).toContainText('Une relecture t’est demandée.');
  await expect(activeTab).toContainText('À relire');

  // First null after present: requests-only tab keeps « À relire » (not Introuvable) and sheet says 10:40.
  requestsMode = 'null';
  readAt = read1100;
  await poll(page);
  await expect(activeTab).toContainText('À relire');
  await expect(activeTab).not.toContainText('Introuvable');
  await expect(activeTab).toHaveAttribute('title', /demandes de review n’ont pas pu être lues/i);
  await expect(sheet).toContainText('état de 10:40');

  // Complete reading removes the request -> missing notice shown, sheet is hidden.
  requestsMode = 'empty';
  await poll(page);
  await expect(page.locator('[data-part=missing-pull]')).toBeVisible();
  await expect(page.getByText('Une relecture t’est demandée.')).not.toBeVisible();

  // Later null reading MUST NOT resurrect « Une relecture t’est demandée ».
  requestsMode = 'null';
  await poll(page);
  await expect(page.locator('[data-part=missing-pull]')).toBeVisible();
  await expect(page.getByText('Une relecture t’est demandée.')).not.toBeVisible();
});

test('A review tab that comes back before GitHub gave any request does not claim that the request is gone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  let given = true;
  await open(
    page,
    (board) => {
      board.desktop.watch = [];
      board.desktop.history.items = [];
      board.desktop.history.total = 0;
      board.prs!.requests = given ? [{ repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' }] : null;
    },
    true,
    false,
    { now, today: true },
  );
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');
  await list.getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(reviewSheet(page)).toContainText('Une relecture t’est demandée.');
  const inBar = page.locator('nav').getByRole('button', { name: /Demandes indisponibles|À relire/ }).first();
  await expect(inBar).toBeVisible();

  given = false;
  await page.reload();
  await inBar.click();
  const missing = page.locator('[data-part=missing-pull]');
  await expect(missing).toContainText('atelier/docs #17 ne s’affiche pas : les demandes de review n’ont pas pu être lues.');
  await expect(missing).not.toContainText('absente');

  given = true;
  await poll(page);
  await expect(reviewSheet(page)).toContainText('Une relecture t’est demandée.');
});

test('A review whose reactions could not be read is not « Relue » in its tab', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  let asked = true;
  await open(
    page,
    (board) => {
      setupReview(board, { attempts: [{ attempts: null, state: 'resolved', verdict: 'commented', approved: false, posted: true, delivery: 'unavailable' }] });
      if (!asked) board.prs!.requests = [];
    },
    true,
    false,
    { now, today: true },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  asked = false;
  await poll(page);
  await expect(reviewSheet(page)).toContainText('Réactions indisponibles');
  const tab = page.locator('nav [aria-current=page]');
  await expect(tab).not.toContainText('À relire');
  await expect(tab).not.toContainText('Relue');
});

test('Back from a review, a list that grows above keeps the row under the eyes', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 500 });
  let more = 0;
  await open(
    page,
    (board) => {
      setupReview(board, { extraRequests: Array.from({ length: 30 }, (_, i) => ({ repo: 'atelier/site', number: 100 + i, title: 'Page ' + i, author: 'lea' })) });
      board.prs!.requests = [...Array.from({ length: more }, (_, i) => ({ repo: 'atelier/avant', number: 900 + i, title: 'Nouvelle ' + i, author: 'lea' })), ...board.prs!.requests!];
    },
    true,
    false,
    { now, today: true },
  );
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');
  await list.getByRole('button', { name: /Page 12\b/ }).click();
  await expect(reviewSheet(page)).toBeVisible();
  await page.keyboard.press('Escape');
  const row = list.getByRole('button', { name: /Page 12\b/ });
  await expect(row).toBeInViewport();
  const before = (await row.boundingBox())!.y;
  more = 6;
  await poll(page);
  await expect(list.getByRole('button', { name: /Nouvelle 5\b/ })).toHaveCount(1);
  expect(Math.abs((await row.boundingBox())!.y - before)).toBeLessThan(2);
});

test('Point 3 · failed refresh after a good reading keeps files, dates the sheet, shows warning and Réessayer; changed head says Actualise Reviews', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  let mode: 'ok' | 'unavailable' | 'changed' = 'ok';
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
        chat.handle = (q) => {
          if (!q.personal) return handle(q);
          if (mode === 'unavailable') return { version: 1, state: 'unavailable' } as ReturnType<typeof handle>;
          if (mode === 'changed') return { version: 1, state: 'changed' } as ReturnType<typeof handle>;
          return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
        };
      },
    },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');

  // Refresh fails with unavailable: files MUST stay, sheet warns and offers exactly ONE Réessayer, checks are dated.
  mode = 'unavailable';
  await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  await expect(sheet).toContainText(/Lecture GitHub incomplète/);
  await expect(sheet.getByRole('button', { name: 'Réessayer' })).toHaveCount(1);
  const retry = sheet.getByRole('button', { name: 'Réessayer' });
  await expect(retry).toBeVisible();
  await expect(sheet.locator('[data-to=checking]')).toHaveAttribute('aria-label', /lecture datée/);
  await expect(sheet.locator('[data-to=checking]')).not.toHaveAttribute('aria-label', /fait/);
  await expect(sheet.locator('[data-part=act]')).toContainText(/d’après l’état de \d\d:\d\d/);

  // Retry succeeds again.
  mode = 'ok';
  await retry.click();
  await expect(sheet).not.toContainText(/Lecture GitHub incomplète/);

  // Changed revision on a colleague PR says Actualise Reviews, never Actualise Mes PR.
  mode = 'changed';
  await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect(sheet).toContainText('Actualise Reviews');
  await expect(sheet).not.toContainText('Actualise Mes PR');
});

test('Points 4, 6 & 7 · honest copy without detail, single author & opinion, tab/sheet word parity, non-green Relecture step, and old daemon missing notice', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  await open(
    page,
    (board) =>
      setupReview(board, {
        head,
        personalDetail: true,
        attempts: [{ delivery: 'unavailable', verdict: 'commented', posted: true, note: 'Deux exemples vérifiés.' }],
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
  await expect(sheet).toContainText('Lire ses fichiers sur GitHub');

  // Point 4: never falsely claims "Lis les changements ici" when personal detail is unavailable.
  await expect(sheet).not.toContainText('Lis les changements ici');
  await expect(sheet).toContainText('Ouvre la PR sur GitHub pour lire ses changements et publier ton avis.');

  // Point 6 & 7: "Auteur de la PR : lea" once, "Une relecture t’est demandée.", no "demandé par lea" or "lea te demande".
  const text = await sheet.innerText();
  expect(text).toContain('Auteur de la PR : lea');
  expect(text).toContain('Une relecture t’est demandée.');
  expect(text).not.toContain('demandé par lea');
  expect(text).not.toContain('lea te demande');
  expect((text.match(/\blea\b/g) ?? []).length).toBe(1);
  // Opinion appears once (inside Suivi automatique), not repeated in La demande or Margin.
  expect((text.match(/GitHub · Avis rapporté · Commentaire/g) ?? []).length).toBe(1);

  // Point 7: same word ("À relire") in tab and sheet even when an alert is present.
  await expect(page.locator('nav [aria-current=page]')).toContainText('À relire');
  await expect(sheet.locator('[data-part=name] p b')).toHaveText('À relire');

  // Point 7: Relecture step is not green "fait" while review is owed.
  await expect(sheet.locator('[data-to=reviewing]')).not.toHaveAttribute('data-look', 'success');
});

test('Point 7 · old daemon without dialogue announces when a jumped review leaves the reading', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  let keep = true;
  await open(
    page,
    (board) => {
      setupReview(board, { head: null, personalDetail: false });
      board.prs!.requests = keep
        ? [
            { repo: 'atelier/docs', number: 17, title: 'Corriger les exemples', author: 'lea' },
            { repo: 'atelier/docs', number: 18, title: 'Autre doc', author: 'tom' },
          ]
        : [{ repo: 'atelier/docs', number: 18, title: 'Autre doc', author: 'tom' }];
      board.desktop.watch = [];
      board.desktop.history.items = [];
    },
    false,
    false,
    { now, today: true },
  );
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).first().click();
  const region = page.getByRole('region', { name: 'Reviews' });
  await expect(region).toContainText('Corriger les exemples');
  keep = false;
  await poll(page);
  await expect(region.getByRole('status').filter({ hasText: 'Review absente du dernier relevé.' })).toBeVisible();
});

test('Point 5 · Reviews keeps its text and À vérifier filters when opening a row and returning', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  await open(
    page,
    (board) => {
      setupReview(board, {
        head: sha('a'),
        personalDetail: false,
        extraRequests: Array.from({ length: 12 }, (_, i) => ({
          repo: 'atelier/docs',
          number: 20 + i,
          title: `Guide page ${20 + i}`,
          author: 'lea',
        })),
        attempts: [
          { number: 22, delivery: 'unavailable' },
          { number: 23, delivery: 'unavailable' },
        ],
      });
    },
    true,
    false,
    { now, today: true },
  );
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');
  const filter = list.getByRole('searchbox', { name: 'Filtrer les reviews' });
  await list.getByRole('button', { name: /^À vérifier/ }).click();
  await expect(list.getByRole('button', { name: /^À vérifier/ })).toHaveAttribute('aria-pressed', 'true');
  await filter.fill('page 2');
  await expect(list.locator('button[data-item]')).toHaveCount(2);

  await list.getByRole('button', { name: /Guide page 22/ }).click();
  await expect(reviewSheet(page).getByRole('heading', { level: 1 })).toHaveText('Guide page 22');

  await page.keyboard.press('Escape');
  await expect(filter).toHaveValue('page 2');
  await expect(list.getByRole('button', { name: /^À vérifier/ })).toHaveAttribute('aria-pressed', 'true');
  await expect(list.locator('button[data-item]')).toHaveCount(2);
  await expect(list.getByRole('button', { name: /Guide page 22/ })).toBeFocused();
});

test('Review content P1 & P2 · colleague PR reuses own-PR parts in order, opens check links, and stays strictly read-only without demo calls', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  const calls: Record<string, unknown>[] = [];
  await open(
    page,
    (board) => setupReview(board, { head, alsoInMerge: true }),
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (q.personal) {
            calls.push(q.personal as Record<string, unknown>);
            return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
          }
          return handle(q);
        };
      },
    },
  );
  await page.evaluate(() => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (name: string, args: Record<string, unknown>) => Promise<unknown> };
      __opened?: string[];
    };
    const orig = w.__TAURI_INTERNALS__.invoke;
    w.__opened = [];
    w.__TAURI_INTERNALS__.invoke = (name, args) =>
      name === 'open_web_link' ? Promise.resolve(w.__opened!.push(String(args.url))) : orig(name, args);
  });

  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');

  // Same step order as own PR (ask -> building -> checking -> reviewing -> description -> ready), without Démo or Fusion.
  const stepIds = await sheet.locator('[data-to]').evaluateAll((els) => els.map((el) => el.getAttribute('data-to')));
  expect(stepIds).toEqual(['ask', 'building', 'checking', 'reviewing', 'description', 'ready']);

  // Valid check link opens in browser.
  const checkLink = sheet.locator('[data-step=checking]').getByRole('link', { name: /Ouvrir le contrôle build/ });
  await expect(checkLink).toBeVisible();
  await checkLink.click();
  expect(await page.evaluate(() => (window as unknown as { __opened: string[] }).__opened)).toEqual([
    'https://github.com/atelier/docs/runs/1',
  ]);

  // Never calls demo, never offers owner-only write actions.
  expect(calls.some((c) => c.demo)).toBe(false);
  for (const forbidden of [/Fusionner/i, /Retirer/i, /Publier/i, /Partager/i, /Voir le résultat/i, /Chercher une démo/i, /Demander une relecture/i]) {
    await expect(sheet.getByRole('button', { name: forbidden })).toHaveCount(0);
    await expect(sheet.getByRole('link', { name: forbidden })).toHaveCount(0);
  }
});

test('Review content P3 · refused shows a calm sentence with GitHub link and keeps what it knew; unavailable offers a way to read again; changed matches own PR', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  let mode: 'refused' | 'unavailable' | 'ok' | 'changed' = 'refused';
  let detailCalls = 0;
  await open(
    page,
    (board) => {
      setupReview(board, {
        head,
        personalDetail: true,
        extraRequests: [{ repo: 'atelier/docs', number: 18, title: 'Ancien démon indisponible', author: 'tom' }],
      });
      board.desktop.watch.push({
        repo: 'atelier/docs',
        number: 18,
        sha: head,
        seenSha: head,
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
          if (!q.personal) return handle(q);
          if (!q.personal.files) detailCalls++;
          if (mode === 'refused') return { version: 1, state: 'refused' } as ReturnType<typeof handle>;
          if (mode === 'unavailable') return { version: 1, state: 'unavailable' } as ReturnType<typeof handle>;
          if (mode === 'changed') return { version: 1, state: 'changed' } as ReturnType<typeof handle>;
          return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
        };
      },
    },
  );
  await visit(page, 'Reviews');
  const list = page.locator('[data-part=reviews-desk]');

  // 1. refused on initial open: calm sentence with GitHub link, keeps what it knew, no error/Réessayer, no endless loader, no blank part.
  await list.getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.locator('[data-part=review-refused]')).toBeVisible();
  await expect(sheet.locator('[data-part=review-refused]')).toContainText(/en ton nom/i);
  await expect(sheet.locator('[data-part=review-refused]').getByRole('link', { name: /Ouvrir la PR 17 sur GitHub/ })).toBeVisible();
  await expect(sheet.getByText(/Lecture GitHub incomplète/)).toHaveCount(0);
  await expect(sheet.getByRole('button', { name: 'Réessayer' })).toHaveCount(0);
  await expect(sheet.getByText(/Lecture en cours…/)).toHaveCount(0);
  await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 17 sur GitHub/ })).toBeVisible();
  await expect(sheet.locator('[data-step=checking]')).toContainText('Contrôles disponibles sur GitHub.');
  await expect(sheet.locator('[data-step=reviewing]')).toContainText('Deux exemples vérifiés.');

  // 2. unavailable on initial open: calm fallback WITH a way to read again; reading again loads detail + files without duplicate detail call.
  mode = 'unavailable';
  await sheet.locator('[data-part=up]').click();
  await list.getByRole('button', { name: /Ancien démon indisponible/ }).click();
  await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 18 sur GitHub/ })).toBeVisible();
  await expect(sheet.getByText(/Lecture GitHub incomplète/)).toHaveCount(0);
  const reread = sheet.getByRole('button', { name: 'Lire sur GitHub' });
  await expect(reread).toBeVisible();

  // Retry once daemon answers ok: loads description, checks, files, comments.
  mode = 'ok';
  const beforeRetry = detailCalls;
  await reread.click();
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  await expect(sheet.locator('[data-step=description]')).toContainText('Les exemples de la page d’accueil ne marchent plus.');
  expect(detailCalls - beforeRetry).toBe(1);

  // 3. refused AFTER a good reading keeps what it knew (files, description, checks, comments) and dates the foot.
  mode = 'refused';
  await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect(sheet.locator('[data-part=review-refused]')).toBeVisible();
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  await expect(sheet.locator('[data-step=description]')).toContainText('Les exemples de la page d’accueil ne marchent plus.');
  await expect(sheet.locator('[data-part=act]')).toContainText(/d’après l’état de \d\d:\d\d/);
  await expect(sheet.getByText(/Lecture GitHub incomplète/)).toHaveCount(0);

  // 4. changed on detail clears stale content, warns Actualise Reviews, and shows non-blank GitHub fallbacks without endless loader.
  mode = 'changed';
  await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect(sheet).toContainText('Actualise Reviews');
  await expect(sheet.getByText(/Lecture en cours…/)).toHaveCount(0);
  await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 18 sur GitHub/ })).toBeVisible();
  await expect(sheet.locator('[data-step=checking]')).toContainText('Contrôles disponibles sur GitHub.');
});

test('Review content P4 · nothing asked before sheet is open and in sight, and nothing on paired phone without personalDetail', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  let personalCalls = 0;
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
        chat.handle = (q) => {
          if (q.personal) {
            personalCalls++;
            return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
          }
          return handle(q);
        };
      },
    },
  );
  // On Aujourd’hui and on Reviews list (sheet not open): 0 calls.
  await poll(page);
  await visit(page, 'Reviews');
  await poll(page);
  expect(personalCalls).toBe(0);

  // Open the sheet: calls happen.
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  await expect(reviewSheet(page).locator('[data-step=building]')).toContainText('exemples/connexion.md');
  const afterOpen = personalCalls;
  expect(afterOpen).toBeGreaterThanOrEqual(2);

  // Leave the sheet (hidden kept tab) and poll: no new calls.
  await visit(page, 'Aujourd’hui');
  await poll(page);
  await poll(page);
  expect(personalCalls).toBe(afterOpen);
});

test.describe('Review content P4 · paired phone without personalDetail', () => {
  test.use({ ...small, timezoneId: 'Europe/Paris' });

  test('Paired phone with daemon lacking personalDetail makes zero personal calls on colleague PR', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    let personalCalls = 0;
    await open(
      page,
      (board) => setupReview(board, { head: sha('a'), personalDetail: false }),
      true,
      false,
      {
        now,
        today: true,
        prepare: (chat) => {
          const handle = chat.handle;
          chat.handle = (q) => {
            if (q.personal) {
              personalCalls++;
              return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
            }
            return handle(q);
          };
        },
      },
    );
    await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).tap();
    const sheet = reviewSheet(page);
    await expect(sheet).toBeVisible();
    await expect(sheet.locator('[data-step=building]').getByRole('link', { name: /Lire les fichiers de la PR 17 sur GitHub/ })).toBeVisible();
    await expect(sheet.getByRole('button', { name: 'Lire sur GitHub' })).toHaveCount(0);
    await poll(page);
    expect(personalCalls).toBe(0);
  });
});

test('Review content P5 · untrusted colleague text, inert images, safe links, and Copier le lien only copies openable links', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  const externalRequests: string[] = [];
  page.on('request', (r) => {
    if (!r.url().startsWith('https://fleet.test/') && !r.url().startsWith('data:')) externalRequests.push(r.url());
  });
  await open(
    page,
    (board) => {
      setupReview(board, { head, personalDetail: true });
      board.desktop.githubOrgs = ['atelier'];
    },
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (!q.personal) return handle(q);
          if (q.personal.files) return colleaguePage(q.personal.head, { files: true }) as ReturnType<typeof handle>;
          const p = colleaguePage(q.personal.head) as { detail: Record<string, unknown> };
          p.detail.body = [
            'Texte collègue ![pixel](https://tracker.invalid/p.png) <img src="https://tracker.invalid/raw.png" onerror="alert(1)">',
            '[XSS](javascript:alert(1)) [HTTP](http://insecure.invalid) [Hors scope](https://github.com/outside/repo/pull/9)',
            '[Lien sûr](https://example.org/doc)',
          ].join('\n\n');
          p.detail.checks = {
            partial: false,
            summary: 'FAILURE',
            items: [
              { name: 'ok-check', status: 'SUCCESS', url: 'https://github.com/atelier/docs/runs/1' },
              { name: 'null-check', status: 'FAILURE', url: null },
              { name: 'bad-userinfo', status: 'FAILURE', url: 'https://user:pass@evil.invalid/run' },
              { name: 'out-of-scope', status: 'SUCCESS', url: 'https://github.com/outside/repo/runs/2' },
              { name: 'bidi-check', status: 'SUCCESS', url: 'https://example.org/run\u202Etxt' },
            ],
          };
          p.detail.comments = {
            partial: false,
            items: [
              { author: 'tom', at: new Date(now - 5 * 60_000).toISOString(), text: 'Commentaire sûr', url: 'https://github.com/atelier/docs/pull/17#issuecomment-1' },
              { author: 'eve', at: new Date(now - 4 * 60_000).toISOString(), text: 'Lien hors scope', url: 'https://github.com/outside/repo/pull/17#issuecomment-2' },
              { author: 'eve', at: new Date(now - 3 * 60_000).toISOString(), text: 'Lien avec espace', url: 'https://github.com/atelier/docs/pull/17 foo' },
              { author: 'eve', at: new Date(now - 2 * 60_000).toISOString(), text: 'Lien bidi', url: 'https://github.com/atelier/docs/pull/17#c\u202E1' },
              { author: 'eve', at: new Date(now - 1 * 60_000).toISOString(), text: 'Lien nul', url: null },
            ],
          };
          return p as ReturnType<typeof handle>;
        };
      },
    },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet.locator('[data-step=description]')).toContainText('Texte collègue');

  // No remote images, raw HTML tags, scripts, or iframes; zero external requests.
  await expect(sheet.locator('img, iframe, script')).toHaveCount(0);
  expect(externalRequests).toEqual([]);

  // Markdown links: only the safe https link opens, unsafe/out-of-scope links stay plain text.
  const desc = sheet.locator('[data-step=description]');
  await expect(desc.getByRole('link')).toHaveCount(1);
  await expect(desc.getByRole('link')).toContainText('Lien sûr');

  // Checks: only ok-check is a link and has Copier le lien; null/userinfo/out-of-scope/bidi are plain text with no copy button.
  const checks = sheet.locator('[data-step=checking]');
  await expect(checks.getByRole('link')).toHaveCount(1);
  await expect(checks.getByRole('link', { name: /Ouvrir le contrôle ok-check/ })).toBeVisible();
  await expect(checks.getByRole('button', { name: /Copier le lien/ })).toHaveCount(1);
  await expect(checks.getByRole('button', { name: 'Copier le lien de ok-check' })).toBeVisible();
  await expect(checks).toContainText('null-check');
  await expect(checks).toContainText('bad-userinfo');

  // Comments: only the in-scope clean GitHub comment URL gets Copier le lien (1 general + 1 thread comment = 2).
  const reviewing = sheet.locator('[data-step=reviewing]');
  await expect(reviewing.getByRole('button', { name: 'Copier le lien du commentaire' })).toHaveCount(2);

  // Clicking Copier le lien copies the exact openable URL.
  await page.evaluate(() => {
    const w = window as unknown as { __copied?: string[] };
    w.__copied = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: (text: string) => Promise.resolve(w.__copied!.push(text)) },
    });
  });
  await checks.getByRole('button', { name: 'Copier le lien de ok-check' }).click();
  await reviewing.getByRole('button', { name: 'Copier le lien du commentaire' }).first().click();
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual([
    'https://github.com/atelier/docs/runs/1',
    'https://github.com/atelier/docs/pull/17#discussion_r1',
  ]);
});

test('Review content P6 · scroll, focus, Chief draft/caret stay put when content arrives, and reduced motion disables animations', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const head = sha('a');
  let releaseDetail!: () => void;
  const detailGate = new Promise<void>((r) => { releaseDetail = r; });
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
        chat.handle = (q) => {
          if (q.personal && !q.personal.files) {
            return detailGate.then(() => colleaguePage(q.personal!.head, { files: false })) as unknown as ReturnType<typeof handle>;
          }
          if (q.personal && q.personal.files) {
            return colleaguePage(q.personal.head, { files: true }) as ReturnType<typeof handle>;
          }
          return handle(q);
        };
      },
    },
  );

  // Write a Chief draft and set caret in the middle before opening the colleague PR.
  const chiefField = page.getByRole('textbox', { name: 'Message au Chief' });
  await chiefField.fill('Brouillon à garder intact');
  await chiefField.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(9, 9));

  // Open the colleague PR from Aujourd’hui while detail is pending.
  await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  await expect(sheet).toBeVisible();

  // Focus Relire #17 and measure outcome X position before detail arrives (must stay in col 2, never jump columns).
  const relire = sheet.locator('[data-part=act]').getByRole('link', { name: /Relire #17/ });
  await relire.focus();
  const outcome = sheet.locator('[data-target="outcome:att-1"]');
  const outcomeBefore = (await outcome.boundingBox())!;

  releaseDetail();
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  await expect(sheet.locator('[data-step=description]')).toContainText('Les exemples de la page d’accueil ne marchent plus.');

  // Focus stayed on Relire #17, scroll stayed at 0, outcome did not jump sideways across columns.
  await expect(relire).toBeFocused();
  expect(await sheet.evaluate((el) => el.scrollTop)).toBe(0);
  const outcomeAfter = (await outcome.boundingBox())!;
  expect(Math.abs(outcomeAfter.x - outcomeBefore.x)).toBeLessThanOrEqual(2);

  // Reduced motion: arriving file row has no animation.
  await expect(sheet.locator('[data-row="exemples/connexion.md"]')).toHaveCSS('animation-name', 'none');

  // Escape back to Aujourd’hui: Chief draft and caret are intact.
  await page.keyboard.press('Escape');
  await expect(chiefField).toHaveValue('Brouillon à garder intact');
  expect(await chiefField.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([9, 9]);
});

test('Review content P6 · scrolled reader in single-column layout stays put when files arrive above', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 500 });
  const head = sha('a');
  let releaseDetail!: () => void;
  const detailGate = new Promise<void>((r) => { releaseDetail = r; });
  await open(
    page,
    (board) =>
      setupReview(board, {
        head,
        personalDetail: true,
        attempts: Array.from({ length: 6 }, (_, i) => ({
          id: 'att-' + i,
          head: i === 0 ? head : sha('b'),
          note: `Observation détaillée ${i} `.repeat(12),
        })),
      }),
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (q.personal && !q.personal.files) {
            return detailGate.then(() => colleaguePage(q.personal!.head, { files: false })) as unknown as ReturnType<typeof handle>;
          }
          if (q.personal && q.personal.files) {
            return colleaguePage(q.personal.head, { files: true }) as ReturnType<typeof handle>;
          }
          return handle(q);
        };
      },
    },
  );
  await visit(page, 'Reviews');
  await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
  const sheet = reviewSheet(page);
  const outcome = sheet.locator('[data-target="outcome:att-0"]');
  // The sheet keeps its anchor in its own scroll listener, which was there first.
  await outcome.evaluate(
    (el) =>
      new Promise<void>((done) => {
        el.closest('.scroller')!.addEventListener('scroll', () => done(), { once: true });
        el.scrollIntoView({ block: 'start' });
      }),
  );
  expect(await sheet.evaluate((el) => el.scrollTop)).toBeGreaterThan(200);
  const topBefore = (await outcome.boundingBox())!.y;

  releaseDetail();
  await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
  const topAfter = (await outcome.boundingBox())!.y;
  expect(Math.abs(topAfter - topBefore)).toBeLessThanOrEqual(2);
});

for (const [label, width, height, phone] of [
  ['1024x600', 1024, 600, false],
  ['390x844', 390, 844, true],
] as const) {
  test(`Review repair 1 · reading a comment in one column does not jump when a new comment arrives above off-screen tracking (${label})`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    if (phone) await pocket(page);
    const head = sha('a');
    let extra = false;
    let atMs = now - 3 * 60_000;
    await open(
      page,
      (board) => {
        setupReview(board, { head, personalDetail: true });
        board.desktop.watch[0].seenAt = new Date(atMs).toISOString();
        board.desktop.history.items[0].at = new Date(atMs).toISOString();
      },
      true,
      false,
      {
        now,
        today: true,
        prepare: (chat) => {
          const handle = chat.handle;
          chat.handle = (q) => {
            if (!q.personal) return handle(q);
            if (q.personal.files) return colleaguePage(q.personal.head, { files: true }) as ReturnType<typeof handle>;
            const p = colleaguePage(q.personal.head) as { detail: { comments: { partial: boolean; items: unknown[] }; threads: unknown[] } };
            p.detail.threads = [];
            const count = extra ? 9 : 8;
            p.detail.comments.items = Array.from({ length: count }, (_, i) => ({
              author: 'tom',
              at: new Date(now - (20 - i) * 60_000).toISOString(),
              text: `Commentaire numéro ${i + 1}. ` + 'Un long paragraphe de relecture à lire calmement. '.repeat(8),
              url: `https://github.com/atelier/docs/pull/17#issuecomment-${i + 1}`,
            }));
            return p as ReturnType<typeof handle>;
          };
        },
      },
    );
    if (phone) {
      await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
    } else {
      await visit(page, 'Reviews');
      await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
    }
    const sheet = reviewSheet(page);
    await expect(sheet.locator('[data-part=pr-comment]')).toHaveCount(8);
    // Centre on the 3rd comment so reviewing starts above the viewport and outcome:att-1 is below the viewport.
    const third = sheet.locator('[data-part=pr-comment]').nth(2);
    await third.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    const outcomeTop = await sheet.locator('[data-target="outcome:att-1"]').evaluate((el) => el.getBoundingClientRect().top);
    expect(outcomeTop).toBeGreaterThan(height);
    const beforeY = (await third.boundingBox())!.y;

    extra = true;
    atMs = now - 60_000;
    await poll(page);
    await expect(sheet.locator('[data-part=pr-comment]')).toHaveCount(9);
    const afterY = (await third.boundingBox())!.y;
    expect(Math.abs(afterY - beforeY)).toBeLessThanOrEqual(2);
  });
}

test('Review repair 1 · order building section with off-screen file rows does not jump when content grows below what is read', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 480 });
  await readOrder(page, readyOrder(), {
    prepare(chat) {
      chat.factory.orders[0].pr!.head = '1'.repeat(40);
    },
  });
  const s = orderSheet(page);
  const building = s.locator('[data-step=building]');
  await expect(building.locator('[data-row]').first()).toBeVisible();
  // Create a tall intro block inside building above the file rows, scroll so building starts above edge and file rows are below viewport,
  // then grow the intro below what is read: the reader must not jump to track the off-screen file row.
  const drift = await building.evaluate((el) => {
    const scroller = el.closest<HTMLElement>('.scroller')!;
    const firstFile = el.querySelector<HTMLElement>('[data-row]')!;
    const marker = document.createElement('div');
    marker.dataset.testMarker = '1';
    marker.style.height = '260px';
    const filler = document.createElement('div');
    filler.style.height = '520px';
    firstFile.parentElement!.insertBefore(marker, firstFile);
    firstFile.parentElement!.insertBefore(filler, firstFile);
    scroller.scrollTop = marker.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop + 40;
    return {
      beforeTop: marker.getBoundingClientRect().top,
      fileTop: firstFile.getBoundingClientRect().top,
    };
  });
  expect(drift.fileTop).toBeGreaterThan(480);
  // Wait for scroll listener to snapshot anchor, then grow filler below the visible marker.
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  const afterTop = await building.evaluate(async (el) => {
    const filler = el.querySelector<HTMLElement>('[data-test-marker]')!.nextElementSibling as HTMLElement;
    filler.style.height = '820px';
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return el.querySelector<HTMLElement>('[data-test-marker]')!.getBoundingClientRect().top;
  });
  expect(Math.abs(afterTop - drift.beforeTop)).toBeLessThanOrEqual(2);
});

test('Review repair 2 · bidirectional marks are stripped from detail text, isolated in <bdi> hosts, and made visible in paths and code (colleague and own PR)', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  const bidiRe = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/;
  const bidiPath = 'src/\u202Egpj.ts';
  await open(
    page,
    (board) => {
      setupReview(board, { head, personalDetail: true });
      board.prs!.requests![0].title = 'Corriger \u202Eles exemples';
      board.prs!.requests![0].author = 'lea\u202E';
      board.prs!.groups = [
        {
          key: 'merge',
          items: [
            {
              repo: 'atelier/portail',
              number: 42,
              title: 'Ma PR \u202Epropre',
              fact: 'Ready to merge',
              head,
              updatedAt: new Date(now).toISOString(),
              forYou: true,
            },
          ],
        },
      ];
    },
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (!q.personal) return handle(q);
          if (q.personal.files) {
            return {
              version: 1,
              state: 'ok',
              at: new Date(now - 2 * 60_000).toISOString(),
              head: q.personal.head,
              base: sha('c'),
              files: [
                {
                  path: bidiPath,
                  status: 'modified',
                  partial: false,
                  patch: '@@ -1,2 +1,2 @@\n-const role = "user";\n+const role = "\u202Eadmin";',
                },
              ],
            } as ReturnType<typeof handle>;
          }
          return {
            version: 1,
            state: 'ok',
            at: new Date(now - 2 * 60_000).toISOString(),
            head: q.personal.head,
            base: sha('c'),
            detail: {
              author: 'lea\u202E',
              branch: 'docs/\u202Eexemples',
              baseBranch: 'main\u200F',
              changed: 1,
              body: '[\u202Evoir la doc](https://moc.buhtig.evil.example/x) et مرحبا بالعالم et שלום',
              checks: {
                partial: false,
                summary: 'SUCCESS',
                items: [{ name: 'build\u202Echeck', status: 'SUCCESS', url: 'https://github.com/atelier/docs/runs/1' }],
              },
              comments: {
                partial: false,
                items: [
                  {
                    author: 'tom\u202E',
                    at: new Date(now - 5 * 60_000).toISOString(),
                    text: 'Note \u202Eavec مرحبا',
                    url: 'https://github.com/atelier/docs/pull/17#issuecomment-1',
                  },
                ],
              },
              threads: [
                {
                  path: bidiPath,
                  line: 2,
                  resolved: false,
                  outdated: false,
                  discussion: {
                    partial: false,
                    items: [
                      {
                        author: 'lea\u200E',
                        at: new Date(now - 10 * 60_000).toISOString(),
                        text: 'Vérifier \u2066cette ligne\u2069',
                        url: 'https://github.com/atelier/docs/pull/17#discussion_r1',
                      },
                    ],
                  },
                },
              ],
              partial: false,
            },
          } as ReturnType<typeof handle>;
        };
      },
    },
  );

  for (const [space, rowName, regionName] of [
    ['Reviews', /Corriger/, 'Détail de la review'],
    ['Aujourd’hui', /Ma PR/, 'Détail GitHub'],
  ] as const) {
    await visit(page, space);
    const list = page.locator(space === 'Reviews' ? '[data-part=reviews-desk]' : '[data-part=day]');
    await list.getByRole('button', { name: rowName }).click();
    const sheet = page.getByRole('region', { name: regionName });
    await expect(sheet.locator('[data-step=building]')).toContainText('U+202E');

    // No raw bidi marks left anywhere in visible sheet text.
    const visibleText = await sheet.innerText();
    expect(bidiRe.test(visibleText)).toBe(false);

    // Host is wrapped in <bdi> and not reversed; real RTL text is preserved.
    const bdi = sheet.locator('[data-step=description] bdi');
    await expect(bdi).toHaveText('moc.buhtig.evil.example');
    expect(visibleText).toContain('مرحبا بالعالم');
    expect(visibleText).toContain('שלום');

    // Check name, branch, author stripped cleanly; path and code make U+202E visible.
    expect(visibleText).toContain('buildcheck');
    expect(visibleText).toContain('docs/exemples');
    await expect(sheet.locator('[data-step=building]')).toContainText('src/[U+202E]gpj.ts');
    await expect(sheet.locator('[data-step=building] pre')).toContainText('[U+202E]admin');
    await expect(sheet.locator('[data-step=reviewing]')).toContainText('src/[U+202E]gpj.ts');

    // Raw path stays the DOM key for read-tracking with L.
    const rawRow = sheet.locator('[data-row]').first();
    expect(await rawRow.getAttribute('data-row')).toBe(bidiPath);
  }
});

test('Review repair 3 & 5 · refresh Lecture en cours is sr-only with 0px shift, and refused neither moves the reader nor contradicts its header', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const head = sha('a');
  let mode: 'ok' | 'hold' | 'refused' = 'ok';
  let releaseHold!: () => void;
  await open(
    page,
    (board) => {
      setupReview(board, { head, personalDetail: true });
      board.prs!.groups = [
        {
          key: 'merge',
          items: [
            {
              repo: 'atelier/portail',
              number: 42,
              title: 'Ma PR personnelle',
              fact: 'Ready to merge',
              head,
              updatedAt: new Date(now).toISOString(),
              forYou: true,
            },
          ],
        },
      ];
    },
    true,
    false,
    {
      now,
      today: true,
      prepare: (chat) => {
        const handle = chat.handle;
        chat.handle = (q) => {
          if (!q.personal) return handle(q);
          if (mode === 'hold') {
            return new Promise((resolve) => {
              releaseHold = () => resolve(colleaguePage(q.personal!.head, { files: !!q.personal!.files }));
            }) as unknown as ReturnType<typeof handle>;
          }
          if (mode === 'refused') return { version: 1, state: 'refused' } as ReturnType<typeof handle>;
          return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
        };
      },
    },
  );

  // Check 0px shift during refresh on BOTH own PR and colleague PR.
  for (const [space, rowName, regionName] of [
    ['Aujourd’hui', /Ma PR personnelle/, 'Détail GitHub'],
    ['Reviews', /Corriger les exemples/, 'Détail de la review'],
  ] as const) {
    mode = 'ok';
    await visit(page, space);
    await page.locator(space === 'Reviews' ? '[data-part=reviews-desk]' : '[data-part=day]').getByRole('button', { name: rowName }).click();
    const sheet = page.getByRole('region', { name: regionName });
    await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
    const bodyBefore = (await sheet.locator('.order-body').boundingBox())!.y;

    mode = 'hold';
    await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
    const loading = sheet.locator('header [role=status]').filter({ hasText: 'Lecture en cours…' });
    await expect(loading).toHaveClass(/\bsr-only\b/);
    const bodyDuring = (await sheet.locator('.order-body').boundingBox())!.y;
    expect(Math.abs(bodyDuring - bodyBefore)).toBeLessThanOrEqual(1);
    releaseHold();
    await expect(loading).toHaveCount(0);
    const bodyAfter = (await sheet.locator('.order-body').boundingBox())!.y;
    expect(Math.abs(bodyAfter - bodyBefore)).toBeLessThanOrEqual(1);
  }

  // Now on colleague PR: refused must not move the files being read, and must not contradict its header.
  const sheet = reviewSheet(page);
  const filesYBefore = (await sheet.locator('[data-step=building]').boundingBox())!.y;
  mode = 'refused';
  await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect(sheet.locator('[data-part=review-refused]')).toBeVisible();
  const filesYAfter = (await sheet.locator('[data-step=building]').boundingBox())!.y;
  expect(Math.abs(filesYAfter - filesYBefore)).toBeLessThanOrEqual(2);

  // Repair 5: no contradiction with the refused header anywhere on the sheet.
  await expect(sheet).not.toContainText('Une relecture t’est demandée.');
  await expect(sheet).not.toContainText('Relecture demandée');
  await expect(sheet).not.toContainText('Ta relecture comptera');
  await expect(sheet.locator('[data-part=name] p b')).not.toHaveText('À relire');
});

test('Review repair 4 · refused on an order sheet says PR not accessible here with GitHub link, never colleague review copy', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await readOrder(page, readyOrder(), {
    prepare(chat) {
      const orig = chat.handle;
      chat.handle = (q) => (q.personal ? ({ version: 1, state: 'refused' } as ReturnType<typeof orig>) : orig(q));
    },
  });
  const s = orderSheet(page);
  const building = s.locator('[data-step=building]');
  await expect(building).toContainText('Cette PR n’est plus accessible ici.');
  await expect(building).not.toContainText('en ton nom');
  await expect(building.getByRole('link', { name: /Lire les fichiers de la PR 241 sur GitHub/ })).toBeVisible();
});

for (const failState of ['refused', 'unavailable'] as const) {
  test(`Review repair 6 · base moves and files return ${failState}: old files stay dated under new description`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const head = sha('a');
    let phase: 'first' | 'moved' = 'first';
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
          chat.handle = (q) => {
            if (!q.personal) return handle(q);
            if (phase === 'first') {
              return colleaguePage(q.personal.head, { files: !!q.personal.files }) as ReturnType<typeof handle>;
            }
            if (q.personal.files) {
              return { version: 1, state: failState } as ReturnType<typeof handle>;
            }
            const next = colleaguePage(q.personal.head, { files: false }) as { base: string; at: string; detail: { body: string } };
            next.base = sha('d');
            next.at = new Date(now).toISOString();
            next.detail.body = 'Nouvelle description après changement de base.';
            return next as ReturnType<typeof handle>;
          };
        },
      },
    );
    await visit(page, 'Reviews');
    await page.locator('[data-part=reviews-desk]').getByRole('button', { name: /Corriger les exemples/ }).click();
    const sheet = reviewSheet(page);
    await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');

    phase = 'moved';
    await sheet.getByRole('button', { name: 'Actualiser le détail' }).click();
    await expect(sheet.locator('[data-step=description]')).toContainText('Nouvelle description après changement de base.');
    await expect(sheet.locator('[data-step=building]')).toContainText('exemples/connexion.md');
    await expect(sheet.locator('[data-part=stale-files]')).toBeVisible();
    await expect(sheet.locator('[data-part=stale-files]')).toContainText(/10:58/);
  });
}

for (const [label, width, height, phone] of [
  ['1440x900', 1440, 900, false],
  ['390x844', 390, 844, true],
] as const) {
  test(`Review repair 7 · Contrôles aligns status with check name when copy button is present while keeping 32x32 hit target (${label})`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    if (phone) await pocket(page);
    const head = sha('a');
    await open(
      page,
      (board) => {
        setupReview(board, { head, personalDetail: true });
        board.prs!.groups = [
          {
            key: 'merge',
            items: [
              {
                repo: 'atelier/portail',
                number: 42,
                title: 'Ma PR contrôles',
                fact: 'Ready to merge',
                head,
                updatedAt: new Date(now).toISOString(),
                forYou: true,
              },
            ],
          },
        ];
      },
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

    const targets = phone
      ? ([['Reviews', /Corriger les exemples/, 'Détail de la review']] as const)
      : ([
          ['Reviews', /Corriger les exemples/, 'Détail de la review'],
          ['Aujourd’hui', /Ma PR contrôles/, 'Détail GitHub'],
        ] as const);

    for (const [space, rowName, regionName] of targets) {
      if (phone) {
        await page.locator('[data-part=day]').getByRole('button', { name: rowName }).click();
      } else {
        await visit(page, space);
        await page.locator(space === 'Reviews' ? '[data-part=reviews-desk]' : '[data-part=day]').getByRole('button', { name: rowName }).click();
      }
      const sheet = page.getByRole('region', { name: regionName });
      const row = sheet.locator('[data-step=checking] .order-facts > li').first();
      await expect(row).toBeVisible();
      const nameBox = (await row.locator('[data-part=name]').boundingBox())!;
      const statusBox = (await row.locator('[data-part=says] > span > span').first().boundingBox())!;
      const copyBox = (await row.getByRole('button', { name: /Copier le lien de build/ }).boundingBox())!;
      expect(Math.abs(statusBox.y - nameBox.y)).toBeLessThanOrEqual(1);
      expect(copyBox.width).toBeGreaterThanOrEqual(32);
      expect(copyBox.height).toBeGreaterThanOrEqual(32);
    }
  });
}
