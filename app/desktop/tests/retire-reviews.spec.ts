import { expect, test } from '@playwright/test';
import { here, open, otherViews, poll, today } from './rig';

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

test('With orders, Autres vues stays absent now that Usine is retired', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true }),
  });
  await expect(otherViews(page)).toHaveCount(0);
});

test('Tracked reviews stay folded with alerts surfaced in summary and history pagination', { tag: '@flow' }, async ({ page }) => {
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
  // Tracked reviews (both alerted and quiet) stay under Suivi des relectures with alerts surfaced in the closed summary.
  const folded = day.locator('[data-part=followed-reviews]');
  await expect(folded).toBeVisible();
  await expect(folded.locator('summary')).toContainText('1 alerte');
  await expect(folded.getByRole('button', { name: /#20\b/ })).toBeHidden();
  await folded.locator('summary').click();
  await expect(folded.locator('button[data-pull$="#19"]')).toBeVisible();
  await expect(folded.locator('button[data-pull$="#20"]')).toBeVisible();
  await expect(folded.getByText(/Historique partiel/)).toBeVisible();
  await folded.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __paged: number }).__paged)).toBeGreaterThanOrEqual(1);
  await expect(folded.locator('button[data-pull$="#21"]')).toBeVisible();

  // Opening a tracked review from the folded disclosure opens its sheet directly, and returning keeps the fold open.
  await folded.locator('button[data-pull$="#21"]').click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toContainText('atelier/archive');
  await today(page).click();
  await expect(folded.locator('button[data-pull$="#21"]')).toBeVisible();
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

test('B1 · loading older attempts never hides a failed review or removes an existing row', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  const iso = (min: number) => new Date(now - min * 60_000).toISOString();
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.watch = [];
      b.prs!.requests = [];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 3,
        items: [attempt('new', 'atelier/portail', 20, 'b'.repeat(40), iso(80))],
        next: { epoch: 'demo', at: iso(80), id: 'new' },
      };
    },
    true,
    true,
    { now, today: true },
  );
  await page.evaluate(
    (items) => {
      const win = window as unknown as { __TAURI_INTERNALS__: { invoke: (n: string, q: unknown) => Promise<unknown> } };
      const { invoke } = win.__TAURI_INTERNALS__;
      win.__TAURI_INTERNALS__.invoke = async (n, q) =>
        n === 'reviews' ? { version: 1, epoch: 'demo', reset: false, total: 3, items, next: null } : invoke(n, q);
    },
    [
      attempt('old', 'atelier/portail', 20, 'b'.repeat(40), iso(3000), { verdict: 'failed', state: 'failed' }),
      attempt('arch', 'atelier/portail', 21, 'b'.repeat(40), iso(4000), { verdict: 'failed', state: 'failed' }),
    ],
  );
  const day = page.locator('[data-part=day]');
  const fold = day.locator('[data-part=followed-reviews]');
  await fold.locator('summary').click();
  await expect(day.getByText(/#20\b/).first()).toBeVisible();
  await fold.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await expect(fold.getByRole('button', { name: 'Charger les anciens essais' })).toHaveCount(0);
  await expect(day.getByText(/#20\b/).first()).toBeVisible();
  await expect(day.getByText(/#21\b/).first()).toBeVisible();
});

test('M5 · unrequested review alerts stay visible without inflating pour toi count', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  const iso = (min: number) => new Date(now - min * 60_000).toISOString();
  await open(
    page,
    (b) => {
      for (const list of Object.values(b.needsYou)) {
        list.items = [];
        list.more = 0;
      }
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.watch = [];
      b.prs = { total: 0, read: 0, readAt: iso(2), groups: [], requests: [] };
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 10,
        next: null,
        items: Array.from({ length: 10 }, (_, i) =>
          attempt('old-' + i, 'atelier/portail', 100 + i, 'b'.repeat(40), iso(120 + i), {
            posted: false,
            verdict: 'commented',
            delivery: 'pending',
          }),
        ),
      };
    },
    true,
    true,
    { now, today: true },
  );
  await expect(page.locator('[data-part=day] h1')).toHaveText('Rien ne t’attend');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui rien pour toi');
  const fold = page.locator('[data-part=followed-reviews]');
  await expect(fold).toContainText(/10 alertes/);
  await fold.locator('summary').click();
  await expect(fold.locator('button[data-pull$="#100"]')).toContainText('Publication non confirmée');
});

for (const mode of ['scrolled-mouse', 'scrolled-touch', 'unscrolled-mouse', 'unscrolled-touch'] as const)
  test(`B2 · arriving reviews never move an aimed row in the fold (${mode})`, { tag: '@flow' }, async ({ page }) => {
    const now = Date.parse('2026-12-15T10:00:00Z');
    const iso = (min: number) => new Date(now - min * 60_000).toISOString();
    const scrolled = mode.startsWith('scrolled');
    const touch = mode.endsWith('touch');
    let more = 0;
    let extraReq = 0;
    await page.setViewportSize(scrolled ? { width: 1440, height: 700 } : { width: 1440, height: 960 });
    await open(
      page,
      (b) => {
        b.needsYou.questions = { items: [], more: 0 };
        b.desktop.missions = [];
        b.desktop.agents = [];
        b.desktop.watch = [];
        b.prs!.groups = [];
        b.prs!.requests = Array.from({ length: extraReq }, (_, i) => ({
          repo: 'atelier/docs',
          number: 500 + i,
          title: 'Nouvelle demande ' + i,
          author: 'Camille',
        }));
        const count = scrolled ? 20 : 3;
        b.desktop.history = {
          version: 1,
          epoch: 'demo',
          reset: false,
          total: count + more,
          next: null,
          items: [
            ...Array.from({ length: more }, (_, i) => attempt('n' + i, 'atelier/portail', 300 + i, 'b'.repeat(40), iso(1))),
            ...Array.from({ length: count }, (_, i) => attempt('q' + i, 'atelier/portail', 100 + i, 'b'.repeat(40), iso(60 + i))),
          ],
        };
      },
      true,
      true,
      { now, today: true },
    );
    const fold = page.locator('[data-part=followed-reviews]');
    await fold.locator('summary').click();
    const targetNum = scrolled ? 110 : 101;
    const row = fold.locator(`button[data-pull$="#${targetNum}"]`);
    if (scrolled) await row.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    const box = (await row.boundingBox())!;
    const at = { x: box.x + 60, y: box.y + box.height / 2 };
    if (touch) {
      await row.dispatchEvent('touchstart', {
        changedTouches: [{ identifier: 1, clientX: at.x, clientY: at.y }],
      });
      await expect(page.locator('[data-part=day]')).toHaveAttribute('data-hand');
    } else {
      await page.mouse.move(at.x, at.y);
    }
    more = 1;
    extraReq = 1;
    await poll(page);
    if (scrolled) await expect(fold.locator('button[data-pull$="#300"]')).toHaveCount(1);
    expect(Math.abs((await row.boundingBox())!.y - box.y)).toBeLessThanOrEqual(1);
    await page.mouse.click(at.x, at.y);
    await expect(here(page)).toContainText(`#${targetNum}`);
  });

test('M1 · a full page of 50 review requests announces au moins and the 50-request limit', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs!.groups = [];
      b.prs!.requests = Array.from({ length: 50 }, (_, i) => ({
        repo: 'atelier/docs',
        number: i + 1,
        title: `Demande ${i + 1}`,
        author: 'Camille',
      }));
    },
    true,
    true,
  );
  const day = page.locator('[data-part=day]');
  await expect(day.locator('h1')).toContainText(/^Au moins /);
  const fold = day.locator('[data-part=followed-reviews]');
  await expect(fold.locator('summary')).toContainText('limité à 50 demandes');
  await fold.locator('summary').click();
  await expect(fold).toContainText('Liste limitée aux 50 plus anciennes');
});

test('M3 · GitHub review outage surfaces first in closed fold even with quiet reviews', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = null;
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 1,
        next: null,
        items: [attempt('q1', 'atelier/portail', 41, 'a'.repeat(40), '2026-12-12T09:05:00Z')],
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await expect(fold.locator('summary')).toContainText(/demandes GitHub indisponibles.*1 PR suivie/);
});

test('L2 · tab and missing review sheet agree when only observations are partial', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([
        {
          id: 'pr:personal:atelier/docs#99',
          pr: 'personal:atelier/docs#99',
          name: 'PR partielle',
          page: { to: 'pull', space: 'reviews' },
        },
      ]),
    );
  });
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = [];
      b.desktop.requestsMore = 0;
      b.desktop.watchMore = 3;
    },
    true,
    true,
  );
  const tab = page.locator('[data-tab="pr:personal:atelier/docs#99"]');
  await expect(tab).toBeVisible();
  await expect(tab).not.toContainText('Introuvable');
  await tab.click();
  await expect(page.locator('[data-part=missing-pull]')).toContainText('extrait partiel');
});

test('L5 · fold avoids duplicate repo/number and uses singular count', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = [];
      b.desktop.watch = [];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 1,
        next: null,
        items: [attempt('q1', 'atelier/portail', 41, 'a'.repeat(40), '2026-12-12T09:05:00Z')],
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await fold.locator('summary').click();
  await expect(fold).toContainText('1 enregistrement conservé');
  await expect(fold).not.toContainText('1 enregistrements');
  const rowText = await fold.locator('button[data-pull="atelier/portail#41"]').innerText();
  expect((rowText.match(/atelier\/portail/g) ?? []).length).toBe(1);
  expect((rowText.match(/#41/g) ?? []).length).toBe(1);
});

test('L4 · fold caps quiet reviews at 25 with a button for the rest', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = [];
      b.desktop.watch = [];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 30,
        next: null,
        items: Array.from({ length: 30 }, (_, i) =>
          attempt('q' + i, 'atelier/portail', 100 + i, 'a'.repeat(40), `2026-12-12T09:${String(i % 60).padStart(2, '0')}:00Z`),
        ),
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await fold.locator('summary').click();
  await expect(fold.locator('button[data-pull]')).toHaveCount(25);
  await fold.getByRole('button', { name: 'Voir les 5 autres' }).click();
  await expect(fold.locator('button[data-pull]')).toHaveCount(30);
});

test('L6 · missing review sheet keeps inset and 44px link target on phone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  let present = true;
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = present ? [{ repo: 'atelier/docs', number: 99, title: 'PR disparue', author: 'Camille' }] : [];
    },
    true,
    true,
  );
  await page.locator('[data-part=day]').getByRole('button', { name: /PR disparue/ }).click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toBeVisible();
  present = false;
  await poll(page);
  const msg = page.locator('[data-part=missing-pull]');
  await expect(msg).toBeVisible();
  expect((await msg.boundingBox())!.x).toBeGreaterThanOrEqual(12);
  const link = page.getByRole('link', { name: /#99/ });
  expect((await link.boundingBox())!.height).toBeGreaterThanOrEqual(44);
});

test('M2 · search finds reviews by author and failure cause', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.requests = [{ repo: 'atelier/docs', number: 42, title: 'Corriger le guide', author: 'Camille' }];
      b.desktop.watch = [
        { repo: 'atelier/portail', number: 19, sha: 'a'.repeat(40), seenSha: 'a'.repeat(40), seenAt: '2026-12-12T09:00:00Z', updatedAt: null, state: 'failed' },
      ];
    },
    true,
    true,
  );
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  const input = search.getByRole('searchbox');
  await input.fill('Camille');
  await expect(search.getByRole('option', { name: /Corriger le guide/ }).first()).toBeVisible();
  await input.fill('Échec');
  await expect(search.getByRole('option', { name: /#19/ }).first()).toBeVisible();
  await search.getByRole('option', { name: /#19/ }).first().click();
  await expect(page.getByRole('region', { name: 'Détail de la review' })).toContainText('#19');
});

test('M4 · quiet review held by a finished agent remains findable in Suivi des relectures', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.prs!.groups = [];
      b.prs!.requests = [];
      b.desktop.watch = [];
      b.desktop.agents = [];
      b.desktop.missions = [
        {
          id: 'm-done',
          name: 'Tâche finie',
          fact: '',
          decisions: [],
          members: [
            {
              id: 't-done',
              slug: 'agent-fini',
              project: 'portail',
              state: 'done',
              stage: 'done',
              fact: 'Merged',
              note: null,
              generation: 'g-done',
              session: 's-done',
              wake: null,
              pane: null,
              activity: null,
              pr: { number: 88, state: 'MERGED', url: 'https://github.com/atelier/portail/pull/88' },
            },
          ],
        },
      ];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 1,
        next: null,
        items: [attempt('q88', 'atelier/portail', 88, 'a'.repeat(40), '2026-12-12T09:05:00Z')],
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await expect(fold).toBeVisible();
  await fold.locator('summary').click();
  await expect(fold.locator('button[data-pull="atelier/portail#88"]')).toBeVisible();
});

test('N3 · failed automatic review on an own PR in Sans toi and archive failures on shown PRs stay visible without double counting', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs = {
        total: 14,
        read: 14,
        readAt: '2026-12-12T09:05:00Z',
        requests: [],
        groups: [
          {
            key: 'waiting',
            items: Array.from({ length: 14 }, (_, i) => ({
              repo: 'atelier/web',
              number: 50 + i,
              title: `Attend ${i}`,
              fact: 'Awaiting review',
              head: 'c'.repeat(40),
              updatedAt: '2026-12-12T09:00:00Z',
              forYou: false,
            })),
          },
        ],
      };
      b.desktop.watch = [
        { repo: 'atelier/web', number: 63, sha: 'c'.repeat(40), seenSha: 'c'.repeat(40), seenAt: '2026-12-12T09:05:00Z', updatedAt: '2026-12-12T09:05:00Z', state: 'failed' },
      ];
      b.desktop.history = { version: 1, epoch: 'demo', reset: false, total: 0, items: [], next: null };
    },
    true,
    true,
  );
  const day = page.locator('[data-part=day]');
  await expect(day.locator('h1')).toHaveText('Un travail t’attend');
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui 1 pour toi');
  await expect(day.locator('[data-part=lead]')).toContainText(/Échec de la relecture/);
  const fold = page.locator('[data-part=followed-reviews]');
  await expect(fold).toBeVisible();
  await expect(fold.locator('summary')).toContainText('1 alerte');
  await fold.locator('summary').click();
  await expect(fold.locator('button[data-pull="atelier/web#63"]')).toContainText('Échec de la relecture');

  // Archive failures on already-shown own PR and requested PR stay visible in Suivi des relectures.
  const page2 = await page.context().newPage();
  await open(
    page2,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs = {
        total: 1,
        read: 1,
        readAt: '2026-12-12T09:05:00Z',
        requests: [{ repo: 'atelier/docs', number: 70, title: 'À relire', author: 'Camille' }],
        groups: [
          {
            key: 'feedback',
            items: [{ repo: 'atelier/web', number: 63, title: 'Mon changement', fact: 'Changes requested', head: 'c'.repeat(40), updatedAt: '2026-12-12T09:00:00Z', forYou: true }],
          },
        ],
      };
      b.desktop.watch = [];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 1,
        items: [attempt('x', 'atelier/portail', 20, 'b'.repeat(40), '2026-12-12T08:00:00Z')],
        next: { epoch: 'demo', at: '2026-12-12T08:00:00Z', id: 'x' },
      };
    },
    true,
    true,
  );
  await page2.evaluate((items) => {
    const t = (window as unknown as { __TAURI_INTERNALS__: { invoke: (n: string, q: unknown) => Promise<unknown> } }).__TAURI_INTERNALS__;
    const { invoke } = t;
    t.invoke = async (n: string, q: unknown) =>
      n === 'reviews' ? { version: 1, epoch: 'demo', reset: false, total: 3, items, next: null } : invoke(n, q);
  }, [
    { ...attempt('o1', 'atelier/web', 63, 'b'.repeat(40), '2026-12-12T07:30:00Z', { verdict: 'failed', state: 'failed' }) },
    { ...attempt('o2', 'atelier/docs', 70, 'b'.repeat(40), '2026-12-12T07:20:00Z', { verdict: 'failed', state: 'failed' }) },
  ]);
  const fold2 = page2.locator('[data-part=followed-reviews]');
  await fold2.locator('summary').click();
  await fold2.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await expect(fold2.locator('summary')).toContainText('2 alertes');
  await expect(fold2.locator('button[data-pull="atelier/web#63"]')).toContainText('Échec de la relecture');
  await expect(fold2.locator('button[data-pull="atelier/docs#70"]')).toContainText('Échec de la relecture');
  await expect(today(page2)).toHaveAccessibleName('Aujourd’hui 2 pour toi');
  await page2.close();
});

test('N2 · answering a scrolled decision never slides under mouse, typing, phone fold, or keyboard when works arrive below', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  let more = 0;
  await page.setViewportSize({ width: 390, height: 844 });
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = b.needsYou.questions.items.slice(0, 1);
      b.needsYou.questions.more = 0;
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.watch = [];
      b.prs = {
        total: more,
        read: more,
        readAt: '2026-12-12T09:05:00Z',
        requests: [],
        groups: more
          ? [{ key: 'merge', items: Array.from({ length: more }, (_, i) => ({ repo: 'atelier/web', number: 900 + i, title: `Arrivée ${i}`, fact: 'Ready to merge', head: 'c'.repeat(40), updatedAt: '2026-12-12T09:04:00Z', forYou: true })) }]
          : [],
      };
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 12,
        next: null,
        items: Array.from({ length: 12 }, (_, i) =>
          attempt('q' + i, 'atelier/portail', 100 + i, 'b'.repeat(40), `2026-12-12T08:${String(10 + i).padStart(2, '0')}:00Z`),
        ),
      };
    },
    true,
    true,
  );
  const day = page.locator('[data-part=day]');
  await page.locator('[data-part=followed-reviews] summary').click();
  const choice = day.locator('.choice-row').first();
  await day.locator('.choice-row').nth(1).click();
  await expect(choice.locator('input')).not.toBeChecked();
  /** The page glides to what was chosen, and takes its place back from who writes it meanwhile. */
  await expect(async () => {
    await day.evaluate((el) => (el.scrollTop = 60));
    await page.waitForTimeout(250);
    expect(await day.evaluate((el) => el.scrollTop)).toBe(60);
  }).toPass();
  await expect(day).not.toHaveAttribute('data-hand');
  const box = (await choice.boundingBox())!;
  const at = { x: box.x + 40, y: box.y + box.height / 2 };
  await page.mouse.move(at.x, at.y);
  more = 1;
  await poll(page);
  await expect(day.getByText('Arrivée 0').first()).toBeAttached();
  expect(Math.abs((await choice.boundingBox())!.y - box.y)).toBeLessThan(2);
  await page.mouse.click(at.x, at.y);
  await expect(choice.locator('input')).toBeChecked();

  // Phone with keyboard open (short viewport) while typing in free-text answer field: field stays in view.
  await day.locator('[data-option-other], .choice-row').last().click();
  const field = day.getByRole('textbox').first();
  await field.fill('Une réponse');
  await field.focus();
  /** The lower window brings the field back into view when it says so, which can come after the size is set. */
  const resized = await page.evaluateHandle(() => ({ said: new Promise<void>((said) => addEventListener('resize', () => said(), { once: true })) }));
  await page.setViewportSize({ width: 390, height: 430 });
  await resized.evaluate(({ said }) => said);
  /** The page brings the field back over the keyboard, which can come after the window has its new size. */
  await expect.poll(async () => (await field.boundingBox())!.y).toBeLessThan(215);
  const beforeY = (await field.boundingBox())!.y;
  more = 2;
  await poll(page);
  await expect(day.getByText('Arrivée 1').first()).toBeAttached();
  expect(Math.abs((await field.boundingBox())!.y - beforeY)).toBeLessThan(2);
  await expect(field).toBeInViewport();
});

test('A hand that reaches a row before the browser says that the fold is open still holds it', { tag: '@flow' }, async ({ page }) => {
  let more = 0;
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.watch = [];
      b.prs!.groups = [];
      b.prs!.requests = [];
      b.desktop.history = {
        version: 1, epoch: 'demo', reset: false, total: 3 + more, next: null,
        items: Array.from({ length: 3 + more }, (_, i) => attempt('q' + i, 'atelier/portail', 103 - more + i, 'b'.repeat(40), '2026-12-12T08:10:00Z')),
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await fold.evaluate((el) => {
    el.querySelector('summary')!.click();
    el.querySelector('[data-pull$="#104"]')!.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse' }));
  });
  await expect(fold).toHaveAttribute('open');
  more = 1;
  await poll(page);
  await expect(fold.getByRole('button', { name: '1 relecture de plus' })).toBeVisible();
  await expect(fold.locator('button[data-pull$="#102"]')).toHaveCount(0);
});

test('The closed fold stays under the pointer when a review comes over it', { tag: '@flow' }, async ({ page }) => {
  let more = 0;
  await page.setViewportSize({ width: 1440, height: 420 });
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.watch = [];
      b.prs!.groups = [];
      b.prs!.requests = Array.from({ length: 8 + more }, (_, i) => ({ repo: 'atelier/docs', number: 200 + i, title: `Demande ${i}`, author: 'Camille' }));
      b.desktop.history = {
        version: 1, epoch: 'demo', reset: false, total: 1, next: null,
        items: [attempt('q1', 'atelier/portail', 100, 'b'.repeat(40), '2026-12-12T08:10:00Z')],
      };
    },
    true,
    true,
  );
  const day = page.locator('[data-part=day]');
  const summary = page.locator('[data-part=followed-reviews] summary');
  await summary.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await expect.poll(() => day.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  const box = (await summary.boundingBox())!;
  await page.mouse.move(box.x + 60, box.y + box.height / 2);
  more = 2;
  await poll(page);
  await page.waitForTimeout(200);
  expect(Math.abs((await summary.boundingBox())!.y - box.y)).toBeLessThanOrEqual(1);
  await page.mouse.click(box.x + 60, box.y + box.height / 2);
  await expect(page.locator('[data-part=followed-reviews] button[data-pull="atelier/portail#100"]')).toBeVisible();
});

test('A row that a hand keeps on the day is not said again in the fold', { tag: '@flow' }, async ({ page }) => {
  let ready = true;
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.watch = [];
      b.prs!.requests = [];
      b.prs!.groups = [
        {
          key: 'merge',
          items: (ready ? [87, 88] : [87]).map((number) => ({ repo: 'atelier/portail', number, title: `Travail ${number}`, fact: 'Ready to merge', head: 'a'.repeat(40), updatedAt: '2026-12-12T09:04:00Z', forYou: true })),
        },
      ];
      b.desktop.history = {
        version: 1, epoch: 'demo', reset: false, total: 2, next: null,
        items: [88, 89].map((number) => attempt(`q${number}`, 'atelier/portail', number, 'a'.repeat(40), '2026-12-12T09:05:00Z')),
      };
    },
    true,
    true,
  );
  const fold = page.locator('[data-part=followed-reviews]');
  await fold.locator('summary').click();
  const again = fold.locator('button[data-pull="atelier/portail#88"]');
  await expect(fold.locator('button[data-pull="atelier/portail#89"]')).toBeVisible();
  await expect(again).toHaveCount(0);
  const row = page.locator('[data-part=works] .work').filter({ hasText: 'Travail 88' });
  await row.hover();
  await expect(page.locator('[data-part=day]')).toHaveAttribute('data-hand');
  ready = false;
  await poll(page);
  await expect(row).toBeVisible();
  await expect(again).toHaveCount(0);
  await page.mouse.move(2, 2);
  await expect(again).toBeVisible();
  await expect(row).toHaveCount(0);
});

test('M3 · 50-request cap agrees between headline and tab', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs!.groups = [];
      b.prs!.requests = Array.from({ length: 50 }, (_, i) => ({
        repo: 'atelier/docs',
        number: 200 + i,
        title: `Demande ${i}`,
        author: 'Camille',
      }));
    },
    true,
    true,
  );
  await expect(page.locator('[data-part=day] h1')).toHaveText(/^Au moins 50 travaux t’attendent/);
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui au moins 50 pour toi');
});

test('Search finds a tracked review by the word Slack when a run has a post or reactions', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  const iso = (min: number) => new Date(now - min * 60_000).toISOString();
  await open(
    page,
    (b) => {
      b.needsYou.questions = { items: [], more: 0 };
      b.desktop.watch = [];
      b.prs!.requests = [];
      b.desktop.history = {
        version: 1,
        epoch: 'demo',
        reset: false,
        total: 1,
        items: [attempt('slack-run', 'atelier/portail', 77, 'c'.repeat(40), iso(20)) as never],
        next: null,
      };
    },
    true,
    true,
  );
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Slack');
  await expect(search.getByRole('option', { name: /atelier\/portail.*#77|#77/ })).toBeVisible();
});
