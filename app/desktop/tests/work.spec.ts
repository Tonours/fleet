import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Attempt, HistoryKey, Watch } from '../src/desktop';
import { journal, open, poll, visit } from './rig';

const own = (page: Page) => page.getByRole('region', { name: 'Mes PR' });

/** Text of the space rows in order: headings, then the first words of each line. */
const outline = (page: Page, name: string) =>
  page
    .getByRole('region', { name })
    .evaluate((section) =>
      [section.querySelector('h1')!, ...section.querySelector('[data-part=feed-column]')!.children].map(
        (el) => el.querySelector('h2, strong')?.textContent ?? el.textContent!.trim(),
      ),
    );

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
  await page.keyboard.press('0');
  await page.getByRole('textbox', { name: 'Message au Chief' }).pressSequentially('hh');
  await page.keyboard.press('Escape');
  await visit(page, 'Mes PR');
  await expect(box).toBeChecked();
  await page.keyboard.press('h');
  await expect(box).not.toBeChecked();
});

const reviews = (page: Page) => page.getByRole('region', { name: 'Reviews' });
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
  if (desktop) await visit(page, 'Reviews');
  else await page.keyboard.press('r');
  return { ...rig, calls };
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
      const row = reviews(page).locator('summary').first();
      await expect(reviews(page).getByRole('heading', { level: 2 })).toHaveText([
        causes ? 'À vérifier' : 'Suivies par Fleet',
        'Historique',
      ]);
      await expect(row.locator('[data-tone]')).toHaveText(causes?.split('|') ?? []);
      await expect(row).toContainText(
        causes === 'Ordre inconnu' ? /bbbbbbbbb.* \/ aaaaaaaaa$/ : 'Révision observée',
      );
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
    await page.keyboard.press('r');
    expect(await outline(page, 'Reviews')).toEqual([
      'Reviews',
      'PR de tes collègues',
      '2 demandes parmi les 50 plus anciennes',
      'Relevé incomplet · Historique partiel · Observations indisponibles · 4 observations hors du relevé · 3 demandes hors du tableau de bord',
      ...['À vérifier', 'atelier/autre #42'],
      ...['Suivies par Fleet', 'Corriger les exemples', 'atelier/vide #42'],
      ...['Historique', '4 enregistrements conservés', 'Charger les anciens essais'],
    ]);
    await expect(reviews(page).getByText('atelier/docs #42')).toBeVisible();
    await expect(reviews(page).locator('summary').last()).toContainText('Révision inconnue');
    await reviews(page).getByText('Corriger les exemples').click();
    await expect(reviews(page).getByText('Review demandée · Auteur de la PR · lea')).toBeVisible();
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
      for (const [key, space] of [
        ['r', reviews(page)],
        ['p', own(page)],
      ] as const) {
        await page.keyboard.press(key);
        await expect(space.getByText(/GitHub indisponible/)).toContainText(
          known ? /Dernière lecture · \d{2}:\d{2}$/ : 'Dernière lecture · date inconnue',
        );
        await expect(space.getByRole('button', { name: /essayer|charger le/ })).toHaveCount(0);
      }
    },
  );

test('a full page of requests says it is limited', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    b.prs!.requests = Array.from({ length: 50 }, (_, i) => ({ repo: 'atelier/lot', number: i + 1 }));
  });
  await page.keyboard.press('r');
  await expect(reviews(page).getByText('50+ demandes · liste limitée aux 50 plus anciennes')).toBeVisible();
  await expect(reviews(page).locator('summary').filter({ hasText: 'atelier/lot' })).toHaveCount(50);
});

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

test('G7 · a pull request for you is neutral, an incident is not', { tag: '@flow' }, async ({ page }) => {
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }]);
  expect(await badge(reviews(page).locator('summary').getByText('Réactions indisponibles', { exact: true }))).toEqual({
    surface: null,
    ink: 'warning',
    icon: true,
  });
  await page.keyboard.press('p');
  expect(await badge(own(page).getByText('Pour toi', { exact: true }).first())).toEqual({
    surface: null,
    ink: 'foreground',
    icon: false,
  });
});

for (const dialog of [false, true]) {
  test(`a clock-only poll anchors later PR groups as an earlier row expires (dialog: ${dialog})`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const now = Date.parse('2026-03-10T12:00:00Z');
    let elapsed = 0;
    await open(page, (board) => {
      board.desktop.proofs = dialog;
      board.desktop.personalDetail = false;
      board.at = new Date(now + elapsed).toISOString();
      const group = board.prs!.groups![0];
      const rows = Array.from({ length: 16 }, (_, number) => ({
        ...group.items[0], number, updatedAt: new Date(now).toISOString(),
      }));
      rows[0].updatedAt = new Date(now - 3600000).toISOString();
      board.prs!.groups = [
        { ...group, key: 'waiting', items: rows.slice(0, 6) },
        { ...group, key: 'progress', items: rows.slice(6) },
      ];
    }, true, true, { now });
    await page.keyboard.press('p');
    await page.keyboard.press('h');
    const list = own(page);
    await expect(list.locator('summary')).toHaveCount(16);
    const later = page.locator('[aria-label="Mes PR"] section[data-anchor]').last();
    if (dialog) {
      await later.locator('summary').first().click();
      await later.getByRole('button', { name: 'Voir le résultat' }).click();
      await expect(page.getByRole('dialog')).toBeVisible();
    }
    await later.evaluate(el => el.scrollIntoView());
    const top = () => later.evaluate(el => el.getBoundingClientRect().top);
    const before = await top();
    elapsed = 5000;
    await page.clock.fastForward(elapsed);
    await expect(page.locator('[aria-label="Mes PR"] summary')).toHaveCount(15, { timeout: 1500 });
    if (dialog) {
      await page.keyboard.press('Escape');
      await expect(page.getByRole('dialog')).toHaveCount(0);
    }
    expect(await top()).toBeCloseTo(before, 0);
  });
}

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
      const panel = reviews(page);
      const row = panel.locator('button[data-item]').first();
      await expect(row).toBeVisible();
      for (const fact of facts) await expect(row).toContainText(fact);
      await expect(row).not.toContainText(absent);
      for (const [word, ink] of [[unavailable, 'warning'], [failure, 'destructive']]) {
        if (facts.includes(word))
          expect(await badge(row.getByText(word, { exact: true }))).toMatchObject({ ink, icon: true });
      }
      if (facts.includes(unavailable)) {
        await expect(panel.getByRole('heading', { name: 'À vérifier', exact: true })).toBeVisible();
        if (!facts.includes(failure)) await expect(panel.locator('.text-destructive')).toHaveCount(0);
      }
      if (name === 'failed') await expect(row).toContainText('Ordre inconnu');
      await row.click();
      const detail = panel.locator('[data-part=outcome]').first();
      await expect(detail).toBeVisible();
      for (const fact of facts) await expect(detail).toContainText(fact);
      await expect(detail).not.toContainText(absent);
      for (const [word, ink] of [[unavailable, 'warning'], [failure, 'destructive']]) {
        if (facts.includes(word))
          expect(await badge(detail.getByText(word, { exact: true }))).toMatchObject({ ink, icon: true });
      }
      if (attempt.attempts == null) await expect(detail.locator('time')).toContainText('Demande');
      await expect(panel).not.toContainText(/Incident Slack|Réactions livrées|Message Slack publié|renvo|réexpédi/i);
      expect(calls).toEqual([{ read: { space: 'reviews', mark: false, cursor: expect.any(Object) } }]);
    });
  }

  test(`G3 · ${width} · attention filter retains recorded sends with unavailable reactions`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    const rig = await openReviews(page, [
      { number: 1, delivery: 'unavailable' },
      ...Array.from({ length: 6 }, (_, index) => ({ number: index + 2 })),
    ], [], true);
    const panel = reviews(page);
    const chosen = panel.getByRole('button', { name: 'À vérifier (1)' });
    await chosen.click();
    const rows = panel.locator('button[data-item]');
    await expect(rows).toHaveCount(1);
    await expect(rows).toContainText(recorded);
    await expect(rows).toContainText(unavailable);
    // The system can draw its own colours: a line says then which half is chosen.
    await page.emulateMedia({ forcedColors: 'active' });
    await expect(chosen).toHaveCSS('text-decoration-line', 'underline');
    await expect(panel.getByRole('button', { name: 'Toutes (7)' })).toHaveCSS('text-decoration-line', 'none');
    expect(rig.calls).toEqual([{ read: { space: 'reviews', mark: false, cursor: expect.any(Object) } }]);
  });

  test(`G3 · ${width} · historical failure stays on its revision`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openReviews(page, [
      { number: 1, at: recent },
      { number: 1, at: older, head: sha('b'), delivery: 'unavailable', verdict: 'failed', approved: false },
    ], [], true);
    const panel = reviews(page);
    await expect(panel.getByRole('heading', { name: 'À vérifier' })).toHaveCount(0);
    await panel.locator('button[data-item]').first().click();
    await expect(panel.locator('[data-part=outcome]').first()).not.toContainText(/Échec|indisponibles/);
    await panel.getByText('Essais précédents').click();
    const old = panel.locator('[data-part=outcome]').last();
    for (const fact of [sha('b'), 'Ancienne révision', failure, recorded, unavailable])
      await expect(old).toContainText(fact);
  });
}

for (const width of [900, 1280]) {
  test(`G3 · ${width} · Slack filter finds the current warning and ignores old attempts`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openReviews(page, [
      { number: 1, delivery: 'unavailable' },
      { number: 2, at: older, head: sha('b'), delivery: 'unavailable' },
      ...Array.from({ length: 6 }, (_, index) => ({ number: index + 2, at: recent })),
    ], [], true);
    const panel = reviews(page);
    await panel.getByRole('searchbox').fill('slack indisponibles');
    const rows = panel.locator('button[data-item]');
    await expect(rows).toHaveCount(1);
    await expect(rows).toContainText(unavailable);
  });

  test(`G3 · ${width} · repeated attempts stay compact without losing a failure or a Slack warning`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    await openReviews(page, [
      { number: 1, delivery: 'unavailable' },
      { number: 1, state: 'failed', approved: false, verdict: 'failed' },
      ...Array.from({ length: 10 }, () => ({ number: 1 })),
    ], [], true);
    const panel = reviews(page);
    const row = panel.locator('button[data-item]').first();
    await expect(row).toContainText(failure);
    await expect(row).toContainText(unavailable);
    expect((await row.boundingBox())!.height).toBeLessThan(200);
    await expect(row).toContainText('12 essais');
    await row.click();
    await expect(panel.locator('[data-part=outcome]')).toHaveCount(12);
    await expect(panel.locator('[data-part=outcome]').filter({ hasText: recorded })).toHaveCount(1);
  });
}

test('G3 · the wide filter never leaves an unrelated PR visible for an empty result', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, Array.from({ length: 7 }, (_, index) => ({ number: index + 1 })), [], true);
  const panel = reviews(page);
  const input = panel.getByRole('searchbox');
  await expect(panel.locator('button[data-item]')).toHaveCount(7);
  await input.fill('aucune-correspondance');
  await expect(panel.getByText('Aucune review ne correspond à ce filtre.')).toBeVisible();
  await expect(panel.locator('button[data-item]')).toHaveCount(0);
  await expect(panel.getByRole('region', { name: 'Détail de la review' })).toHaveCount(0);
  await input.clear();
  await expect(panel.locator('button[data-item]')).toHaveCount(7);
});

test('I1 · review heading and thread state are independent of Slack reactions', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [{ number: 1, state: 'working', approved: false, verdict: 'commented', delivery: 'unavailable' }], [], true);
  const panel = reviews(page);
  await panel.locator('button[data-item]').first().click();
  const detail = panel.getByRole('region', { name: 'Détail de la review' });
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
  const panel = reviews(page);
  await panel.locator('button[data-item]').filter({ hasText: '#1' }).click();
  const detail = panel.getByRole('region', { name: 'Détail de la review' });
  const title = detail.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('atelier/docs #1');
  const far = () => detail.evaluate((el) => (el.scrollTop = 850));
  expect(await far()).toBe(850);
  await page.clock.fastForward(5100);
  await expect.poll(() => detail.evaluate((el) => el.scrollTop)).toBe(850);
  await detail.locator('[data-part=up]').click();
  await panel.locator('button[data-item]').filter({ hasText: '#2' }).click();
  await expect(title).toHaveText('atelier/docs #2');
  await expect(title).toBeInViewport({ ratio: 1 });
  await far();
  await detail.locator('[data-part=up]').click();
  await panel.locator('button[data-item]').filter({ hasText: '#1' }).press('Enter');
  await expect(title).toHaveText('atelier/docs #1');
  await expect(title).toBeInViewport({ ratio: 1 });
});

for (const from of ['Reviews', 'Aujourd’hui'] as const)
  test(`I1 · a review searched from ${from} opens on its title`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 650 });
    await openReviews(
      page,
      Array.from({ length: 12 }, (_, n) => n + 1).flatMap((number) =>
        Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const })),
      ),
      [],
      true,
    );
    const panel = reviews(page);
    await panel.locator('button[data-item]').first().click();
    const detail = panel.getByRole('region', { name: 'Détail de la review' });
    const title = detail.getByRole('heading', { level: 1 });
    await expect(title).toBeVisible();
    expect(await detail.evaluate((el) => (el.scrollTop = 850))).toBe(850);
    if (from !== 'Reviews') await visit(page, from);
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

test('I1 · filtering to another review shows it from its title', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 650 });
  await openReviews(
    page,
    Array.from({ length: 8 }, (_, n) => n + 1).flatMap((number) =>
      Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const })),
    ),
    [],
    true,
  );
  const panel = reviews(page);
  const filter = panel.getByRole('searchbox', { name: 'Filtrer les reviews' });
  await filter.click();
  await filter.fill('#8');
  await expect(panel.locator('button[data-item]')).toHaveCount(1);
  await panel.locator('button[data-item]').first().click();
  const detail = panel.getByRole('region', { name: 'Détail de la review' });
  const title = detail.getByRole('heading', { level: 1 });
  await expect(title).toHaveText('atelier/docs #8');
  expect(await detail.evaluate((el) => (el.scrollTop = 850))).toBe(850);
  await detail.locator('[data-part=up]').click();
  await expect(filter).toHaveValue('#8');
  await expect(panel.locator('button[data-item]')).toHaveCount(1);
  await filter.fill('#3');
  await expect(filter).toBeFocused();
  await panel.locator('button[data-item]').first().click();
  await expect(title).toHaveText('atelier/docs #3');
  await expect(title).toBeInViewport({ ratio: 1 });
});

for (const from of ['Reviews', 'Aujourd’hui'] as const)
  test(`I1 · the review being read, searched from ${from}, keeps its place`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 650 });
    await openReviews(
      page,
      [1, 2].flatMap((number) => Array.from({ length: 14 }, () => ({ number, delivery: 'unavailable' as const }))),
      [],
      true,
    );
    const panel = reviews(page);
    const row = panel.locator('button[data-item]').filter({ hasText: '#2' });
    await row.click();
    const detail = panel.getByRole('region', { name: 'Détail de la review' });
    const title = detail.getByRole('heading', { level: 1 });
    await expect(title).toHaveText('atelier/docs #2');
    expect(await detail.evaluate((el) => (el.scrollTop = 850))).toBe(850);
    if (from !== 'Reviews') await visit(page, from);
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox', { name: 'Rechercher une destination' }).fill('atelier/docs #2');
    await page.keyboard.press('Enter');
    await expect(title).toHaveText('atelier/docs #2');
    await expect.poll(() => detail.evaluate((el) => el.scrollTop)).toBe(850);
  });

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
      await reviews(page).locator('button[data-item]').click();
      const detail = page.getByRole('region', { name: 'Détail de la review' });
      const title = detail.locator('h1');
      const passage = detail.locator('[data-part=outcome]').filter({ hasText: rows[read].head });
      await expect(title).toHaveText('atelier/docs #1');
      /** The page learns where it stands from the event of its scroll, one frame later: the reading comes after it. */
      await passage.evaluate((el, above) => {
        const scroller = el.closest<HTMLElement>('[data-part=sheet]')!;
        const told = new Promise((done) => scroller.addEventListener('scroll', done, { once: true }));
        scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - above;
        return told;
      }, above);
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
  await page.getByRole('button', { name: 'Charger les anciens essais' }).click();
  await reviews(page).locator('button[data-item]').first().click();
  const detail = page.getByRole('region', { name: 'Détail de la review' });
  await expect(detail.locator('[data-part=outcome]')).toHaveCount(15);
  const passage = detail.locator('[data-part=outcome]').filter({ hasText: 'Note 6.' });
  const place = () =>
    passage.evaluate((el) => Math.round(el.getBoundingClientRect().top - el.closest<HTMLElement>('[data-part=sheet]')!.getBoundingClientRect().top));
  await passage.evaluate((el) => {
    const scroller = el.closest<HTMLElement>('[data-part=sheet]')!;
    scroller.scrollTop += el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - 100;
  });
  expect(await place()).toBe(100);
  await page.evaluate(() => {
    (window as unknown as { older: { delivery: string } }).older.delivery = 'unavailable';
  });
  await page.clock.fastForward(5100);
  await expect(detail.getByText('Vérifier la présence du message dans Slack.')).toHaveCount(1);
  expect(Math.abs((await place()) - 100)).toBeLessThanOrEqual(1);
});

test('I1 · leaving after another review was opened gives its row the focus back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 650 });
  await openReviews(page, Array.from({ length: 12 }, (_, n) => ({ number: n + 1 })), [], true);
  const rows = reviews(page).locator('button[data-item]');
  await rows.nth(9).focus();
  await page.keyboard.press('j');
  await expect(rows.nth(10)).toBeFocused();
  await page.keyboard.press('0');
  await page.keyboard.press('r');
  await expect(rows.nth(10)).toBeFocused();
  const openedNumber = (await rows.nth(10).textContent())!.match(/#\d+/)![0];
  await page.keyboard.press('Enter');
  await expect(page.getByRole('region', { name: 'Détail de la review' }).getByRole('heading', { level: 1 })).toHaveText(`atelier/docs ${openedNumber}`);
  await page.keyboard.press('Escape');
  await expect(rows.nth(10)).toBeFocused();
  await visit(page, 'Aujourd’hui');
  await visit(page, 'Reviews');
  await expect(rows.nth(10)).toBeFocused();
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
    await visit(page, 'Reviews');
    await reviews(page).locator('button[data-item]').filter({ hasText: '#7' }).click();
    await expect(reviews(page).getByRole('region', { name: 'Détail de la review' }).getByRole('heading', { level: 1 })).toHaveText('atelier/app #7');
  });

for (const width of [900, 1280]) {
  test(`I1 · ${width} · distinguish disagreement from a shared review verdict`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 650 });
    const requested = { approved: false, verdict: 'changes-requested' };
    await openReviews(page, [{ number: 1 }, { number: 1, ...requested }, { number: 2, ...requested }, { number: 2, ...requested }], [], true);
    const rows = reviews(page).locator('button[data-item]');
    await expect(rows.filter({ hasText: '#1' })).toContainText('Avis divergents', { timeout: 1500 });
    await expect(rows.filter({ hasText: '#2' })).toContainText('Modifications demandées');
  });
}

test('I1 · expanded compact review shows a single visible set of facts', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }], [], false);
  const panel = reviews(page);
  const row = panel.locator('summary').first();
  await expect(row.getByText(unavailable)).toBeVisible();
  await row.press('Enter');
  await expect(panel.getByText(unavailable).filter({ visible: true })).toHaveCount(1, { timeout: 1500 });
  await expect(panel.locator('[data-part=outcome]').getByText(unavailable)).toBeVisible();
  await row.press('Enter');
  await expect(row.getByText(unavailable)).toBeVisible();
});

test('I1 · matching local and reported opinions do not conflict just because their provenance differs', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [
    { number: 1, approved: false, verdict: 'request-changes', attempts: 2, delivery: null, posted: false },
    { number: 1, approved: false, verdict: 'changes-requested' },
  ], [], true);
  const row = reviews(page).locator('button[data-item]').first();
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
    await page.keyboard.press('r');
    for (const text of [/^Demandes GitHub indisponibles/, /^Relevé incomplet · Historique/]) {
      await expect(page.getByText(text)).toHaveCSS('font-size', '14px');
    }
  });
}

test('T1 · Reviews preserves the first detail across reordered readings and never substitutes a neighbour', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rows = [{ number: 2, at: older, delivery: 'done' }, { number: 1, at: recent, delivery: 'done' }];
  const rig = await openReviews(page, rows, [], true);
  const panel = reviews(page);
  await panel.locator('button[data-item]').filter({ hasText: '#1' }).click();
  const detail = panel.getByRole('region', { name: 'Détail de la review' });
  const pull = detail.getByRole('heading', { level: 1 });
  await expect(pull).toHaveText(/#1$/);
  rows[0].delivery = 'unavailable';
  await rig.refresh();
  await expect(pull).toHaveText(/#1$/);
  rows.pop();
  await rig.refresh();
  await expect(panel.getByRole('status')).toContainText('absente du dernier relevé');
  await expect(detail).toHaveCount(0);
  await panel.getByRole('button', { name: 'Retour à Reviews' }).click();
  await panel.locator('button[data-item]').first().click();
  await expect(pull).toHaveText(/#2$/);
  rows.pop();
  await rig.refresh();
  await expect(panel.getByText(/absente du dernier relevé/)).toBeVisible();
});

test('T1 · compact Reviews gives the same Slack instruction without a resend', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }], [], false);
  await reviews(page).locator('summary').first().click();
  await expect(reviews(page).getByText('Vérifier la présence du message dans Slack.')).toBeVisible();
});

test('T1 continuity · an unconfirmed Slack publication never reads as clear', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openReviews(page, [{ number: 1, posted: false, approved: false, verdict: 'commented' }], [], true);
  const panel = reviews(page);
  await panel.locator('button[data-item]').first().click();
  const detail = panel.getByRole('region', { name: 'Détail de la review' });
  await expect(detail).toContainText('Publication non confirmée');
  await expect(detail).not.toContainText('Aucune alerte dans ce relevé');
  await expect(detail).toContainText('Vérifier la présence du message dans Slack.');
});

test('A pull request that arrives above leaves the row under the eyes where it is', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 500 });
  let more = 0;
  const pull = (number: number, title: string) => ({ repo: 'atelier/site', number, title, fact: 'Ready to merge', head: 'a'.repeat(40), updatedAt: '2026-12-15T09:00:00Z', forYou: true });
  await open(
    page,
    (board) => {
      board.desktop.personalDetail = true;
      board.prs!.groups = [{ key: 'merge', items: [...Array.from({ length: more }, (_, i) => pull(900 + i, `Nouvelle ${i}`)), ...Array.from({ length: 30 }, (_, i) => pull(100 + i, `Page ${i}`))] }] as never;
    },
    true,
    false,
    { now: Date.parse('2026-12-15T10:00:00Z'), today: true },
  );
  await visit(page, 'Mes PR');
  const list = page.locator('[data-part=personal-desk]');
  const row = list.locator('button[data-pull]', { hasText: 'Page 12' });
  await row.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  const before = (await row.boundingBox())!.y;
  more = 6;
  await poll(page);
  await expect(list.locator('button[data-pull]', { hasText: 'Nouvelle 5' })).toHaveCount(1);
  expect(Math.abs((await row.boundingBox())!.y - before)).toBeLessThan(2);
});
