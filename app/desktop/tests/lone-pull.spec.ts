import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { personal, personalPage } from './personal';
import { open, visit } from './rig';
import { act as orderAct, read, ready } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-07-16T06:12:00Z');
const githubAt = '2026-07-16T06:10:00Z';

const dayPage = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui' });
const pullSheet = (page: Page) => page.getByRole('region', { name: 'Détail GitHub' });
const pullTitle = (page: Page) => pullSheet(page).getByRole('heading', { level: 1 });
const pullStepsNav = (page: Page) => pullSheet(page).getByRole('navigation', { name: 'Dans ce travail' }).getByRole('button');
const pullStep = (page: Page, name: string) => pullStepsNav(page).filter({ hasText: new RegExp(`^${name}(,|$)`) });
const pullAct = (page: Page) => pullSheet(page).locator('[data-part=act]');

function loneBoard(
  board: Reading,
  {
    group = 'feedback',
    fact = 'Changes requested',
    githubStale = false,
    proofs = false,
    reviewRequest = false,
  }: { group?: string; fact?: string; githubStale?: boolean; proofs?: boolean; reviewRequest?: boolean } = {},
) {
  personal(board);
  board.desktop.proofs = proofs;
  board.desktop.reviewRequest = reviewRequest;
  board.prs!.groups = [
    {
      key: group,
      items: [
        {
          repo: 'atelier/portail',
          number: 42,
          title: 'Affiner les droits',
          fact,
          head: 'a'.repeat(40),
          updatedAt: '2026-07-16T06:00:00Z',
          forYou: group !== 'waiting' && group !== 'progress',
        },
      ],
    },
  ];
  board.sources = [{ name: 'github', stale: githubStale, readAt: githubAt }];
}

function richPull(
  request: { head: string; files?: number; demo?: boolean },
  at: number,
  { feedback = false } = {},
) {
  if (request.files) {
    return {
      version: 1,
      state: 'ok',
      at: new Date(at).toISOString(),
      head: request.head,
      base: 'c'.repeat(40),
      files: [
        {
          path: 'src/roles/roles.ts',
          status: 'modified',
          partial: false,
          patch: '@@ -25,4 +25,5 @@\n export const reviewer = {\n   read: true,\n+  rename: true,\n   invite: false,\n };',
        },
        {
          path: 'src/roles/roles.test.ts',
          status: 'modified',
          partial: false,
          patch: '@@ -1,2 +1,3 @@\n test("roles", () => {\n+  expect(true).toBe(true);\n });',
        },
      ],
    };
  }
  const base = personalPage(request, at);
  if (!('detail' in base)) return base;
  return {
    ...base,
    detail: {
      ...base.detail,
      changed: 2,
      checks: {
        partial: false,
        summary: 'SUCCESS',
        items: [
          { name: 'build', status: 'SUCCESS', url: 'https://github.com/atelier/portail/runs/1' },
          { name: 'tests', status: 'SUCCESS', url: 'https://github.com/atelier/portail/runs/2' },
        ],
      },
      threads: feedback
        ? [
            {
              path: 'src/roles/roles.ts',
              line: 27,
              originalLine: 27,
              resolved: false,
              outdated: false,
              discussion: {
                partial: false,
                items: [
                  {
                    author: 'Camille',
                    at: new Date(at - 120_000).toISOString(),
                    text: 'Un relecteur peut encore renommer un dossier ici. C’est voulu ?',
                    url: 'https://github.com/atelier/portail/pull/42#discussion_r1',
                  },
                ],
              },
            },
          ]
        : [],
    },
  };
}

function attachPull(chat: { handle: (req: Record<string, unknown>) => unknown }, opts?: { feedback?: boolean }) {
  const original = chat.handle.bind(chat);
  chat.handle = (req: Record<string, unknown>) => {
    if ('personal' in req) return richPull(req.personal as { head: string; files?: number; demo?: boolean }, now, opts);
    return original(req);
  };
}

test('A lone PR opens from Aujourd’hui on the shared sheet with file-by-file reading and checks', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(page, (b) => loneBoard(b, { group: 'merge', fact: 'Ready to merge' }), true, true, { now, today: true });
  attachPull(rig.chat);
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();

  await expect(pullSheet(page)).toBeVisible();
  await expect(pullTitle(page)).toHaveText('Affiner les droits');
  await expect(pullSheet(page).locator('[data-part=name] p')).toContainText('Ta PR');
  await expect(pullSheet(page)).toContainText('Personne');
  await expect(pullSheet(page)).toContainText('n’est dessus');
  await expect(pullStep(page, 'Changement')).toHaveText('Changement, 2 à lire');
  await expect(pullSheet(page)).toContainText('src/roles/roles.ts');
  await page.keyboard.press('l');
  await expect(pullStep(page, 'Changement')).toHaveText('Changement, 1 à lire');

  const foot = pullAct(page);
  await expect(foot).toContainText('Contrôles, 2 réussis');
  await expect(foot).toContainText('1 fichier à lire');
  await expect(foot.getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
});

test('A row in Mes PR opens the lone-PR sheet with a back button to Mes PR', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(page, (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }), true, true, { now, today: true });
  attachPull(rig.chat);
  await visit(page, 'Mes PR');
  const row = page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ });
  await expect(row).toBeVisible();
  await row.click();

  await expect(pullSheet(page)).toBeVisible();
  const back = pullSheet(page).locator('[data-part=up]');
  await expect(back).toHaveText('Mes PR');
  await back.click();
  await expect(row).toBeVisible();
  await expect(row).toBeFocused();
});

test('Mine feedback sheet shows Le retour first, growing 4096-char agent handoff, and never offers merge', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(page, (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }), true, true, { now, today: true });
  attachPull(rig.chat, { feedback: true });
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();

  await expect(pullStepsNav(page).first()).toHaveText(/Le retour/);
  await expect(pullSheet(page)).toContainText('Un relecteur peut encore renommer un dossier ici.');
  await expect(pullAct(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);

  const box = pullSheet(page).getByRole('textbox', { name: 'Ce que l’agent doit faire' });
  await expect(box).toBeVisible();
  const send = pullSheet(page).getByRole('button', { name: /Confier à Fleet|Demande trop longue/ });
  await expect(send).toBeDisabled();

  await box.fill('x'.repeat(4097));
  await expect(pullSheet(page)).toContainText(/1 caractère de trop, 4\s096 au plus/);
  await expect(send).toBeDisabled();

  await box.fill('Un relecteur ne doit pas renommer un dossier. Corrige roles.ts.');
  await expect(send).toBeEnabled();
  await send.click();
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toHaveValue(
    'Un relecteur ne doit pas renommer un dossier. Corrige roles.ts.',
  );
});

test('Announce sheet offers Demander une relecture with a growing 1200-byte box and never offers merge', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'announce', fact: 'Green · not announced', proofs: true, reviewRequest: true }),
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat);
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();

  await expect(pullStep(page, 'Relecture')).toHaveText(/Relecture, à demander/);
  await expect(pullAct(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
  const ask = pullAct(page).getByRole('button', { name: 'Demander une relecture…' });
  await expect(ask).toBeVisible();
  await ask.click();

  const dialog = page.getByRole('dialog', { name: /Résultat de la PR|Demande de review/ });
  await expect(dialog).toBeVisible();
  const field = dialog.getByRole('textbox', { name: 'Message de review' });
  await expect(field).toBeVisible();
  await field.fill('a'.repeat(1205));
  await expect(dialog).toContainText(/5 caractères de trop, 1\s200 octets au plus/);
});

test('Merge guard hides Fusionner when PR is omitted or offline', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let omit = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge' });
      if (omit) {
        b.prs!.read = 0;
        b.prs!.total = 1;
        b.prs!.groups = [];
      }
    },
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat);
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  omit = true;
  await rig.refresh();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toHaveCount(0);
  await expect(pullSheet(page)).toContainText('PR absente du relevé partiel');
});

test('Stale GitHub dates a lone PR sheet with the clock hour', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'merge', fact: 'Ready to merge', githubStale: true }),
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat);
  await expect(page.locator('[data-part=late]')).toContainText('GitHub ne répond plus depuis 08:10');
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullAct(page)).toContainText('Prêt, d’après l’état de 08:10');
});

test('Stale GitHub dates an order sheet with the clock hour', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready(), {
    adjust(b) {
      b.sources = [{ name: 'github', stale: true, readAt: new Date(Date.parse(b.at) - 120_000).toISOString() }];
    },
  });
  await expect(orderAct(page)).toContainText(/Prêt, d’après l’état de \d\d:\d\d/);
});

test('Head change while viewing a ready lone PR gates merge behind Lire le nouveau commit', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let head = 'a'.repeat(40);
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge' });
      b.prs!.groups![0].items[0].head = head;
    },
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat);
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  head = 'b'.repeat(40);
  await rig.refresh();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toHaveCount(0);
  const readNew = pullAct(page).getByRole('button', { name: 'Lire le nouveau commit' });
  await expect(readNew).toBeVisible();
  /** Within 300 ms, a press meant for the earlier act is ignored. */
  await readNew.click();
  await expect(readNew).toBeVisible();
  await page.clock.fastForward(400);
  await readNew.click();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
});

test('Handoff draft survives a head push and temporary omission without losing words', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let head = 'a'.repeat(40);
  let omit = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      b.prs!.groups![0].items[0].head = head;
      if (omit) {
        b.prs!.read = 0;
        b.prs!.total = 1;
        b.prs!.groups = [];
      }
    },
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat, { feedback: true });
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  const box = pullSheet(page).getByRole('textbox', { name: 'Ce que l’agent doit faire' });
  await box.fill('Garde ce brouillon en cours');
  head = 'b'.repeat(40);
  omit = true;
  await rig.refresh();
  await expect(box).toBeVisible();
  await expect(box).toHaveValue('Garde ce brouillon en cours');
});

test('Lone PR shows Résultat with pictures and point corrections when proofs exist, and omits it when unlinked', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge', proofs: true });
      b.prs!.groups![0].items[0].head = '1eea25e893388db5b4cb999009c2860dbabca7f9';
      b.desktop.agentSend = true;
      b.desktop.agentDialogue = true;
      b.desktop.missions[0].members[0].state = 'working';
      b.desktop.missions[0].members[0].stage = 'active';
      b.desktop.missions[0].members[0].pane = { agent: 'codex', state: 'waiting', harness: 'codex' };
      b.desktop.missions[0].members[0].generation = 'g1';
      b.desktop.missions[0].members[0].privateRoot = '/tmp/agent-root';
      b.desktop.missions[0].members[0].pr = {
        number: 42,
        url: 'https://github.com/atelier/portail/pull/42',
        state: 'OPEN',
      };
    },
    true,
    true,
    { now, today: true },
  );
  attachPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();

  await expect(pullStep(page, 'Résultat')).toBeVisible();
  const resultPart = pullSheet(page).locator('[data-part=order-part][data-step=result]');
  await expect(resultPart).toBeVisible();
  const shot = resultPart.locator('.result-shot');
  await expect(shot.locator('img')).toBeVisible();
  await shot.click({ position: { x: 40, y: 40 } });
  const remark = pullSheet(page).locator('[data-remark]').first();
  await expect(remark).toBeVisible();
  await remark.locator('textarea').fill('Décaler le libellé');
  await expect(pullSheet(page).locator('[data-part=send-back]')).toBeVisible();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toHaveCount(0);
  await expect(pullAct(page)).toContainText('Pour fusionner sans attendre, retire ta correction.');
});

test('Lone PR omits Résultat when proofs are unlinked', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'merge', fact: 'Ready to merge', proofs: true }),
    true,
    true,
    { now, today: true },
  );
  rig.chat.proofs.flags.detail = 'unlinked';
  attachPull(rig.chat);
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
  await expect(pullStep(page, 'Résultat')).toHaveCount(0);
  await expect(pullSheet(page).locator('[data-part=order-part][data-step=result]')).toHaveCount(0);
});

for (const [label, viewport] of [
  ['upright phone', { width: 390, height: 844 }],
  ['sideways phone', { width: 844, height: 390 }],
] as const)
  test(`Lone PR sheet fits without horizontal overflow on ${label}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(viewport);
    await page.clock.install({ time: now });
    const rig = await open(page, (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }), true, true, { now, today: true });
    attachPull(rig.chat);
    await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
    await expect(pullSheet(page)).toBeVisible();
    await expect.poll(() => pullSheet(page).evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  });
