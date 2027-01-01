import { expect, test, type Page } from '@playwright/test';
import { day, night } from './beside';
import { personal } from './personal';
import { here, machine, offered, open, otherViews, poll, today, visit } from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T09:00:00Z');
const pullSheet = (page: Page) => page.getByRole('region', { name: 'Détail GitHub' });

test('Mes PR is retired from navigation, shortcuts, help, and search', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      personal(b);
      b.needsYou.questions.items = [];
    },
    true,
    true,
    { now },
  );
  await expect(otherViews(page)).toHaveCount(0);

  await page.locator('[data-part=day] h1').focus();
  for (const key of ['p', 'h', '3']) {
    await page.keyboard.press(key);
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
  }
  await expect(page.locator('[data-part=personal-desk]')).toHaveCount(0);

  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Mes PR');
  await expect(search.getByRole('option', { name: /^Mes PR/ })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(search).toHaveCount(0);
  await expect(page.locator('[data-part=day] h1')).toBeFocused();

  await page.keyboard.press('?');
  const help = page.getByRole('dialog', { name: 'Raccourcis' });
  await expect(help).toBeVisible();
  await expect(help).not.toContainText('Mes PR');
  await expect(help).not.toContainText('Dernière heure');
});

test('Demandes existantes shows on Aujourd’hui when PR list is unavailable or unlisted, and hides when proofs cover listed PRs', { tag: '@flow' }, async ({ page }) => {
  let listed = false;
  const rig = await open(
    page,
    (b) => {
      b.desktop.proofs = true;
      b.desktop.reviewRequest = true;
      if (!listed) b.prs = null;
    },
    true,
    true,
    {
      now,
      prepare(chat) {
        chat.proofs.request('delivered');
      },
    },
  );
  const existing = page.locator('[data-part=day] [data-part=requests]');
  await expect(existing).toBeVisible();
  await expect(existing).toContainText('atelier/portail #42');

  listed = true;
  await rig.refresh();
  await expect(existing).toHaveCount(0);
});

test('Demandes existantes never repeats a PR already shown on an agent row', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.desktop.proofs = true;
      b.desktop.reviewRequest = true;
      b.prs = null;
      b.desktop.missions[0].members[0].pr = {
        number: 42,
        url: 'https://github.com/atelier/portail/pull/42',
        state: 'OPEN',
      };
    },
    true,
    true,
    {
      now,
      prepare(chat) {
        chat.proofs.request('delivered');
      },
    },
  );
  await expect(page.locator('[data-part=day] [data-part=requests]')).toHaveCount(0);
});

test('Older daemon without personalDetail opens a lone PR on its snapshot-only sheet with links and actions', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.desktop.personalDetail = false;
      b.desktop.proofs = true;
      b.desktop.reviewRequest = true;
      b.prs!.groups![0].items[0].head = 'a'.repeat(40);
    },
    true,
    true,
    { now },
  );
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  const snapSheet = page.getByRole('region', { name: 'PR GitHub' });
  await expect(snapSheet).toBeVisible();
  await expect(snapSheet.getByRole('heading', { level: 1, name: /Affiner les droits/ })).toBeVisible();
  await expect(snapSheet.getByRole('link', { name: 'PR #42 sur GitHub' })).toBeVisible();
  await expect(snapSheet.getByRole('button', { name: 'Voir le résultat' })).toBeVisible();
  await expect(snapSheet.getByRole('button', { name: 'En parler à Fleet' })).toBeVisible();
  await expect(snapSheet).not.toContainText('Aucune lecture disponible');
  await expect(snapSheet.locator('[data-part=order-part][data-step=checking]')).toHaveCount(0);
  await expect(snapSheet.locator('[data-part=order-part][data-step=description]')).toHaveCount(0);
  await expect(snapSheet.locator('[data-part=order-part][data-step=demo]')).toHaveCount(0);
});

test('Search finds own PRs by state, and missing or snapshot-only PR links stay inset and 44 px tall on a phone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  let gone = false;
  await open(
    page,
    (b) => {
      b.desktop.personalDetail = false;
      if (gone) {
        b.prs!.groups = [];
        b.prs!.read = 0;
        b.prs!.total = 0;
      }
    },
    true,
    true,
    { now },
  );
  await page.keyboard.press('Control+k');
  const search = page.getByRole('dialog', { name: 'Rechercher' });
  await search.getByRole('searchbox').fill('Retour de review');
  await expect(search.getByRole('option', { name: /Affiner les droits/ }).first()).toBeVisible();
  await search.getByRole('option', { name: /Affiner les droits/ }).first().click();
  const filesLink = page.getByRole('link', { name: 'Lire les fichiers de la PR 42 sur GitHub' });
  await expect(filesLink).toBeVisible();
  expect((await filesLink.boundingBox())!.height).toBeGreaterThanOrEqual(44);

  gone = true;
  await poll(page);
  const missing = page.locator('[data-part=missing-pull]');
  await expect(missing).toBeVisible();
  expect((await missing.boundingBox())!.x).toBeGreaterThanOrEqual(12);
  const prLink = page.getByRole('link', { name: '#42' });
  expect((await prLink.boundingBox())!.height).toBeGreaterThanOrEqual(44);
});

test('A stored personal tab reopens on its sheet and handles partial and removed snapshots cleanly', { tag: '@flow' }, async ({ page }) => {
  let state: 'present' | 'partial' | 'gone' = 'present';
  const rig = await open(
    page,
    (b) => {
      personal(b);
      if (state === 'partial') {
        b.prs!.groups = [];
        b.prs!.read = 0;
        b.prs!.total = 2;
      } else if (state === 'gone') {
        b.prs!.groups = [];
        b.prs!.read = 0;
        b.prs!.total = 0;
      }
    },
    true,
    true,
    { now },
  );
  await page.evaluate(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([{ id: 'pr:personal:atelier/portail#42', pr: 'personal:atelier/portail#42', name: 'Affiner les droits', page: { to: 'pull', space: 'personal' } }]),
    );
  });
  await page.reload();
  await page.locator('[data-tab]').filter({ hasText: 'Affiner les droits' }).click();
  await expect(pullSheet(page).getByRole('heading', { level: 1, name: 'Affiner les droits' })).toBeVisible();

  // Partial snapshot before detail was ever read (switch to a fresh stored tab): says sera lue au prochain relevé.
  state = 'partial';
  await rig.refresh();
  await page.evaluate(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([{ id: 'pr:personal:atelier/portail#99', pr: 'personal:atelier/portail#99', name: 'PR partielle', page: { to: 'pull', space: 'personal' } }]),
    );
  });
  await page.reload();
  await page.locator('[data-tab]').filter({ hasText: 'PR partielle' }).click();
  const missingSheet = page.getByRole('region', { name: 'PR introuvable' });
  const missing = missingSheet.locator('[data-part=missing-pull]');
  await expect(missing).toContainText('sera lue au prochain relevé');

  // Removed snapshot: GitHub link, Retour à Aujourd’hui, Fermer l’onglet.
  state = 'gone';
  await rig.refresh();
  await expect(missing).toContainText('absente du dernier relevé');
  await expect(missingSheet.getByRole('link', { name: '#99' })).toBeVisible();
  await expect(missingSheet.getByRole('button', { name: 'Retour à Aujourd’hui' })).toBeVisible();
  await expect(missingSheet.getByRole('button', { name: 'Fermer l’onglet' })).toBeVisible();
  await missingSheet.getByRole('button', { name: 'Retour à Aujourd’hui' }).click();
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('A PR that a whole reading no longer had stays gone until a reading has it again', { tag: '@flow' }, async ({ page }) => {
  let state: 'present' | 'gone' | 'partial' | 'none' = 'present';
  const rig = await open(
    page,
    (b) => {
      personal(b);
      if (state === 'none') b.prs = null;
      else if (state !== 'present') Object.assign(b.prs!, { groups: [], read: 0, total: state === 'partial' ? 2 : 0 });
    },
    true,
    true,
    { now },
  );
  await page.evaluate(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([{ id: 'pr:personal:atelier/portail#42', pr: 'personal:atelier/portail#42', name: 'Affiner les droits', page: { to: 'pull', space: 'personal' } }]),
    );
  });
  await page.reload();
  await page.locator('[data-tab]').filter({ hasText: 'Affiner les droits' }).click();
  const heading = pullSheet(page).getByRole('heading', { level: 1, name: 'Affiner les droits' });
  const missing = page.getByRole('region', { name: 'PR introuvable' }).locator('[data-part=missing-pull]');
  await expect(heading).toBeVisible();
  state = 'gone';
  await rig.refresh();
  await expect(missing).toContainText('absente du dernier relevé');
  for (state of ['partial', 'none', 'gone', 'partial'] as const) {
    await rig.refresh();
    await expect(missing, state).toContainText('absente du dernier relevé');
    await expect(heading, state).toHaveCount(0);
  }
  state = 'present';
  await rig.refresh();
  await expect(heading).toBeVisible();
  await expect(missing).toHaveCount(0);
});

test('Each of two PRs keeps what the last whole reading said of it, whichever one shows', { tag: '@flow' }, async ({ page }) => {
  const own = (number: number) => ({
    repo: 'atelier/portail', number, title: `PR ${number}`, fact: 'Changes requested', head: 'c'.repeat(40), updatedAt: new Date(now).toISOString(), forYou: true,
  });
  let read = [42, 43];
  let total = 2;
  const rig = await open(
    page,
    (b) => {
      personal(b);
      Object.assign(b.prs!, { groups: [{ key: 'feedback', items: read.map(own) }], read: read.length, total });
    },
    true,
    true,
    { now },
  );
  await page.evaluate(() => {
    localStorage.setItem(
      'fleet:in-hand:local',
      JSON.stringify([42, 43].map((n) => ({ id: `pr:personal:atelier/portail#${n}`, pr: `personal:atelier/portail#${n}`, name: `PR ${n}`, page: { to: 'pull', space: 'personal' } }))),
    );
  });
  await page.reload();
  const missing = page.getByRole('region', { name: 'PR introuvable' }).locator('[data-part=missing-pull]');
  const shows = async (n: number, here: boolean) => {
    await page.locator('[data-tab]').filter({ hasText: `PR ${n}` }).click();
    if (here) await expect(pullSheet(page).getByRole('heading', { level: 1, name: `PR ${n}` })).toBeVisible();
    else await expect(missing).toContainText(`atelier/portail #${n} est absente du dernier relevé`);
  };
  const reads = async (now: number[], of: number) => {
    read = now;
    total = of;
    await rig.refresh();
  };
  await shows(43, true);
  await shows(42, true);
  await reads([], 0);
  await shows(43, false);
  await reads([], 2);
  await shows(42, false);
  await shows(43, false);
  await reads([42, 43], 2);
  await shows(43, true);
  await reads([43], 2);
  await shows(42, true);
});

test('An existing request stays within reach until the row of its PR shows', { tag: '@flow' }, async ({ page }) => {
  const own = (number: number, title: string) => ({
    repo: 'atelier/portail', number, title, fact: 'Changes requested', head: 'c'.repeat(40), updatedAt: new Date(now).toISOString(), forYou: true,
  });
  let items = [own(10, 'Premier retour')];
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [];
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.desktop.proofs = true;
      b.desktop.reviewRequest = true;
      b.prs = { total: items.length, read: items.length, readAt: new Date(now).toISOString(), requests: [], groups: [{ key: 'feedback', items }] };
    },
    true,
    true,
    { now, today: true, prepare: (chat) => void chat.proofs.request('delivered') },
  );
  const request = page.getByRole('button', { name: /Consulter la demande existante · atelier\/portail #42/ });
  await expect(request).toBeVisible();
  const list = page.locator('[data-part=day]');
  await list.locator('[data-part=lead]').getByRole('paragraph').hover();
  await expect(list).toHaveAttribute('data-hand');
  items = [...items, own(42, 'Affiner les droits')];
  await poll(page);
  await expect(list).toContainText('1 travail');
  await expect(list.locator('[data-work]')).toHaveCount(0);
  await expect(request).toBeVisible();
  await list.getByRole('heading', { level: 1 }).hover();
  await expect(list.locator('[data-work]')).toHaveCount(1);
  await expect(request).toHaveCount(0);
});

test('N PR lues sur M stays visible in Machine readings when GitHub read is partial', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.prs!.read = 2;
      b.prs!.total = 5;
    },
    true,
    true,
    { now },
  );
  await machine(page);
  await expect(page.locator('[data-part=machine]')).toContainText('2 PR lues sur 5.');
});

test('Moved pull requests open their sheet directly, open PullsDialog with Aujourd’hui, or lead to Aujourd’hui without pulls[]', { tag: '@flow' }, async ({ page }) => {
  const at = new Date(now).toISOString();
  let pulls = [
    { subject: 'atelier/portail#42', url: 'https://github.com/atelier/portail/pull/42', at },
  ];
  const base = night();
  await day(page, {
    ...base,
    moved: { ...base.moved, prs: 1 },
    today: true,
    adjust: personal,
    prepare(chat) {
      const original = chat.handle;
      chat.handle = (q) => {
        const reply = original(q) as { moved?: Record<string, unknown> };
        if (q.read && reply?.moved) {
          return {
            ...reply,
            moved: { ...reply.moved, prs: pulls.length, pulls },
          } as typeof reply;
        }
        return reply;
      };
    },
  });
  // 1 open PR in reading -> opens directly on its sheet.
  await page.getByRole('main').getByRole('button', { name: 'Une PR' }).click();
  await expect(pullSheet(page).getByRole('heading', { level: 1, name: 'Affiner les droits' })).toBeVisible();

  // Multiple PRs -> PullsDialog offers Aujourd’hui (not Mes PR) and opens a listed PR directly.
  await visit(page, 'Aujourd’hui');
  pulls = [
    { subject: 'atelier/portail#42', url: 'https://github.com/atelier/portail/pull/42', at },
    { subject: 'atelier/portail#43', url: 'https://github.com/atelier/portail/pull/43', at },
  ];
  await page.reload();
  await page.getByRole('main').getByRole('button', { name: 'Deux PR' }).click();
  const dialog = page.getByRole('dialog', { name: 'PR qui ont bougé' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Aujourd’hui' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Mes PR' })).toHaveCount(0);
  await dialog.getByRole('button', { name: /atelier\/portail#42/ }).click();
  await expect(dialog).toHaveCount(0);
  await expect(pullSheet(page).getByRole('heading', { level: 1, name: 'Affiner les droits' })).toBeVisible();
});

for (const motion of ['no-preference', 'reduce'] as const)
  for (const far of [false, true])
    test(`N1 · Demandes existantes stays still under the pointer when a PR arrives above (${motion}, far=${far})`, { tag: '@flow' }, async ({ page }) => {
      await page.emulateMedia({ reducedMotion: motion });
      await page.addInitScript(() => {
        let real: { invoke: (n: string, q: unknown) => Promise<unknown> };
        Object.defineProperty(window, '__TAURI_INTERNALS__', {
          configurable: true,
          get: () => real,
          set(v) {
            const inv = v.invoke;
            v.invoke = async (n: string, q: unknown) => {
              const r = (await inv(n, q)) as { reviews?: Array<Record<string, unknown>> } | null;
              if (n === 'exchange' && r && Array.isArray(r.reviews) && r.reviews.length) {
                const one = r.reviews[0];
                r.reviews = [one, ...[43, 44, 45].map((number) => ({ ...one, number, id: `${one.id ?? ''}${number}` }))];
              }
              return r;
            };
            real = v;
          },
        });
      });
      let more = 0;
      const iso = (min: number) => new Date(now - min * 60_000).toISOString();
      const own = (number: number, title: string, fact = 'Changes requested') => ({
        repo: 'atelier/web',
        number,
        title,
        fact,
        head: 'c'.repeat(40),
        updatedAt: iso(number),
        forYou: true,
      });
      await page.setViewportSize({ width: 1440, height: far ? 330 : 420 });
      await open(
        page,
        (b) => {
          b.needsYou.questions.items = [];
          b.desktop.missions = [];
          b.desktop.agents = [];
          b.desktop.proofs = true;
          b.desktop.reviewRequest = true;
          b.prs = {
            total: 5 + more,
            read: 5 + more,
            readAt: iso(2),
            requests: [],
            groups: [
              ...(more ? [{ key: 'merge', items: Array.from({ length: more }, (_, i) => own(900 + i, `Arrivée ${i}`, 'Ready to merge')) }] : []),
              { key: 'feedback', items: Array.from({ length: 5 }, (_, i) => own(10 + i, `Retour ${i}`)) },
            ],
          };
        },
        true,
        true,
        {
          now,
          today: true,
          prepare(chat) {
            chat.proofs.request('delivered');
          },
        },
      );
      const buttons = page.getByRole('button', { name: /Consulter la demande existante/ });
      await expect(buttons).toHaveCount(4);
      const button = buttons.nth(1);
      await button.evaluate((el, f) => el.scrollIntoView({ block: f ? 'start' : 'center' }), far);
      const box = (await button.boundingBox())!;
      const at = { x: box.x + 30, y: box.y + box.height / 2 };
      const aimed = await button.getAttribute('aria-label');
      await page.mouse.move(at.x, at.y);
      more = 1;
      await poll(page);
      await expect(page.getByText('Arrivée 0').first()).toBeAttached();
      expect(Math.abs((await button.boundingBox())!.y - box.y)).toBeLessThan(2);
      const under = await page.evaluate(
        ({ x, y }) => document.elementFromPoint(x, y)?.closest('button')?.getAttribute('aria-label') ?? null,
        at,
      );
      expect(under).toBe(aimed);
    });

test('M2 · partial reading of own PRs says Au moins in headline and tab', { tag: '@flow' }, async ({ page }) => {
  await open(
    page,
    (b) => {
      b.needsYou.questions.items = [];
      b.desktop.missions = [];
      b.desktop.agents = [];
      b.prs = {
        total: 12,
        read: 2,
        readAt: new Date(now).toISOString(),
        requests: [],
        groups: [
          {
            key: 'feedback',
            items: [
              { repo: 'atelier/web', number: 10, title: 'Une PR', fact: 'Changes requested', head: 'a'.repeat(40), updatedAt: new Date(now).toISOString(), forYou: true },
            ],
          },
        ],
      };
    },
    true,
    true,
    { now, today: true },
  );
  await expect(page.locator('[data-part=day] h1')).toHaveText(/^Au moins un travail t’attend/);
  await expect(today(page)).toHaveAccessibleName('Aujourd’hui au moins 1 pour toi');
});
