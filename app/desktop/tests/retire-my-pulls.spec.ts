import { expect, test, type Page } from '@playwright/test';
import { day, night } from './beside';
import { personal } from './personal';
import { here, machine, offered, open, otherViews, visit } from './rig';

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
  await offered(page, ['Reviews']);
  await otherViews(page).click();
  await expect(page.getByRole('menuitem', { name: /Mes PR/ })).toHaveCount(0);
  await page.keyboard.press('Escape');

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
        reviewDecision: 'REVIEW_REQUIRED',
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
  const rig = await open(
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
  await rig.refresh();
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
