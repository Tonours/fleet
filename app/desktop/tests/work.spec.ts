import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Attempt, HistoryKey, Watch } from '../src/desktop';
import { journal, open, poll, scrolls, visit } from './rig';

const day = (page: Page) => page.locator('[data-part=day]');
const followed = (page: Page) => page.locator('[data-part=followed-reviews]');
const reviewRegion = (page: Page) => page.locator('section[data-pull-space="reviews"]');
const reviewDetail = (page: Page) => page.getByRole('region', { name: 'Détail de la review' });
const sha = (c: string) => c.repeat(40);

/** One attempt per pull request number, all quiet unless told otherwise. */
async function openReviews(
  page: Page,
  rows: (Partial<Attempt> & { number: number })[],
  watch: Partial<Watch>[] = [],
  desktop = false,
  requests: { repo: string; number: number; title: string }[] = [],
  next: HistoryKey | null = null,
) {
  const rig = await open(page, (b) => {
    const d = b.desktop;
    const base = { ...d.history.items[2], state: 'resolved', verdict: 'approved', delivery: 'done' };
    d.history.items = rows.map((row, i) => ({ ...base, id: 'r' + i, head: sha('a'), ...row }));
    d.history.next = next;
    d.watch = watch.map((w) => ({
      repo: 'atelier/docs',
      number: 1,
      sha: sha('a'),
      seenSha: null,
      seenAt: null,
      updatedAt: null,
      state: 'done',
      ...w,
    }));
    b.prs!.requests = [...requests];
  }, desktop);
  const calls = journal(rig.chat);
  return { ...rig, calls };
}

/** Opens a review sheet by PR number from Aujourd’hui (or from folded Suivi des relectures when quiet). */
async function openSheet(page: Page, match: string | RegExp = /#1\b/) {
  const inDay = day(page).locator('[data-work] button', { hasText: match }).first();
  if (await inDay.isVisible().catch(() => false)) {
    await inDay.click();
    return;
  }
  const more = day(page).getByRole('button', { name: /\d+ autres/ });
  while (await more.count()) {
    await more.first().click();
    if (await inDay.isVisible().catch(() => false)) {
      await inDay.click();
      return;
    }
  }
  const fold = followed(page);
  if (!(await fold.evaluate((el) => el.hasAttribute('open')).catch(() => false))) {
    await fold.locator('summary').click();
  }
  await fold.getByRole('button', { name: match }).first().click();
}

const recent = '2030-01-02T00:00:00Z';
const older = '2030-01-01T00:00:00Z';
for (const [name, rows, watch, causes] of [
  ['unavailable reactions', [{ number: 1, delivery: 'unavailable' }], [], 'Réactions indisponibles'],
  ['two possible revisions', [{ number: 1, head: sha('b') }], [{}], 'Ordre inconnu'],
  ['a failed attempt', [{ number: 1, state: 'failed' }], [], 'Échec de la relecture'],
  ['a failed verdict', [{ number: 1, verdict: 'failed' }], [], 'Échec de la relecture'],
  ['a failed observation', [{ number: 1 }], [{ state: 'failed' }], 'Échec de la relecture'],
  [
    'two causes at once',
    [{ number: 1, delivery: 'unavailable', state: 'failed' }],
    [],
    'Échec de la relecture|Réactions indisponibles',
  ],
  [
    'an incident on an older revision',
    [
      { number: 1, at: recent },
      { number: 1, at: older, head: sha('b'), delivery: 'unavailable', state: 'failed' },
    ],
    [],
    undefined,
  ],
  ['nothing unusual', [{ number: 1 }], [], undefined],
] as [string, Parameters<typeof openReviews>[1], Partial<Watch>[], string | undefined][])
  test(
    `T17 · ${name} ${causes ? 'asks for a check' : 'stays followed'}`,
    { tag: '@flow' },
    async ({ page }) => {
      await openReviews(page, rows, watch);
      await expect(day(page).locator('[data-work] button', { hasText: /#1\b/ })).toHaveCount(0);
      await expect(followed(page)).toBeVisible();
      if (causes) {
        await expect(followed(page).locator('summary')).toContainText('1 alerte');
      } else {
        await expect(followed(page).locator('summary')).not.toContainText('alerte');
      }
      await openSheet(page, /#1\b/);
      const detail = reviewDetail(page);
      await expect(detail).toBeVisible();
      for (const cause of causes?.split('|') ?? []) {
        await expect(detail.locator('[data-tone]', { hasText: cause }).first()).toBeVisible();
      }
      if (!causes) {
        await expect(detail.locator('[data-part=outcome]').first().locator('[data-tone]')).toHaveCount(0);
      }
      if (causes === 'Ordre inconnu') {
        await expect(detail).toContainText('bbbbbbbbb');
        await expect(detail).toContainText('aaaaaaaaa');
      } else {
        await expect(detail).toContainText('aaaaaaaaa');
      }
    },
  );

test(
  'T17 · a request without any attempt is followed, incomplete data is told once',
  { tag: '@flow' },
  async ({ page }) => {
    await open(page, (b) => {
      const d = b.desktop;
      d.watchError = true;
      d.watchMore = 4;
      d.requestsMore = 3;
      d.history.items = [
        { ...d.history.items[0], repo: 'atelier/autre', delivery: 'unavailable' },
        { ...d.history.items[0], id: 'x', delivery: 'done' },
      ];
      b.prs!.requests = [
        { repo: 'atelier/docs', number: 42, title: 'Corriger les exemples', author: 'lea' },
        { repo: 'atelier/vide', number: 42 },
      ];
    });
    await expect(day(page).getByRole('button', { name: /Corriger les exemples/ })).toBeVisible();
    await expect(day(page).getByRole('button', { name: /vide #42/ })).toBeVisible();

    await followed(page).locator('summary').click();
    await expect(followed(page).locator('button[data-pull="atelier/autre#42"]')).toBeVisible();
    await expect(followed(page)).toContainText(
      'Relevé incomplet · Historique partiel · Observations indisponibles · 4 observations hors du relevé · 3 demandes hors du tableau de bord',
    );
    await expect(followed(page)).toContainText('4 enregistrements conservés');
    await expect(followed(page).getByRole('button', { name: 'Charger les anciens essais' })).toBeVisible();

    await day(page).getByRole('button', { name: /Corriger les exemples/ }).click();
    await expect(reviewDetail(page)).toContainText('Auteur de la PR : lea');
    await expect(reviewDetail(page)).toContainText('Une relecture t’est demandée.');
  },
);

for (const known of [true, false])
  test(
    `an unreachable GitHub is dated, ${known ? 'known' : 'unknown'}`,
    { tag: '@flow' },
    async ({ page }) => {
      await open(page, (b) => {
        b.prs = null;
        b.sources[0].readAt = known ? b.sources[0].readAt : null;
      });
      await followed(page).locator('summary').click();
      await expect(followed(page).locator('p', { hasText: /GitHub indisponible/ })).toContainText(
        known ? /Dernière lecture · \d{2}:\d{2}$/ : 'Dernière lecture · date inconnue',
      );
      await expect(followed(page).getByRole('button', { name: /essayer|charger le/ })).toHaveCount(0);
    },
  );

// --- G7: a coloured badge is an exception -------------------------------------

/** The ground, the ink and the icon of a word, named by the token that paints them. */
const badge = (word: Locator) =>
  word.evaluate((el) => {
    const probe = document.body.appendChild(document.createElement('i'));
    const paint = (token: string) => {
      probe.style.color = `var(--${token})`;
      return getComputedStyle(probe).color;
    };
    const { backgroundColor, color } = getComputedStyle(el);
    const named = (value: string, tokens: string[]) =>
      tokens.find((token) => paint(token) === value) ?? value;
    const found = {
      surface:
        backgroundColor === 'rgba(0, 0, 0, 0)'
          ? null
          : named(backgroundColor, ['secondary', 'warning', 'destructive', 'attention']),
      ink: named(color, ['foreground', 'muted-foreground', 'warning', 'destructive', 'attention']),
      icon: !!el.querySelector('svg'),
    };
    probe.remove();
    return found;
  });

test('G7 · an incident in a review sheet carries warning ink and an icon', { tag: '@flow' }, async ({ page }) => {
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }]);
  await openSheet(page, /#1\b/);
  expect(await badge(reviewDetail(page).locator('[data-part=outcome]').getByText('Réactions indisponibles', { exact: true }))).toEqual({
    surface: null,
    ink: 'warning',
    icon: true,
  });
});

const recorded = 'Envoi enregistré · présence du message à revérifier';
const unknownPost = 'Publication non confirmée';
const unavailable = 'Réactions indisponibles';
const failure = 'Échec de la relecture';
const cases: [string, Partial<Attempt>, string[], RegExp][] = [
  ['recorded', { delivery: 'unavailable' }, ['Approbation GitHub confirmée', recorded, unavailable], /non confirmée/],
  ['missing', { delivery: 'unavailable', posted: false }, [unknownPost, unavailable], /Envoi enregistré/],
  ['verifying', { verifying: true, posted: false, approved: false, verdict: null, delivery: 'pending' },
    ['Vérification en cours', unknownPost, 'Réactions en attente'], /Envoi enregistré|Approbation GitHub confirmée/],
  ['pending', { delivery: 'pending' }, ['Envoi enregistré', 'Réactions en attente'], /Vérification en cours/],
  ['done', { posted: false, approved: false, verdict: 'commented' },
    ['Commentaire', unknownPost, 'Traitement des réactions terminé'], /Envoi enregistré/],
  ['local', { delivery: null, posted: false }, ['Aucune publication Slack prévue'], /Réactions|Envoi enregistré/],
  ['unproven approval', { approved: false }, ['Aucune approbation confirmée'], /Approbation GitHub confirmée/],
  ['native', { attempts: 2, delivery: null, posted: false, approved: false, verdict: 'approve' },
    ['Avis local · Favorable'], /Slack|Réactions|Approbation GitHub confirmée/],
  ['failed', { delivery: 'unavailable', approved: false, verdict: 'failed' },
    [failure, recorded, unavailable], /Approbation GitHub confirmée/],
  ['failed verification', { state: 'failed', verifying: true, posted: false, approved: false, verdict: null, delivery: 'pending' },
    [failure, 'Vérification en cours', unknownPost], /Approbation GitHub confirmée/],
];

for (const width of [900, 1280]) {
  const wide = width > 1000;
  for (const [name, attempt, facts, absent] of cases) {
    test(`G3 · ${width} · ${name}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: wide ? 800 : 650 });
      const rig = await openReviews(page, [{ number: 1, ...attempt }],
        name === 'failed' ? [{ sha: sha('b') }] : [], true);
      const calls = rig.calls;
      await openSheet(page, /#1\b/);
      const panel = reviewDetail(page);
      const detail = panel.locator('[data-part=outcome]').first();
      await expect(detail).toBeVisible();
      for (const fact of facts) await expect(detail).toContainText(fact);
      await expect(detail).not.toContainText(absent);
      for (const [word, ink] of [[unavailable, 'warning'], [failure, 'destructive']]) {
        if (facts.includes(word))
          expect(await badge(detail.getByText(word, { exact: true }))).toMatchObject({ ink, icon: true });
      }
      if (facts.includes(unavailable) && !facts.includes(failure)) {
        await expect(panel.locator('.text-destructive')).toHaveCount(0);
      }
      if (attempt.attempts == null) await expect(detail.locator('time')).toContainText('Demande');
      await expect(panel).not.toContainText(/Incident Slack|Réactions livrées|Message Slack publié|renvo|réexpédi/i);
      expect(calls).toEqual([]);
    });
  }

  test(`G3 · ${width} · historical failure stays on its revision`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openReviews(page, [
      { number: 1, at: recent },
      { number: 1, at: older, head: sha('b'), delivery: 'unavailable', verdict: 'failed', approved: false },
    ], [], true);
    await expect(day(page).locator('[data-work] button', { hasText: /#1\b/ })).toHaveCount(0);
    await openSheet(page, /#1\b/);
    const panel = reviewDetail(page);
    await expect(panel.locator('[data-part=outcome]').first()).not.toContainText(/Échec|indisponibles/);
    await panel.getByText('Essais précédents').click();
    const old = panel.locator('[data-part=outcome]').last();
    for (const fact of [sha('b'), 'Ancienne révision', failure, recorded, unavailable])
      await expect(old).toContainText(fact);
  });

  test(`G3 · ${width} · repeated attempts stay compact without losing a failure or a Slack warning`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    await openReviews(page, [
      { number: 1, delivery: 'unavailable' },
      { number: 1, state: 'failed', approved: false, verdict: 'failed' },
      ...Array.from({ length: 10 }, () => ({ number: 1 })),
    ], [], true);
    await openSheet(page, /#1\b/);
    const panel = reviewDetail(page);
    await expect(panel).toContainText(failure);
    await expect(panel).toContainText(unavailable);
    await expect(panel.locator('[data-part=outcome]')).toHaveCount(12);
    await expect(panel.locator('[data-part=outcome]').filter({ hasText: recorded })).toHaveCount(1);
  });
}

test('I1 · review heading and thread state are independent of Slack reactions', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [{ number: 1, state: 'working', approved: false, verdict: 'commented', delivery: 'unavailable' }], [], true);
  await openSheet(page, /#1\b/);
  const detail = reviewDetail(page);
  // What the PR is, then where it stands, then what to do.
  await expect(detail.getByRole('heading', { level: 1 })).toHaveText('atelier/docs #1');
  await expect(detail.locator('[data-part=outcome]')).toContainText('Commentaire', { timeout: 1500 });
  await expect(detail.locator('[data-part=outcome]')).toContainText('Fil de travail · En cours');
  await expect(detail).toContainText('Vérifier la présence du message dans Slack');
  await expect(detail.getByText(/Vérifier la présence du message dans Slack/)).toHaveCount(1);
});

test('I1 · choosing another review shows it from its title, a poll does not move the reader', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: new Date('2026-07-13T10:00:00Z') });
  await page.setViewportSize({ width: 1280, height: 650 });
  await openReviews(
    page,
    [1, 2].flatMap((number) => Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const }))),
    [],
    true,
  );
  await openSheet(page, /#1\b/);
  const detail = reviewDetail(page);
  const title = detail.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('atelier/docs #1');
  const far = () => detail.evaluate((el) => (el.scrollTop = 850));
  expect(await far()).toBe(850);
  await page.clock.fastForward(5100);
  await expect.poll(() => detail.evaluate((el) => el.scrollTop)).toBe(850);
  await page.keyboard.press('Escape');
  await openSheet(page, /#2\b/);
  await expect(title).toHaveText('atelier/docs #2');
  await expect(title).toBeInViewport({ ratio: 1 });
  await far();
  await page.keyboard.press('Escape');
  await followed(page).locator('button[data-pull$="#1"]').press('Enter');
  await expect(title).toHaveText('atelier/docs #1');
});

test('I1 · a review searched from Aujourd’hui opens on its title', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 650 });
  await openReviews(
    page,
    Array.from({ length: 12 }, (_, n) => n + 1).flatMap((number) =>
      Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const })),
    ),
    [],
    true,
  );
  await openSheet(page, /#1\b/);
  const detail = reviewDetail(page);
  const title = detail.getByRole('heading', { level: 1 });
  await expect(title).toBeVisible();
  expect(await detail.evaluate((el) => (el.scrollTop = 850))).toBe(850);
  await visit(page, 'Aujourd’hui');
  for (const number of [12, 2]) {
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill(`atelier/docs #${number}`);
    await page.keyboard.press('Enter');
    await expect(title).toHaveText(`atelier/docs #${number}`);
    await expect(title).toBeFocused();
    await expect(title).toBeInViewport({ ratio: 1 });
    await detail.evaluate((el) => (el.scrollTop = 850));
  }
});

test('I1 · the review being read, searched from Aujourd’hui, keeps its place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 650 });
  await openReviews(
    page,
    [1, 2].flatMap((number) => Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const }))),
    [],
    true,
  );
  await openSheet(page, /#2\b/);
  const detail = reviewDetail(page);
  const title = detail.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('atelier/docs #2');
  expect(await detail.evaluate((el) => (el.scrollTop = 850))).toBe(850);
  await visit(page, 'Aujourd’hui');
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill('atelier/docs #2');
  await page.keyboard.press('Enter');
  await expect(title).toHaveText('atelier/docs #2');
  await expect.poll(() => detail.evaluate((el) => el.scrollTop)).toBe(850);
});

/** The owner reads a passage at that height, and the page knows it before the next reading. */
async function stands(passage: Locator, above: number) {
  const to = await passage.evaluate((el, above) => {
    const scroller = el.closest<HTMLElement>('[data-part=sheet]')!;
    return scroller.scrollTop + el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - above;
  }, above);
  await scrolls(passage.page().getByRole('region', { name: 'Détail de la review' }), to);
}

for (const away of [false, true])
  for (const [change, read, above] of [
    ['a longer title', 6, 40],
    ['a longer title just above', 13, 140],
    ['a longer note under the line', 13, -30],
    ['a longer title and one attempt less', 12, 200],
    ['a longer title and one attempt folded', 12, 200],
    ['a longer title in a rebuilt page', 13, 140],
  ] as const) {
    if (change.endsWith('rebuilt page') && !away) continue;
    test(`I1 · ${change} read ${away ? 'from Fleet' : 'meanwhile'} leaves the passage in place`, { tag: '@flow' }, async ({ page }) => {
      await page.clock.install();
      await page.setViewportSize({ width: 1024, height: 480 });
      const requests: { repo: string; number: number; title: string }[] = [];
      // The last attempt of the list is the first one shown.
      const rows: (Partial<Attempt> & { number: number; head: string })[] = Array.from({ length: 14 }, (_, i) => ({
        number: 1,
        id: 'attempt-' + i.toString(16),
        head: i.toString(16).repeat(40),
        note: 'Note.',
      }));
      await openReviews(page, rows, [], true, requests);
      await openSheet(page, /#1\b/);
      const detail = reviewDetail(page);
      const title = detail.locator('h1');
      const passage = detail.locator('[data-part=outcome]').filter({ hasText: rows[read].head });
      await expect(title).toHaveText('atelier/docs #1');
      await stands(passage, above);
      const place = () =>
        passage.evaluate((el) => Math.round(el.getBoundingClientRect().top - el.closest<HTMLElement>('[data-part=sheet]')!.getBoundingClientRect().top));
      expect(await place()).toBe(above);
      if (away) await visit(page, 'Aujourd’hui');
      if (change.endsWith('rebuilt page')) {
        await page.setViewportSize({ width: 900, height: 480 });
        await page.setViewportSize({ width: 1024, height: 480 });
      }
      const longer = 'Un titre bien plus long '.repeat(10).trim();
      if (change.includes('title')) requests.push({ repo: 'atelier/docs', number: 1, title: longer });
      else rows[read].note = 'Une ligne de plus. '.repeat(20).trim();
      if (change.endsWith('one attempt less')) rows.pop();
      if (change.endsWith('folded')) rows[13].at = '2020-01-01T00:00:00Z';
      await page.clock.fastForward(5100);
      if (away) await page.locator('nav [data-tab^="pr:"]').click();
      if (change.includes('title')) await expect(title).toHaveText(longer);
      else await expect(passage).toContainText(rows[read].note!);
      await expect(passage).toBeInViewport();
      // What leaves the list above it still moves the passage, but not out of sight.
      if (change.includes('one attempt')) return;
      await expect.poll(async () => Math.abs((await place()) - above)).toBeLessThanOrEqual(1);
    });
  }

test('I1 · an older attempt read again leaves the passage in place', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  await page.setViewportSize({ width: 1024, height: 480 });
  const rows = Array.from({ length: 14 }, (_, i) => ({
    number: 1,
    id: 'attempt-' + i,
    state: i ? 'resolved' : 'failed',
    note: 'Note ' + i + '.',
  }));
  await openReviews(page, rows, [], true, [], { epoch: 'demo', at: '2020-01-02T00:00:00Z', id: 'last' });
  // The daemon keeps answering the same older attempt, whose reactions end up lost.
  await page.evaluate(
    (item) => {
      const native = window as unknown as {
        older: { delivery: string; reads: number };
        __TAURI_INTERNALS__: { invoke: (name: string, query: unknown) => Promise<unknown> };
      };
      const { invoke } = native.__TAURI_INTERNALS__;
      native.older = { delivery: 'pending', reads: 0 };
      native.__TAURI_INTERNALS__.invoke = async (name, query) => {
        if (name !== 'reviews') return invoke(name, query);
        native.older.reads++;
        return { version: 1, epoch: 'demo', reset: false, next: null, total: 15, items: [{ ...item, delivery: native.older.delivery }] };
      };
    },
    {
      id: 'older', repo: 'atelier/docs', number: 1, head: sha('a'), at: '2020-01-01T00:00:00Z', state: 'resolved',
      attempts: null, note: null, verdict: 'approved', approved: false, posted: true, verifying: false,
    },
  );
  await followed(page).locator('summary').click();
  await page.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await openSheet(page, /#1\b/);
  const detail = reviewDetail(page);
  await expect(detail.locator('[data-part=outcome]')).toHaveCount(15);
  const passage = detail.locator('[data-part=outcome]').filter({ hasText: 'Note 6.' });
  const place = () =>
    passage.evaluate((el) => Math.round(el.getBoundingClientRect().top - el.closest<HTMLElement>('[data-part=sheet]')!.getBoundingClientRect().top));
  await stands(passage, 100);
  expect(await place()).toBe(100);
  await page.evaluate(() => {
    (window as unknown as { older: { delivery: string } }).older.delivery = 'unavailable';
  });
  await page.clock.fastForward(5100);
  await expect(detail.getByText('Vérifier la présence du message dans Slack.')).toHaveCount(1);
  expect(Math.abs((await place()) - 100)).toBeLessThanOrEqual(1);
});

for (const width of [900, 1280])
  test(`I1 · ${width} · a review requested without a title is named by its PR`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    await open(
      page,
      (b) => {
        b.prs!.requests = [{ repo: 'atelier/app', number: 7, title: '' }];
      },
      true,
    );
    await openSheet(page, /#7\b/);
    await expect(reviewDetail(page).getByRole('heading', { level: 1 })).toHaveText('atelier/app #7');
  });

for (const width of [900, 1280]) {
  test(`I1 · ${width} · distinguish disagreement from a shared review verdict`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    const requested = { approved: false, verdict: 'changes-requested' };
    await openReviews(page, [{ number: 1 }, { number: 1, ...requested }, { number: 2, ...requested }, { number: 2, ...requested }], [], true);
    await followed(page).locator('summary').click();
    const rows = followed(page).locator('button[data-pull]');
    await expect(rows.filter({ hasText: '#1' })).toContainText('Avis divergents', { timeout: 1500 });
    await expect(rows.filter({ hasText: '#2' })).toContainText('Modifications demandées');
  });
}

test('I1 · matching local and reported opinions do not conflict just because their provenance differs', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [
    { number: 1, approved: false, verdict: 'request-changes', attempts: 2, delivery: null, posted: false },
    { number: 1, approved: false, verdict: 'changes-requested' },
  ], [], true);
  await followed(page).locator('summary').click();
  const row = followed(page).locator('button[data-pull]').first();
  await expect(row).toContainText('GitHub · Avis rapporté · Modifications demandées', { timeout: 1500 });
  await expect(row).not.toContainText('Avis divergents');
});

for (const width of [900, 1280]) {
  test(`I3 · verification and incomplete readings stay distinct at ${width}px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await open(page, b => {
      b.needsYou.questions.items = [{ ...b.needsYou.questions.items[0], actionable: false }];
      b.prs = null;
      b.desktop.watchError = true;
    }, true, true);
    const verification = page.locator('[data-part=readonly-decision]').getByText('Tu ne peux pas y répondre d’ici.');
    await expect.soft(verification).toHaveAttribute('data-tone', 'warning', { timeout: 1000 });
    await followed(page).locator('summary').click();
    for (const text of [/^Demandes GitHub indisponibles/, /^Relevé incomplet · Historique/]) {
      await expect(followed(page).getByText(text)).toHaveCSS('font-size', '14px');
    }
  });
}

test('T1 · review sheet preserves the first detail across reordered readings and never substitutes a neighbour', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rows = [{ number: 2, at: older, delivery: 'done' }, { number: 1, at: recent, delivery: 'done' }];
  const rig = await openReviews(page, rows, [], true);
  await openSheet(page, /#1\b/);
  const panel = reviewRegion(page);
  const detail = reviewDetail(page);
  const pull = detail.getByRole('heading', { level: 1 });
  await expect(pull).toHaveText(/#1$/);
  rows[0].delivery = 'unavailable';
  await rig.refresh();
  await expect(pull).toHaveText(/#1$/);
  rows.pop();
  await rig.refresh();
  await expect(panel.getByRole('status')).toContainText('absente du dernier relevé');
  await expect(detail).toHaveCount(0);
  await panel.getByRole('button', { name: 'Retour à Aujourd’hui' }).click();
  await openSheet(page, /#2\b/);
  await expect(pull).toHaveText(/#2$/);
  rows.pop();
  await rig.refresh();
  await expect(panel.getByText(/absente du dernier relevé/)).toBeVisible();
});

test('T1 · review sheet gives the same Slack instruction without a resend', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }], [], false);
  await openSheet(page, /#1\b/);
  await expect(reviewDetail(page).getByText('Vérifier la présence du message dans Slack.')).toBeVisible();
});

test('T1 continuity · an unconfirmed Slack publication never reads as clear', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [{ number: 1, posted: false, approved: false, verdict: 'commented' }], [], true);
  await openSheet(page, /#1\b/);
  const detail = reviewDetail(page);
  await expect(detail).toContainText('Publication non confirmée');
  await expect(detail).not.toContainText('Aucune alerte dans ce relevé');
  await expect(detail).toContainText('Vérifier la présence du message dans Slack.');
});

test('A review that arrives above leaves the row under the eyes where it is', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 500 });
  let more = 0;
  const req = (number: number, title: string) => ({ repo: 'atelier/site', number, title, author: 'camille' });
  await open(
    page,
    (board) => {
      board.desktop.personalDetail = true;
      board.prs!.requests = [...Array.from({ length: more }, (_, i) => req(900 + i, `Nouvelle ${i}`)), ...Array.from({ length: 30 }, (_, i) => req(100 + i, `Page ${i}`))];
    },
    true,
    false,
    { now: Date.parse('2026-12-15T10:00:00Z'), today: true },
  );
  const list = day(page);
  await list.getByRole('region', { name: 'Relectures' }).getByRole('button', { name: /\d+ autres/ }).click();
  const row = list.getByRole('button', { name: /Page 12\b/ });
  await row.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await page.mouse.move(0, 0);
  await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await expect(list).not.toHaveAttribute('data-hand');
  const before = (await row.boundingBox())!.y;
  more = 6;
  await poll(page);
  await expect(list.getByRole('button', { name: /Nouvelle 0\b/ })).toBeAttached();
  expect(Math.abs((await row.boundingBox())!.y - before)).toBeLessThan(2);
});
