import { expect, test } from '@playwright/test';
import { here, open, otherViews, poll, today, viewOf } from './rig';

function attempt(id: string, repo: string, number: number, head: string, at: string, extra: Record<string, unknown> = {}) {
  return {
    id,
    repo,
    number,
    head,
    at,
    state: 'done',
    verdict: 'clean',
    approved: false,
    posted: true,
    delivery: 'done',
    verifying: false,
    attempts: null,
    note: null,
    ...extra,
  };
}

test('Reviews is retired from navigation, shortcuts, help, and search', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true);

  // Without orders, Autres vues disappears completely.
  await expect(otherViews(page)).toHaveCount(0);

  await page.locator('[data-part=day] h1').focus();
  for (const key of ['r', '2', 'p']) {
    await page.keyboard.press(key);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  }
  await expect(page.locator('[data-part=reviews-desk]')).toHaveCount(0);

  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help).toBeVisible();
  await expect(help.getByText('Reviews')).toHaveCount(0);
  await page.keyboard.press('Escape');

  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await expect(search.getByRole('group', { name: 'Vues' }).getByRole('option', { name: 'Reviews' })).toHaveCount(0);
  await search.getByRole('searchbox').fill('Corriger les exemples');
  await search.getByRole('option', { name: /Corriger les exemples/ }).first().click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  await expect(page.locator('[data-part=up]')).toHaveCount(0);
});

test('With orders, Autres vues lists only Usine', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true }),
  });
  await otherViews(page).click();
  await expect(viewOf(page, 'Usine')).toBeVisible();
  await expect(page.getByRole('menuitem')).toHaveCount(1);
});

test('Alerted tracked reviews appear on Aujourd’hui and quiet ones stay folded with history pagination', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.watch = [
        { repo: 'atelier/portail', number: 19, sha: 'aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111', seenSha: 'aaaa1111aaaa1111aaaa1111aaaa1111aaaa1111', seenAt: '2026-12-12T09:05:00Z', updatedAt: '2026-12-12T09:05:00Z', state: 'failed' },
        { repo: 'atelier/portail', number: 20, sha: 'bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222', seenSha: 'bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222', seenAt: '2026-12-12T09:06:00Z', updatedAt: '2026-12-12T09:06:00Z', state: 'done' },
      ];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 3,
        items: [attempt('run-20', 'atelier/portail', 20, 'bbbb2222bbbb2222bbbb2222bbbb2222bbbb2222', '2026-12-12T09:06:00Z')],
        next: { epoch: 'demo', at: '2026-12-12T09:06:00Z', id: 'run-20' },
      };
    },
    true,
    true,
  );
  await page.evaluate((item) => {
    const win = window as unknown as {
      __paged: number;
      __TAURI_INTERNALS__: { invoke: (name: string, query: unknown) => Promise<unknown> };
    };
    win.__paged = 0;
    const { invoke } = win.__TAURI_INTERNALS__;
    win.__TAURI_INTERNALS__.invoke = async (name, query) => {
      if (name !== 'reviews') return invoke(name, query);
      win.__paged++;
      return { version: 1, epoch: 'demo', reset: false, total: 3, items: [item], next: null };
    };
  }, attempt('run-21', 'atelier/archive', 21, 'cccc3333cccc3333cccc3333cccc3333cccc3333', '2026-12-11T10:00:00Z'));

  const day = page.locator('[data-part=day]');
  // Alerted tracked review is directly on Aujourd’hui under Relectures.
  await expect(day.getByRole('button', { name: /atelier\/portail#19/ })).toBeVisible();
  // Quiet tracked review stays folded under Suivi des relectures.
  const folded = day.locator('[data-part=followed-reviews]');
  await expect(folded).toBeVisible();
  await expect(folded.getByRole('button', { name: /atelier\/portail #20/ })).toBeHidden();
  await folded.locator('summary').click();
  await expect(folded.getByRole('button', { name: /atelier\/portail #20/ })).toBeVisible();
  await expect(folded.getByText(/Historique partiel/)).toBeVisible();
  await folded.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __paged: number }).__paged)).toBeGreaterThanOrEqual(1);
  await expect(folded.getByRole('button', { name: /atelier\/archive #21/ })).toBeVisible();

  // Opening a quiet review from the folded disclosure opens its sheet directly, and returning keeps the fold open.
  await folded.getByRole('button', { name: /atelier\/archive #21/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toContainText('atelier/archive');
  await today(page).click();
  await expect(folded.getByRole('button', { name: /atelier\/archive #21/ })).toBeVisible();
});

test('A review missing from a partial list (requestsMore > 0) never says absente du dernier relevé', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([
        {
          id: 'pr:personal:atelier/docs#99',
          pr: 'personal:atelier/docs#99',
          name: 'PR hors extrait',
          page: { to: 'pull', space: 'reviews' },
        },
      ]),
    );
  });
  let more = 5;
  await open(page, (b) => {
    b.desktop.requestsMore = more;
  }, true, true);

  const tab = page.locator('[data-tab="pr:personal:atelier/docs#99"]');
  await expect(tab).toBeVisible();
  await expect(tab).not.toContainText('Introuvable');
  await tab.click();
  const missing = page.locator('[data-part=missing-pull]');
  await expect(missing).toBeVisible();
  await expect(missing).not.toContainText('absente du dernier relevé');
  await expect(missing).toContainText('extrait partiel');
  await expect(page.getByRole('button', { name: /#99/ }).or(page.getByRole('link', { name: /#99/ })).first()).toBeVisible();

  // Once the list is complete again, it reports absence accurately.
  more = 0;
  await poll(page);
  await expect(missing).toContainText('absente du dernier relevé');
});

test('pageOf(reviews) never restores folds of one review sheet onto another', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.needsYou.questions = { items: [], more: 0 };
    b.prs!.requests = [
      { repo: 'atelier/docs', number: 42, title: 'Première review', author: 'Camille' },
      { repo: 'atelier/docs', number: 43, title: 'Seconde review', author: 'Nora' },
    ];
    b.desktop.history = {
      version: 1,
      epoch: 'demo',
      reset: false,
      total: 4,
      next: null,
      items: [
        attempt('a-new', 'atelier/docs', 42, '1111111111111111111111111111111111111111', '2026-12-12T09:05:00Z'),
        attempt('a-old', 'atelier/docs', 42, '0000000000000000000000000000000000000000', '2026-12-12T08:00:00Z'),
        attempt('b-new', 'atelier/docs', 43, '3333333333333333333333333333333333333333', '2026-12-12T09:05:00Z'),
        attempt('b-old', 'atelier/docs', 43, '2222222222222222222222222222222222222222', '2026-12-12T08:00:00Z'),
      ],
    };
  }, true, true);

  // Open review A (keep its disclosure closed) and review B (keep its disclosure closed),
  // so leaving B records folded <details> elements.
  await page.locator('[data-part=day]').getByRole('button', { name: /Première review/ }).click();
  const sheetA = page.locator('[data-part=sheet][data-pull="atelier/docs#42"]');
  await expect(sheetA).toBeVisible();
  const foldA = sheetA.locator('details', { hasText: 'Essais précédents' });
  await expect(foldA).not.toHaveAttribute('open', '');

  await today(page).click();
  await page.locator('[data-part=day]').getByRole('button', { name: /Seconde review/ }).click();
  const sheetB = page.locator('[data-part=sheet][data-pull="atelier/docs#43"]');
  await expect(sheetB).toBeVisible();
  const foldB = sheetB.locator('details', { hasText: 'Essais précédents' });
  await expect(foldB).not.toHaveAttribute('open', '');

  // Leave B -> open A -> unfold A -> switch back to B -> return to A.
  // With a section-wide pageOf('reviews'), B's saved folded list contains A's <details>
  // and silently folds A back closed when returning to B!
  const tabA = page.locator('[data-tab="pr:personal:atelier/docs#42"]');
  const tabB = page.locator('[data-tab="pr:personal:atelier/docs#43"]');
  await tabA.click();
  await expect(sheetA).toBeVisible();
  await foldA.locator('summary').click();
  await expect(foldA).toHaveAttribute('open', '');

  await tabB.click();
  await expect(sheetB).toBeVisible();
  await expect(foldB).not.toHaveAttribute('open', '');
  await expect(foldA).toHaveAttribute('open', '');

  await tabA.click();
  await expect(sheetA).toBeVisible();
  await expect(foldA).toHaveAttribute('open', '');
});

for (const dialogue of [true, false])
  test(`Older daemon without personalDetail (dialogue=${dialogue}) still opens a colleague review with its links`, { tag: '@flow' }, async ({ page }) => {
    await open(
      page,
      (b) => {
        b.needsYou.questions = { items: [], more: 0 };
        b.desktop.personalDetail = false;
        b.desktop.dialogue = dialogue;
        b.prs!.requests = [{ repo: 'atelier/docs', number: 42, title: 'Corriger les exemples', author: 'Camille' }];
      },
      true,
      true,
    );

    await page.locator('[data-part=day]').getByRole('button', { name: /Corriger les exemples/ }).click();
    const sheet = page.getByRole('region', { name: 'Détail de la review' });
    await expect(sheet).toBeVisible();
    await expect(sheet.getByRole('heading', { level: 1, name: 'Corriger les exemples' })).toBeVisible();
    await expect(sheet.getByText('Camille')).toBeVisible();
    await expect(sheet.getByRole('link', { name: /PR #42 sur GitHub/ })).toBeVisible();
    await expect(sheet.getByRole('link', { name: /Lire les fichiers de la PR 42 sur GitHub/ })).toBeVisible();
    await expect(sheet.getByRole('link', { name: /Relire #42 sur GitHub/ })).toBeVisible();
    await expect(sheet.getByText(/Aucune lecture disponible/)).toHaveCount(0);
  });
