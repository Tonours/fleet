import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { day, night } from './beside';
import { personal, personalPage } from './personal';
import { goBack, pocket, small } from './phone';
import { journal, open, poll, readingsOf, scrolls, seedMessages, visit } from './rig';
import { act as orderAct, contested, links, read, ready, sheet as orderSheet } from './sheet';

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

for (const again of [false, true])
  test(`A lone PR opened from the page of the return leads back to it, on its row${again ? ', in hand already' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const rig = await open(page, (b) => loneBoard(b, { group: 'merge', fact: 'Ready to merge' }), true, true, { now, today: true });
    attachCommitPull(rig.chat, {});
    if (again) {
      await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
      await expect(pullSheet(page)).toBeVisible();
      await page.keyboard.press('Escape');
    }
    await page.getByRole('group', { name: 'Autres repères' }).getByRole('button', { name: 'À ton retour' }).click();
    const back = page.locator('[data-part=back]');
    await back.getByRole('button', { name: /Affiner les droits/ }).first().click();
    await expect(pullSheet(page).getByText('fichier-de-a.ts').first()).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(back).toBeVisible();
    await expect(back.locator('[data-work]').filter({ hasText: 'Affiner les droits' }).first().locator(':focus')).toHaveCount(1);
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
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toHaveValue(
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

  await page.clock.pauseAt(now + 60_000);
  head = 'b'.repeat(40);
  await page.clock.fastForward(5100);
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toHaveCount(0);
  const readNew = pullAct(page).getByRole('button', { name: 'Lire le nouveau commit' });
  await expect(readNew).toBeVisible();
  /** Within 300 ms, a press meant for the earlier act is ignored. */
  await readNew.click();
  await expect(readNew).toBeVisible();
  await page.clock.runFor(400);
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

const A = 'a'.repeat(40);
const B = 'b'.repeat(40);
const handoffBox = (page: Page) => pullSheet(page).getByRole('textbox', { name: 'Ce que l’agent doit faire' });

function commitAwarePull(
  req: { head: string; files?: number; demo?: boolean },
  { openThread = false } = {},
) {
  const base = personalPage(req, now) as Record<string, unknown>;
  if (req.files) {
    return {
      ...base,
      files: [
        {
          path: `fichier-de-${req.head[0]}.ts`,
          status: 'modified',
          partial: false,
          patch: `@@ -1,2 +1,3 @@\n un\n+ligne de ${req.head[0]}\n deux`,
        },
      ],
    };
  }
  if ('detail' in base && base.detail && typeof base.detail === 'object') {
    const detail = base.detail as Record<string, unknown>;
    const threads = Array.isArray(detail.threads)
      ? detail.threads.map((t, i) => (openThread && i === 0 ? { ...(t as object), resolved: false } : t))
      : [];
    return {
      ...base,
      detail: {
        ...detail,
        body: `Corps de ${req.head[0]}`,
        changed: 1,
        checks: { partial: false, summary: 'SUCCESS', items: [{ name: 'build', status: 'SUCCESS', url: null }] },
        threads,
      },
    };
  }
  return base;
}

function attachCommitPull(chat: { handle: (req: Record<string, unknown>) => unknown }, opts?: { openThread?: boolean }) {
  const original = chat.handle.bind(chat);
  chat.handle = (req: Record<string, unknown>) => {
    if ('personal' in req) return commitAwarePull(req.personal as { head: string; files?: number; demo?: boolean }, opts);
    return original(req);
  };
}

function setLiveAgent(board: Reading, missionIndex = 0, memberIndex = 0) {
  board.desktop.agentSend = true;
  board.desktop.agentDialogue = true;
  Object.assign(board.desktop.missions[missionIndex].members[memberIndex], {
    state: 'working',
    stage: 'active',
    pane: { agent: 'codex', state: 'waiting', harness: 'codex' },
    generation: 'g1',
    privateRoot: '/tmp/agent-root',
    pr: { number: 42, url: 'https://github.com/atelier/portail/pull/42', state: 'OPEN' },
  });
}

test('H1 [A1, E4] · old commit files and read status never show under a new commit while loading or after failure', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let head = A;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge' });
      b.prs!.groups![0].items[0].head = head;
    },
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page).getByText('fichier-de-a.ts').first()).toBeVisible();
  await pullSheet(page).getByRole('button', { name: /Marquer lu/ }).first().click();
  await expect(pullAct(page)).toContainText('Plus aucun fichier à lire');

  const held = rig.holdRequest('personal');
  head = B;
  await rig.refresh();
  await expect(pullSheet(page).getByRole('button', { name: 'Copier la révision ' + B })).toBeVisible();
  await expect.poll(held.calls).toBeGreaterThan(0);
  await expect(pullSheet(page).getByText('fichier-de-a.ts')).toHaveCount(0);
  await expect(pullAct(page)).not.toContainText('Plus aucun fichier à lire');

  held.release('timeout');
  await expect(pullSheet(page).getByText(/Lecture GitHub incomplète/)).toBeVisible();
  await expect(pullSheet(page).getByText('fichier-de-a.ts')).toHaveCount(0);
  await expect(pullAct(page)).not.toContainText('Plus aucun fichier à lire');
});

test('H1 [C4] · a push removes old diff lines immediately so no correction can leave for an old line under the new commit', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let head = A;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      b.prs!.groups![0].items[0].head = head;
      setLiveAgent(b);
    },
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page).locator('[data-line]').filter({ hasText: 'ligne de a' })).toHaveCount(1);

  const held = rig.holdRequest('personal');
  head = B;
  await poll(page);
  await expect.poll(held.calls).toBeGreaterThan(0);
  await expect(pullSheet(page).locator('[data-line]').filter({ hasText: 'ligne de a' })).toHaveCount(0);
});

test('H2 [F1, C1] · a push under silent GitHub never claims files read or offers merge on an unread commit', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let head = A;
  let stale = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge', githubStale: stale });
      b.prs!.groups![0].items[0].head = head;
    },
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await pullSheet(page).getByRole('button', { name: /Marquer lu/ }).first().click();
  await expect(pullAct(page)).toContainText('Plus aucun fichier à lire');
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  /** Same commit A, GitHub silent: detail was already read for A so dated merge still works. */
  stale = true;
  await poll(page);
  await expect(pullAct(page)).toContainText('Prêt, d’après l’état de 08:10');
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  /** New commit B while GitHub silent: detail was never read for B, so no merge and no old read claim. */
  head = B;
  await poll(page);
  await expect(pullAct(page)).not.toContainText('Plus aucun fichier à lire');
  await expect(pullAct(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
  await expect(pullAct(page).getByRole('button', { name: 'Lire le nouveau commit' })).toHaveCount(0);
});

for (const [label, from, to] of [
  ['blocked with an open thread', 'blocked', 'blocked'],
  ['feedback to progress', 'feedback', 'progress'],
  ['feedback stays', 'feedback', 'feedback'],
] as const)
  test(`H3 [B1] · handoff textarea keeps element, focus and typed letters through a push: ${label}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let head = A;
    let group: string = from;
    let fact = from === 'blocked' ? 'Checks failed' : 'Changes requested';
    const rig = await open(
      page,
      (b) => {
        loneBoard(b, { group, fact });
        b.prs!.groups![0].items[0].head = head;
      },
      true,
      true,
      { now },
    );
    attachCommitPull(rig.chat, { openThread: from === 'blocked' });
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
    await expect(pullSheet(page).getByText('fichier-de-a.ts').first()).toBeVisible();

    await handoffBox(page).click();
    await page.keyboard.type('Corrige le ');
    await expect(handoffBox(page)).toBeFocused();

    head = B;
    group = to;
    if (to === 'progress') fact = 'Checks running';
    await poll(page);
    await expect(pullSheet(page).getByText('fichier-de-b.ts').first()).toBeVisible();
    await expect(handoffBox(page)).toBeFocused();

    await page.keyboard.type('plan');
    await expect(handoffBox(page)).toHaveValue('Corrige le plan');
  });

test('H4 [A2] · words added after a waiting handoff are not wiped when Chief takes the earlier text', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }),
    true,
    true,
    { now, today: true, prepare: () => {}, read: false },
  );
  attachCommitPull(rig.chat);
  const held = rig.holdRequest('conversation');
  await page.reload();
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await handoffBox(page).fill('Première demande');
  await pullSheet(page).getByRole('button', { name: /Confier à Fleet/ }).click();
  await page.locator('[data-part=tabs] [data-tab]').filter({ hasText: 'Affiner' }).click();
  await expect(handoffBox(page)).toHaveValue('Première demande');
  await handoffBox(page).fill('Première demande, et la suite que j’ajoute');
  held.pass();
  await visit(page, 'Aujourd’hui');
  await expect(page.getByRole('textbox', { name: 'Message au Chief' })).toHaveValue('Première demande');
  await page.locator('[data-part=tabs] [data-tab]').filter({ hasText: 'Affiner' }).click();
  await expect(handoffBox(page)).toHaveValue('Première demande, et la suite que j’ajoute');
});

for (const badHead of [null, 'abc1234'] as const)
  test(`M1 [A3] · never offers merge with a missing or short head: ${badHead}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const rig = await open(
      page,
      (b) => {
        loneBoard(b, { group: 'merge', fact: 'Ready to merge' });
        b.prs!.groups![0].items[0].head = badHead;
      },
      true,
      true,
      { now },
    );
    attachCommitPull(rig.chat);
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
    await expect(pullSheet(page)).toContainText('Lecture détaillée indisponible');
    await expect(pullAct(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
  });

test('M2 [A6] · draft written before an agent takes the PR stays reachable and moves to the agent field without auto-sending', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let hasAgent = false;
  let sentToAgent = 0;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      if (hasAgent) setLiveAgent(b);
    },
    true,
    true,
    { now },
  );
  const original = rig.chat.handle.bind(rig.chat);
  rig.chat.handle = (req: Record<string, unknown>) => {
    if ('agent-message' in req) sentToAgent++;
    if ('personal' in req) return commitAwarePull(req.personal as { head: string; files?: number; demo?: boolean });
    return original(req);
  };
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await handoffBox(page).fill('Un long brouillon');

  hasAgent = true;
  await poll(page);
  await expect(pullSheet(page).getByRole('button', { name: 'Échange' })).toBeVisible();
  await expect(handoffBox(page)).toHaveValue('Un long brouillon');
  await pullSheet(page).getByRole('button', { name: /Reprendre pour Codex/ }).click();
  await expect(pullSheet(page).getByRole('textbox', { name: /Message direct à Codex/ })).toHaveValue('Un long brouillon');
  expect(sentToAgent).toBe(0);
});

test('M3 [A5] · clearing the last character keeps the handoff field visible while focused', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let group = 'feedback';
  let fact = 'Changes requested';
  const rig = await open(
    page,
    (b) => loneBoard(b, { group, fact }),
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await handoffBox(page).fill('ab');
  group = 'waiting';
  fact = 'Waiting for review';
  await poll(page);
  await expect(pullAct(page)).toContainText('En attente');
  await handoffBox(page).focus();
  await page.keyboard.press('End');
  await page.keyboard.press('Backspace');
  await page.keyboard.press('Backspace');
  await expect(handoffBox(page)).toBeVisible();
  await expect(handoffBox(page)).toBeFocused();
});

test('M4 [A7] · multiple missions holding a PR name them instead of Personne n’est dessus', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      const second = structuredClone(b.desktop.missions[0]);
      second.id = 'm2';
      second.name = 'Autre mission';
      second.members = second.members.slice(0, 1);
      second.members[0].id = 'm2-agent';
      b.desktop.missions = [b.desktop.missions[0], second];
      setLiveAgent(b, 0);
      setLiveAgent(b, 1);
    },
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  const header = pullSheet(page).locator('.order-who');
  await expect(header).not.toContainText('Personne');
  await expect(header).not.toContainText('n’est dessus');
  await expect(header).toContainText('Autre mission');
});

test('M5 [D2] · opening and closing Échange on a phone does not re-fetch proofs or demo on an order', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  let demoCalls = 0;
  let proofCalls = 0;
  await read(page, ready(), {
    adjust(b) {
      b.desktop.proofs = true;
    },
    prepare(chat) {
      queueMicrotask(() => {
        const original = chat.handle.bind(chat);
        chat.handle = ((q: Record<string, unknown>) => {
          if (q.personal && (q.personal as { demo?: boolean }).demo) demoCalls++;
          if (q.proof) proofCalls++;
          return original(q);
        }) as typeof chat.handle;
      });
    },
  });
  await expect.poll(() => proofCalls).toBe(1);
  await expect.poll(() => demoCalls).toBe(1);
  const before = readingsOf(page);
  for (let i = 0; i < 6; i++) {
    await orderSheet(page).getByRole('button', { name: 'Échange', exact: true }).click();
    await orderSheet(page).getByRole('button', { name: /^Fermer/ }).first().click();
  }
  /** Each reading of the board reads the proofs again, and one can be on its way. */
  expect(proofCalls - 1).toBeLessThanOrEqual(readingsOf(page) - before + 1);
  expect(demoCalls).toBe(1);
});

test('L1 [B2, E2] · absent PR returns to Mes PR on Escape and phone Back when opened from list, and offers a real way out from Aujourd’hui', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await pocket(page);
  await page.clock.install({ time: now });
  let gone = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge' });
      if (gone) {
        b.prs!.groups = [];
        b.prs!.read = 0;
        b.prs!.total = 0;
      }
    },
    true,
    true,
    { now, today: true },
  );
  attachCommitPull(rig.chat);

  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page)).toBeVisible();
  gone = true;
  await poll(page);
  const missing = page.locator('[data-part=missing-pull]');
  await expect(missing).toBeVisible();
  await expect(missing).toBeFocused();
  await goBack(page);
  await expect(page.locator('[data-part=personal-desk]')).toBeVisible();

  gone = false;
  await poll(page);
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  gone = true;
  await poll(page);
  await expect(missing).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-part=personal-desk]')).toBeVisible();

  gone = false;
  await poll(page);
  await visit(page, 'Aujourd’hui');
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).first().click();
  gone = true;
  await poll(page);
  await expect(missing).toBeVisible();
  await expect(missing).not.toContainText('Sélectionne une autre PR dans la liste');
  await expect(page.getByRole('button', { name: 'Ouvrir Mes PR' })).toBeVisible();
});

test('L2 [C3] · Attend GitHub persists across another detail or demo read on the same commit', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'merge', fact: 'Ready to merge' }),
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat);
  await links(page);
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullAct(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
  await page.clock.fastForward(400);
  await pullAct(page).getByRole('link', { name: /Fusionner #42/ }).click();
  await page.clock.fastForward(400);
  await expect(pullAct(page)).toContainText('Attend GitHub');

  const held = rig.holdRequest('personal');
  await pullSheet(page).getByRole('button', { name: 'Chercher une démo' }).click();
  await expect.poll(held.calls).toBe(1);
  await expect(pullAct(page)).toContainText('Attend GitHub');
  held.pass();
  await expect(pullAct(page)).toContainText('Attend GitHub');
});

test('L3 [D1] · a contested order under silent GitHub keeps Prêt, sauf une objection and adds the dated hour', { tag: '@flow' }, async ({ page }) => {
  await read(page, contested(), {
    adjust(b) {
      b.sources = [{ name: 'github', stale: true, readAt: new Date(Date.parse(b.at) - 120_000).toISOString() }];
    },
  });
  await expect(orderAct(page)).toContainText(/Prêt, sauf une objection, d’après l’état de \d\d:\d\d/);
});

test('L4 & L5 · margin reaches right edge at 1440 px, absent page has no grey column, and 390×844 handoff button stays clear of foot', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let gone = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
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
  attachCommitPull(rig.chat, { openThread: true });
  await page.setViewportSize({ width: 1440, height: 900 });
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page)).toBeVisible();
  /** Sheet fills the full 1440 px viewport (no 10 px white gutter on <main>) and paints its scrollbar track with the margin ground. */
  await expect.poll(() => pullSheet(page).evaluate((el) => Math.round(el.getBoundingClientRect().right))).toBe(1440);
  await expect.poll(() => pullSheet(page).evaluate((el) => getComputedStyle(el).backgroundImage)).toContain('linear-gradient');

  /** At 390×844, writing a long text keeps Confier à Fleet uncovered by the sticky foot. */
  await page.setViewportSize({ width: 390, height: 844 });
  const field = handoffBox(page);
  await field.click();
  await field.fill(Array.from({ length: 18 }, (_, i) => `Ligne ${i + 1}`).join('\n'));
  const send = pullSheet(page).getByRole('button', { name: /Confier à Fleet/ });
  const foot = pullSheet(page).locator('.order-foot');
  await expect.poll(async () => {
    const s = await send.boundingBox();
    const f = await foot.boundingBox();
    return s && f ? s.y + s.height <= f.y + 1 : false;
  }).toBe(true);

  /** Absent page has no grey right-margin gradient. */
  await page.setViewportSize({ width: 1440, height: 900 });
  gone = true;
  await poll(page);
  const absent = page.locator('section[aria-label="PR introuvable"]');
  await expect(absent).toBeVisible();
  await expect.poll(() => absent.evaluate((el) => getComputedStyle(el).backgroundImage)).toBe('none');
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

test('Lone PR sheet hides the Chief conversation, asks for no reads, and preserves draft, caret, files and scroll place', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }),
    true,
    true,
    {
      now,
      today: true,
      prepare(chat) {
        seedMessages(chat, 24);
      },
    },
  );
  attachPull(rig.chat);
  const calls = journal(rig.chat);
  const main = page.locator('#main-pane main');
  const chiefField = page.locator('#main-pane [data-part=composer] textarea');
  const chiefTranscript = page.locator('#main-pane [data-part=transcript]');
  await expect(chiefTranscript).toContainText('Tour 23');

  // Stage an attachment, draft with mid-text caret, and scrolled reading place in Chief conversation.
  await page.locator('#main-pane input[type=file]').setInputFiles({
    name: 'notes.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('hello'),
  });
  await expect(page.locator('#main-pane [data-part=attachment-chip]')).toContainText('notes.txt');
  await chiefField.fill('Bonjour le Chief');
  await chiefField.evaluate((el: HTMLTextAreaElement) => {
    el.focus();
    el.setSelectionRange(7, 7);
    el.dispatchEvent(new Event('select'));
  });
  await scrolls(main, 400);
  const readingTurn = await main.evaluate((el) => {
    const top = el.getBoundingClientRect().top;
    const hit = [...el.querySelectorAll<HTMLElement>('[data-part=message]')].find(
      (msg) => msg.getBoundingClientRect().bottom > top + 8,
    );
    return hit?.getAttribute('data-turn-seq');
  });
  expect(readingTurn).toBeTruthy();

  // Open the lone PR sheet from Aujourd'hui: Chief conversation hides and skips all poll reads.
  await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page)).toBeVisible();
  await expect(chiefTranscript).toBeHidden();
  const readsBefore = calls.filter((q) => q.conversation).length;
  rig.chat.turns.push({
    operation: 'op-lone-pr',
    conversation: 'global',
    previous: 24,
    seq: 25,
    message: 'Nouvelle pendant PR seule',
    recipient: 'chief',
    sent: now,
    state: 'answered',
    reply: 'Message arrivé derrière la PR seule.',
    finished: now,
  });
  for (let i = 0; i < 6; i++) await poll(page);
  expect(calls.filter((q) => q.conversation).length - readsBefore, '0 conversation reads behind lone PR sheet').toBe(0);

  // Return to Aujourd'hui: draft, caret, attachment, reading place and the missed turn all return intact.
  await visit(page, 'Aujourd’hui');
  await expect(dayPage(page)).toBeVisible();
  await expect(chiefTranscript).toContainText('Message arrivé derrière la PR seule.');
  await expect(chiefField).toHaveValue('Bonjour le Chief');
  expect(await chiefField.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd])).toEqual([7, 7]);
  await expect(page.locator('#main-pane [data-part=attachment-chip]')).toContainText('notes.txt');
  await expect(main.locator(`[data-part=message][data-turn-seq="${readingTurn}"]`)).toBeInViewport();
  expect(calls.filter((q) => q.conversation).length - readsBefore, '1 conversation read on return').toBe(1);
});

test('Typing shortcut letters in Ce que l’agent doit faire acts as text only, on desk and on phone', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested', proofs: true });
      b.prs!.groups![0].items[0].head = '1eea25e893388db5b4cb999009c2860dbabca7f9';
    },
    true,
    true,
    { now, today: true },
  );
  attachCommitPull(rig.chat, { openThread: true });

  const letters = 'afuprhjk/n?btl';
  for (const [label, size] of [
    ['desk', { width: 1280, height: 820 }],
    ['phone', { width: 390, height: 844 }],
  ] as const) {
    await page.setViewportSize(size);
    if (label === 'desk') {
      await dayPage(page).getByRole('button', { name: /Affiner les droits/ }).click();
      await expect(pullSheet(page)).toBeVisible();
      await expect(pullSheet(page).getByRole('list', { name: 'Fichiers changés' })).toBeVisible();
    }
    const field = handoffBox(page);
    await field.click();
    await field.fill('');
    await page.keyboard.type(letters);
    await expect(field, label).toBeFocused();
    await expect(field, label).toHaveValue(letters);
    await expect(pullSheet(page), `${label} stays on lone PR sheet`).toBeVisible();
    await expect(page.getByRole('dialog'), `${label} opens no dialog`).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Nouveau travail' }), `${label} opens no new work`).toHaveCount(0);
  }
});

test.describe('Phone · Échange and Back with lone PR sheet', () => {
  test.use(small);

  test('Back returns to Échange at the same message after opening a lone PR from Échange, and to its row from Mes PR', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const base = night();
    const rig = await day(page, {
      ...base,
      moved: { ...base.moved, prs: 1 },
      today: true,
      adjust(b) {
        loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      },
      prepare(chat) {
        seedMessages(chat, 18);
      },
    });
    attachPull(rig.chat);

    // 1. Opened from « Mes PR »: Back returns to its row in « Mes PR ».
    await visit(page, 'Mes PR');
    const row = page.locator('[data-part=personal-desk] button[data-pull="atelier/portail#42"]');
    await expect(row).toBeVisible();
    await row.tap();
    await expect(pullSheet(page)).toBeVisible();
    await goBack(page);
    await expect(pullSheet(page)).toBeHidden();
    await expect(row).toBeVisible();
    await expect(row).toBeFocused();
    await goBack(page);
    await expect(dayPage(page)).toBeVisible();

    // 2. Opened from a spoken message in « Échange » (Une PR -> Mes PR -> PR sheet): Back returns to row, then Échange at the same message.
    await page.locator('#main-pane [data-part=open-exchange]').tap();
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    const spokenPull = page.locator('#main-pane [data-part=transcript]').getByRole('button', { name: 'Une PR' });
    await spokenPull.scrollIntoViewIfNeeded();
    await expect(spokenPull).toBeInViewport();
    await spokenPull.tap();
    await expect(row).toBeVisible();
    await row.tap();
    await expect(pullSheet(page)).toBeVisible();
    await goBack(page);
    await expect(row).toBeVisible();
    await expect(row).toBeFocused();
    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(spokenPull).toBeInViewport();

    // 3. Opened directly from « Échange » scrolled to turn 7 (via search): Back returns straight to « Échange » at turn 7.
    const main = page.locator('#main-pane > main');
    const targetTurn = page.locator('#main-pane [data-part=transcript] [data-part=message][data-turn-seq="7"]');
    await main.evaluate(
      (el) =>
        new Promise<void>((done) => {
          const target = el.querySelector<HTMLElement>('[data-part=message][data-turn-seq="7"]')!;
          el.addEventListener('scroll', () => requestAnimationFrame(() => done()), { once: true });
          target.scrollIntoView({ block: 'center' });
        }),
    );
    await expect(targetTurn).toBeInViewport();
    await page.keyboard.press('Control+k');
    const search = page.getByRole('dialog', { name: 'Rechercher' });
    await search.getByRole('searchbox').fill('Affiner les droits');
    await page.keyboard.press('Enter');
    await expect(pullSheet(page)).toBeVisible();
    await goBack(page);
    await expect(page.getByRole('button', { name: 'Fermer l’échange' })).toBeVisible();
    await expect(page.locator('[data-part=workspace]')).toHaveAttribute('data-exchange', 'true');
    await expect(targetTurn).toBeInViewport();
  });
});

for (const width of [1440, 1240, 390])
  test(`M1 & L1 · Le retour is first in DOM/Tab order and active at top of a feedback PR at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.clock.install({ time: now });
    const rig = await open(page, (b) => loneBoard(b, { group: 'feedback', fact: 'Changes requested' }), true, true, { now });
    attachCommitPull(rig.chat, { openThread: true });
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
    await expect(pullSheet(page).getByText('fichier-de-a.ts').first()).toBeVisible();

    const steps = await pullSheet(page).evaluate((el) =>
      [...el.querySelectorAll<HTMLElement>('[data-part=order-part]')].map((p) => p.dataset.step),
    );
    expect(steps[0]).toBe('reviewing');

    await pullSheet(page).locator('.order-steps button').last().focus();
    await page.keyboard.press('Tab');
    const firstTabStep = await page.evaluate(() => document.activeElement?.closest<HTMLElement>('[data-part=order-part]')?.dataset.step);
    expect(firstTabStep).toBe('reviewing');

    await expect(pullSheet(page).locator('.order-steps [aria-current]')).toContainText('Le retour');

    const left = (step: string) => pullSheet(page).locator(`[data-part=order-part][data-step=${step}]`).evaluate((part) => part.getBoundingClientRect().left);
    expect(await left('building')).toBe(await left('reviewing'));
    await expect(pullSheet(page).locator('.lone-main')).toHaveCSS('border-left-width', '0px');
  });

test('M1 · A feedback that comes never moves the file one has the focus in, and goes first once one leaves it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let group = 'waiting';
  const rig = await open(page, (b) => loneBoard(b, { group, fact: group === 'feedback' ? 'Changes requested' : 'Waiting for review' }), true, true, { now });
  attachCommitPull(rig.chat, {});
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await expect(pullSheet(page).getByText('fichier-de-a.ts').first()).toBeVisible();
  const first = () => pullSheet(page).locator('[data-part=order-part]').first().getAttribute('data-step');
  expect(await first()).not.toBe('reviewing');

  const held = pullSheet(page).locator('[data-part=order-part][data-step=building] button:visible').first();
  await held.focus();
  await pullSheet(page).evaluate((el) => {
    el.dataset.moved = '0';
    new MutationObserver(() => void (el.dataset.moved = '1')).observe(el.querySelector('.lone-body')!, { childList: true });
  });
  group = 'feedback';
  await poll(page);
  await expect(pullSheet(page).getByRole('heading', { name: 'Le retour' })).toBeVisible();
  await expect(held).toBeFocused();
  await expect(pullSheet(page)).toHaveAttribute('data-moved', '0');

  await held.blur();
  await expect.poll(first).toBe('reviewing');
});

for (const kind of ['noSend', 'starting'] as const)
  test(`L2 · Reprendre pour agent is hidden when the agent cannot receive messages (${kind})`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let agentArrived = false;
    const rig = await open(
      page,
      (b) => {
        loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
        if (agentArrived) {
          b.desktop.agentSend = kind !== 'noSend';
          b.desktop.agentDialogue = true;
          Object.assign(b.desktop.missions[0].members[0], {
            state: kind === 'starting' ? 'starting' : 'working',
            stage: 'active',
            pane: { agent: 'codex', state: 'waiting', harness: 'codex' },
            generation: 'g1',
            privateRoot: '/tmp/agent-root',
            pr: { number: 42, url: 'https://github.com/atelier/portail/pull/42', state: 'OPEN' },
          });
        }
      },
      true,
      true,
      { now },
    );
    attachCommitPull(rig.chat, { openThread: true });
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
    await handoffBox(page).fill('Un brouillon gardé');
    agentArrived = true;
    await poll(page);
    await expect(pullSheet(page).getByRole('button', { name: /Reprendre pour/ })).toHaveCount(0);
    await expect(handoffBox(page)).toHaveValue('Un brouillon gardé');
  });

test('L3 · pending Reprendre never leaks to a later agent or duplicates an edited draft', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  let generation: string | null = null;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
      if (generation) {
        b.desktop.agentSend = true;
        b.desktop.agentDialogue = true;
        Object.assign(b.desktop.missions[0].members[0], {
          state: 'working',
          stage: 'active',
          pane: { agent: 'codex', state: 'waiting', harness: 'codex' },
          generation,
          privateRoot: '/tmp/agent-root',
          pr: { number: 42, url: 'https://github.com/atelier/portail/pull/42', state: 'OPEN' },
        });
      }
    },
    true,
    true,
    { now },
  );
  attachCommitPull(rig.chat, { openThread: true });
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  await handoffBox(page).fill('Un long brouillon');

  // Agent g1 takes the PR and starts sending a message while Reprendre is pressed.
  generation = 'g1';
  await poll(page);
  const agentField = pullSheet(page).getByRole('textbox', { name: 'Message direct à Codex' });
  await expect(agentField).toBeVisible();
  await agentField.fill('Autre chose');
  const held = rig.holdRequest('agent-message');
  await agentField.press('Enter');
  await expect.poll(held.calls).toBe(1);
  await pullSheet(page).getByRole('button', { name: 'Reprendre pour Codex' }).click();

  // Case 1: user edits the draft while the send is still in flight; settling must not dump the old text or duplicate it.
  await handoffBox(page).fill('Un long brouillon, complété');
  held.pass();
  await expect(agentField).toHaveValue('');
  await pullSheet(page).getByRole('button', { name: 'Reprendre pour Codex' }).click();
  await expect(agentField).toHaveValue('Un long brouillon, complété');
  expect((await agentField.inputValue()).split('Un long brouillon').length).toBe(2);

  // Case 2: Reprendre queued for g1 never leaks to a different agent g2 after g1 leaves.
  await agentField.fill('Encore');
  const held2 = rig.holdRequest('agent-message');
  await agentField.press('Enter');
  await expect.poll(held2.calls).toBe(1);
  generation = null;
  await poll(page);
  await handoffBox(page).fill('Texte pour g1');
  generation = 'g1';
  await poll(page);
  await pullSheet(page).getByRole('button', { name: 'Reprendre pour Codex' }).click();
  generation = null;
  await poll(page);
  await handoffBox(page).fill('');
  generation = 'g2';
  await poll(page);
  await expect(agentField).toHaveValue('');
  held2.pass();
});

test('L4 · closing ResultDialog after a partial reading omits the PR keeps focus on the scrolled comment', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 800 });
  await page.clock.install({ time: now });
  let omitted = false;
  const rig = await open(
    page,
    (b) => {
      loneBoard(b, { group: 'merge', fact: 'Ready to merge', proofs: true });
      if (omitted) {
        b.prs!.groups = [];
        b.prs!.read = 0;
        b.prs!.total = 2;
      }
    },
    true,
    true,
    { now },
  );
  const base = rig.chat.handle.bind(rig.chat);
  rig.chat.handle = (q) => {
    if (!q.personal) return base(q);
    const r = personalPage(q.personal, now);
    if ('detail' in r && r.detail) {
      r.detail.comments = {
        partial: false,
        items: Array.from({ length: 14 }, (_, i) => ({
          author: 'Pierre',
          at: '2026-07-16T06:00:00Z',
          text: `Remarque ${i} sur le menu, avec assez de mots pour tenir une ligne entière.`,
          url: null,
        })),
      };
    }
    return r;
  };
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  const comment = pullSheet(page).locator('[data-part=pr-comment]').nth(5);
  await expect(comment).toBeVisible();
  await comment.evaluate((el) => {
    const sc = el.closest<HTMLElement>('.scroller')!;
    sc.scrollTop += el.getBoundingClientRect().top - 180;
  });
  await page.clock.fastForward(400);
  await pullSheet(page).locator('[data-part=pr-result]').click();
  await expect(page.getByRole('dialog')).toBeVisible();
  omitted = true;
  await poll(page);
  await expect(page.locator('[data-part=pr-result]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect.poll(() =>
    page.evaluate(() => {
      const el = document.activeElement as HTMLElement | null;
      const rect = el?.getBoundingClientRect();
      return {
        inComment: !!el?.closest('[data-part=pr-comment]'),
        inView: !!rect && rect.top >= 0 && rect.bottom <= innerHeight,
      };
    }),
  ).toEqual({ inComment: true, inView: true });
});

for (const width of [1440, 1024, 800, 390])
  test(`L5 · double click on Reprendre pour Codex at ${width} px keeps focus in the agent field without hitting underneath`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await page.clock.install({ time: now });
    let agentArrived = false;
    const rig = await open(
      page,
      (b) => {
        loneBoard(b, { group: 'feedback', fact: 'Changes requested' });
        if (agentArrived) {
          b.desktop.agentSend = true;
          b.desktop.agentDialogue = true;
          Object.assign(b.desktop.missions[0].members[0], {
            state: 'working',
            stage: 'active',
            pane: { agent: 'codex', state: 'waiting', harness: 'codex' },
            generation: 'g1',
            privateRoot: '/tmp/agent-root',
            pr: { number: 42, url: 'https://github.com/atelier/portail/pull/42', state: 'OPEN' },
          });
        }
      },
      true,
      true,
      { now },
    );
    attachCommitPull(rig.chat, { openThread: true });
    const browser = await links(page);
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
    await handoffBox(page).fill('Un long brouillon');
    agentArrived = true;
    await poll(page);
    const btn = pullSheet(page).getByRole('button', { name: 'Reprendre pour Codex' });
    await btn.scrollIntoViewIfNeeded();
    await btn.dblclick();
    const agentField = pullSheet(page).getByRole('textbox', { name: 'Message direct à Codex' });
    await expect(agentField).toBeVisible();
    await expect(agentField).toHaveValue('Un long brouillon');
    await expect(agentField).toBeFocused();
    expect(browser.opened).toEqual([]);
  });
