import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Attempt, Watch } from '../src/desktop';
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

const reviews = (page: Page) => page.getByRole('region', { name: 'Reviews' });
const sha = (c: string) => c.repeat(40);

/** One attempt per pull request number, all quiet unless told otherwise. */
async function openReviews(
  page: Page,
  rows: (Partial<Attempt> & { number: number })[],
  watch: Partial<Watch>[] = [],
) {
  const rig = await open(page, (b) => {
    const d = b.desktop;
    const base = { ...d.history.items[2], state: 'resolved', verdict: 'approved', delivery: 'done' };
    d.history.items = rows.map((row, i) => ({ ...base, id: 'r' + i, head: sha('a'), ...row }));
    d.history.next = null;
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
    b.prs!.requests = [];
  });
  await page.keyboard.press('4');
  return rig;
}

const recent = '2030-01-02T00:00:00Z';
const older = '2030-01-01T00:00:00Z';
for (const [name, rows, watch, causes] of [
  ['a Slack incident', [{ number: 1, delivery: 'unavailable' }], [], 'Incident Slack'],
  ['two possible revisions', [{ number: 1, head: sha('b') }], [{}], 'Ordre inconnu'],
  ['a failed attempt', [{ number: 1, state: 'failed' }], [], 'Échec'],
  ['a failed verdict', [{ number: 1, verdict: 'failed' }], [], 'Échec'],
  ['a failed observation', [{ number: 1 }], [{ state: 'failed' }], 'Échec'],
  [
    'two causes at once',
    [{ number: 1, delivery: 'unavailable', state: 'failed' }],
    [],
    'Incident Slack · Échec',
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
      await expect(row.locator('[data-tone=warning]')).toHaveText(causes ? [causes] : []);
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
    await page.keyboard.press('4');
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
    await expect(reviews(page).getByText('Review demandée par lea')).toBeVisible();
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
        ['4', reviews(page)],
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
  await page.keyboard.press('4');
  await expect(reviews(page).getByText('50+ demandes · liste limitée aux 50 plus anciennes')).toBeVisible();
  await expect(reviews(page).locator('summary').filter({ hasText: 'atelier/lot' })).toHaveCount(50);
});

// --- G7: a tinted badge is an exception ---------------------------------------

/** The surface and the icon behind a word, named by the token that paints it. */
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
          : named(backgroundColor, ['secondary', 'warning-soft', 'destructive-soft', 'attention-soft']),
      ink: named(color, ['foreground', 'muted-foreground', 'warning', 'destructive', 'attention']),
      icon: !!el.querySelector('svg'),
    };
    probe.remove();
    return found;
  });

test('G7 · only an exception takes a tinted badge in Flotte', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    const agent = (name: string, state: string) => ({ name, project: 'MCP', state, fact: name });
    b.desktop.agents = ['blocked', 'failed', 'running', 'done'].map((state) =>
      agent('Agent ' + state, state),
    );
    b.desktop.others = [{ session: 'pane-9', name: 'Essai libre', state: 'idle' }];
    const [mcp] = b.desktop.missions;
    mcp.members.push({ ...mcp.members[0], id: 'twin', slug: 'relecture', pane: null });
  });
  await page.keyboard.press('3');
  const word = (row: string, text: string) =>
    fleet(page).locator('summary').filter({ hasText: row }).getByText(text, { exact: true });
  const warning = { surface: 'warning-soft', ink: 'warning', icon: true };
  const plain = { surface: null, ink: 'muted-foreground', icon: false };
  expect(await badge(word('Agent blocked', 'Bloqué'))).toEqual(warning);
  expect(await badge(word('Agent failed', 'En échec'))).toEqual({
    surface: 'destructive-soft',
    ink: 'destructive',
    icon: true,
  });
  expect(await badge(word('Agent running', 'En cours'))).toEqual(plain);
  expect(await badge(word('Agent done', 'Terminé'))).toEqual(plain);
  expect(await badge(word('Essai libre', 'Disponible'))).toEqual(plain);

  // A rule separates two agents, the space separates two missions.
  const rules = await fleet(page).evaluate((section) => {
    const rows = [...section.children];
    const title = rows.findIndex((el) => el.matches('[data-mission]'));
    return rows.slice(title + 1, title + 3).map((el) => getComputedStyle(el).borderBottomWidth);
  });
  expect(rules).toEqual(['1px', '0px']);
});

test('G7 · a pull request for you is neutral, an incident is not', { tag: '@flow' }, async ({ page }) => {
  await openReviews(page, [{ number: 1, delivery: 'unavailable' }]);
  expect(await badge(reviews(page).getByText('Incident Slack', { exact: true }))).toEqual({
    surface: 'warning-soft',
    ink: 'warning',
    icon: true,
  });
  await page.keyboard.press('p');
  expect(await badge(own(page).getByText('Pour toi', { exact: true }).first())).toEqual({
    surface: 'secondary',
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
