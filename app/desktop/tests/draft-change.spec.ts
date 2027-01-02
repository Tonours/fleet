import { createHash } from 'node:crypto';
import { expect, test, type Page } from '@playwright/test';
import { day, now, type Subject } from './beside';
import { draftFile, type DraftBehavior } from './draftChange';
import { small as smallPhone, unfit } from './phone';
import { choose, menu, poll, pressTool, visit } from './rig';
import { agent, lineOf, mending, part, planning, pr, read, ready, sheet, starting, worker } from './sheet';

const baseSha = 'a'.repeat(40);
const headSha = 'b'.repeat(40);

const building = (over: Parameters<typeof planning>[0] = {}) =>
  planning({
    phase: 'building',
    who: 'agent',
    action: 'its agent writes the code',
    thread: 'working',
    ...over,
  });

async function openOrderDraft(
  page: Page,
  order = building(),
  {
    agentChange = true,
    behavior,
    subjects,
    prepare,
  }: {
    agentChange?: boolean;
    behavior?: DraftBehavior;
    subjects?: Subject[];
    prepare?: NonNullable<Parameters<typeof read>[2]>['prepare'];
  } = {},
) {
  let chatRef: Parameters<NonNullable<NonNullable<Parameters<typeof read>[2]>['prepare']>>[0] | undefined;
  const rig = await read(page, order, {
    ...(subjects ? { subjects } : {}),
    adjust(board) {
      board.desktop.agentChange = agentChange;
    },
    prepare(chat) {
      chatRef = chat;
      if (behavior !== undefined && order.threadId) {
        chat.draftChange.byThread.set(order.threadId, behavior);
      }
      prepare?.(chat);
    },
  });
  return { rig, chat: chatRef! };
}

test('order sheet before first version offers Brouillon, shows metadata and diff without PR controls, and leaves exchange usable', { tag: '@flow' }, async ({ page }) => {
  const { rig, chat } = await openOrderDraft(page, building(), {
    behavior: {
      uncommitted: true,
      base: baseSha,
      head: headSha,
      at: new Date(now).toISOString(),
      files: [
        draftFile('src/auth/redirect.ts', {
          status: 'modified',
          additions: 5,
          deletions: 2,
          patch: '@@ -10,2 +10,5 @@\n export function afterLogin(next: string) {\n-  return "/";\n+  if (next.startsWith("/")) return next;\n+  return "/";\n }',
        }),
        draftFile('src/auth/newHelper.ts', {
          status: 'untracked',
          additions: 2,
          deletions: 0,
          patch: '@@ -0,0 +1,2 @@\n+export const defaultRoute = "/";\n+export const loginRoute = "/login";',
        }),
      ],
    },
  });

  const code = sheet(page).locator('[data-part=order-part][data-step=building]');
  const trigger = code.getByRole('button', { name: 'Voir le brouillon' });
  await expect(trigger).toBeVisible();
  expect(chat.draftChange.calls).toHaveLength(0);

  // Opening reads once and shows file count, +/-, uncommitted, read time and shared diff viewer.
  await trigger.click();
  const draft = code.locator('[data-part=draft-change]');
  await expect(draft).toBeVisible();
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeVisible();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('2 fichiers');
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('+7');
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('−2');
  await expect(draft.locator('[data-part=draft-meta]')).toContainText(/lu à \d\d:\d\d/);
  await expect(draft.locator('[data-part=draft-uncommitted]')).toHaveText('pas encore commité');
  expect(chat.draftChange.calls).toHaveLength(1);
  expect(chat.draftChange.calls[0]).toMatchObject({ thread: worker.id, page: 1 });

  // First file is unfolded automatically on desktop using shared .lines renderer.
  await expect(draft.locator('.lines')).toContainText('next.startsWith("/")');
  await expect(draft.locator('[data-row="src/auth/newHelper.ts"]')).toContainText('non suivi');

  // Not a version: no read mark, no merge, no judgement, no GitHub link or line comment controls.
  await expect(draft.getByRole('button', { name: /Marquer lu/ })).toHaveCount(0);
  await expect(draft.getByRole('button', { name: /Fusionner|Trancher/ })).toHaveCount(0);
  await expect(draft.getByRole('link', { name: /GitHub/ })).toHaveCount(0);
  await expect(draft.locator('[data-part=code-line][tabindex]')).toHaveCount(0);

  // Pressing L does not mark anything as read or create remarks.
  await page.keyboard.press('l');
  await expect(draft.locator('[data-part=mark]')).toHaveCount(0);

  // Existing exchange with the agent stays usable while the draft is open.
  const field = agent(page).getByRole('textbox');
  await expect(field).toBeVisible();
  await field.fill('Pense aussi au hash dans la redirection.');
  await expect(field).toHaveValue('Pense aussi au hash dans la redirection.');

  // No polling on subsequent board polls.
  await poll(page);
  await poll(page);
  expect(chat.draftChange.calls).toHaveLength(1);

  // Starting order (agent not started yet) does not offer Brouillon.
  void rig;
});

test('starting order without a live agent does not offer Brouillon', { tag: '@component' }, async ({ page }) => {
  await openOrderDraft(page, starting());
  await expect(sheet(page).getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);
});

test('published version with agent writing the next one keeps Brouillon discreet beside published change', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await openOrderDraft(page, mending(), {
    behavior: {
      uncommitted: true,
      files: [
        draftFile('src/auth/afterLogin.ts', {
          additions: 1,
          deletions: 0,
          patch: '@@ -1,1 +1,2 @@\n export const ok = true;\n+export const draftNext = true;',
        }),
      ],
    },
  });

  const change = sheet(page).locator('[data-part=order-part][data-step=building]');
  // Published PR change is present and untouched.
  const published = change.locator('[data-part=agent-pull]');
  await expect(published).toBeVisible();
  await expect(published).toContainText('afterLogin.ts');

  const draft = change.locator('[data-part=draft-change]');
  await expect(draft).toHaveAttribute('data-mode', 'secondary');
  await expect(draft).toContainText('Brouillon en cours');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();

  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeVisible();
  await expect(draft).toContainText('draftNext = true');
  // Published change remains mounted and distinct from the draft.
  await expect(published).toBeVisible();
  await expect(published).not.toContainText('draftNext = true');
  expect(chat.draftChange.calls).toHaveLength(1);

  // Ready order (waiting on owner merge, not agent writing) hides Brouillon.
});

test('PR shortcuts (L, J, K, C, B, Ctrl+Enter) never act on the published PR from inside Brouillon', { tag: '@flow' }, async ({ page }) => {
  const png = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC',
    'base64',
  );
  const sha = createHash('sha256').update(png).digest('hex');
  const imageRef = { digest: sha, bytes: png.length };
  let sentToAgent = 0;

  await page.setViewportSize({ width: 1440, height: 1000 });
  await read(page, mending(), {
    adjust(board) {
      board.desktop.agentChange = true;
      board.desktop.proofs = true;
    },
    prepare(chat) {
      chat.draftChange.byThread.set(worker.id, {
        uncommitted: true,
        files: [
          draftFile('src/auth/afterLogin.ts', {
            additions: 1,
            deletions: 0,
            patch: '@@ -1,1 +1,2 @@\n export const ok = true;\n+export const draftNext = true;',
          }),
          draftFile('src/only-in-draft.ts', {
            additions: 2,
            deletions: 0,
            patch: '@@ -0,0 +1,2 @@\n+export const localDraft = 1;\n+export const more = 2;',
          }),
        ],
      });
      const original = chat.handle;
      chat.handle = (q) => {
        if (q['agent-message']) sentToAgent += 1;
        if (q.proof && q.proof.number === pr.number && q.proof.action === 'detail') {
          return {
            version: 1,
            state: 'ok',
            visibility: 'PRIVATE',
            head: pr.head,
            seen: pr.head + '-seen',
            base: '0'.repeat(40),
            current: [
              {
                id: 1,
                head: pr.head,
                role: 'verification',
                at: new Date(now).toISOString(),
                images: [imageRef, imageRef],
                check: {
                  scenario: 'login-desk',
                  title: 'Redirection après connexion',
                  kind: 'ui',
                  result: 'passed',
                  steps: 'Ouvrir connexion.',
                  base: '0'.repeat(40),
                  data: 'jeu de test',
                  before: 'Avant.',
                  after: 'Après.',
                },
              },
            ],
            previous: [],
            other: [],
          } as unknown as ReturnType<typeof original>;
        }
        if (q['proof-file'] && q['proof-file'].number === pr.number) {
          return {
            version: 1,
            state: 'ok',
            visibility: 'PRIVATE',
            head: pr.head,
            seen: pr.head + '-seen',
            ...q['proof-file'],
            bytes: png.length,
            chunk: png.toString('base64'),
          } as unknown as ReturnType<typeof original>;
        }
        return original(q);
      };
    },
  });

  const result = part(page, 'Résultat');
  await expect(result.getByRole('button', { name: 'Après' })).toHaveAttribute('aria-pressed', 'true');

  const change = sheet(page).locator('[data-part=order-part][data-step=building]');
  const published = change.locator('[data-part=agent-pull]');
  await expect(published.locator('[data-part=code-line][tabindex]').first()).toBeVisible();

  // Leave one unsent line correction on the published PR so Ctrl+Enter would send if not blocked.
  await published.locator('[data-part=code-line][tabindex]').first().click();
  const remarkField = sheet(page).locator('[data-part=remark] textarea').first();
  await remarkField.fill('Note PR en attente.');
  await remarkField.press('Escape');
  await expect(sheet(page).getByRole('button', { name: /Renvoyer/ })).toBeVisible();

  const draft = change.locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(draft.locator('[data-row="src/auth/afterLogin.ts"] pre')).toBeVisible();
  await draft.locator('[data-row="src/only-in-draft.ts"] summary').click();
  await expect(draft.locator('[data-row="src/only-in-draft.ts"] pre')).toBeVisible();

  for (const rowPath of ['src/auth/afterLogin.ts', 'src/only-in-draft.ts']) {
    const pre = draft.locator(`[data-row="${rowPath}"] pre`);
    await pre.focus();
    await expect(pre).toBeFocused();
    for (const key of ['l', 'j', 'k', 'c', 'b', 'Control+Enter']) {
      await page.keyboard.press(key);
      await expect(pre).toBeFocused();
    }
  }

  expect(await page.evaluate(() => localStorage.getItem('fleet:files-read'))).toBeNull();
  await expect(result.getByRole('button', { name: 'Après' })).toHaveAttribute('aria-pressed', 'true');
  await expect(sheet(page).locator('[data-part=remark]')).toHaveCount(1);
  expect(sentToAgent).toBe(0);

  // After closing the draft (focus back on "Voir le brouillon"), B, L and Ctrl+Enter work again on the sheet.
  await draft.getByRole('button', { name: 'Fermer le brouillon' }).click();
  const reopen = draft.getByRole('button', { name: 'Voir le brouillon' });
  await expect(reopen).toBeFocused();

  await page.keyboard.press('b');
  await expect(result.getByRole('button', { name: 'Avant' })).toHaveAttribute('aria-pressed', 'true');

  await page.keyboard.press('l');
  await expect.poll(() => page.evaluate(() => localStorage.getItem('fleet:files-read'))).not.toBeNull();

  await reopen.focus();
  await expect(reopen).toBeFocused();
  await page.keyboard.press('Control+Enter');
  await expect.poll(() => sentToAgent).toBeGreaterThanOrEqual(1);
});

test('ready order waiting to merge does not offer Brouillon', { tag: '@component' }, async ({ page }) => {
  await openOrderDraft(page, ready());
  await expect(sheet(page).getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);
});

test('standalone agent page offers Brouillon only when the agent has a worktree', { tag: '@flow' }, async ({ page }) => {
  let chatRef: Parameters<NonNullable<Parameters<typeof day>[1]['prepare']>>[0] | undefined;
  await day(page, {
    subjects: [
      { id: 't-wt', agent: 'Nora', project: 'portail', slug: 'atelier-brouillon', branch: 'fleet/t-wt-atelier-brouillon', kept: false, said: 'J’avance sur le filtre.' },
      { id: 't-disc', agent: 'Léo', project: 'portail', slug: 'discussion-libre', branch: null, kept: false, said: 'On regarde les options.' },
      { id: 't-kept', agent: 'Mila', project: 'portail', slug: 'travail-garde', state: 'resolved', branch: 'fleet/t-kept-travail', kept: true, said: 'Fini.' },
      { id: 't-clean', agent: 'Sami', project: 'portail', slug: 'travail-nettoye', state: 'resolved', branch: 'fleet/t-clean-travail', kept: false, said: 'Fini.' },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      chatRef = chat;
      chat.draftChange.byThread.set('t-wt', {
        uncommitted: true,
        files: [draftFile('src/filters.ts', { additions: 3, deletions: 1, patch: '@@ -1 +1,3 @@\n-old\n+const filter = "actif";\n+export { filter };' })],
      });
      chat.draftChange.byThread.set('t-kept', {
        uncommitted: false,
        files: [draftFile('src/kept.ts', { additions: 1, deletions: 0, patch: '@@ -0,0 +1 @@\n+export const kept = 1;' })],
      });
    },
  });

  // Open agent with worktree from Aujourd'hui.
  await page.getByRole('button', { name: /Atelier brouillon/ }).click();
  const subjectRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
  await expect(subjectRegion).toBeVisible();
  const openBtn = subjectRegion.getByRole('button', { name: 'Voir le brouillon' });
  await expect(openBtn).toBeVisible();
  await openBtn.click();
  await expect(subjectRegion.locator('[data-part=draft-change]')).toContainText('const filter = "actif"');
  await expect(subjectRegion.locator('[data-part=draft-uncommitted]')).toHaveText('pas encore commité');
  expect(chatRef!.draftChange.calls).toHaveLength(1);

  // Open discussion agent (branch: null) -> no draft offer.
  await visit(page, 'Aujourd’hui');
  await page.getByRole('button', { name: /Discussion libre/ }).click();
  await expect(page.getByRole('region', { name: 'Conversation de l’agent' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);

  // Open resolved agent with kept worktree -> offers and reads Brouillon.
  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Mila/ }).click();
  const keptRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
  await expect(keptRegion.getByRole('button', { name: 'Voir le brouillon' })).toBeVisible();
  await keptRegion.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(keptRegion.locator('[data-part=draft-change]')).toContainText('export const kept = 1;');

  // Open resolved agent whose worktree was cleaned up (kept: false) -> no draft offer.
  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Sami/ }).click();
  await expect(page.getByRole('region', { name: 'Conversation de l’agent' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);
});

test('pagination (Lire la suite) and Relire keep the open file, scroll place and focus', { tag: '@flow' }, async ({ page }) => {
  const manyFiles = Array.from({ length: 24 }, (_, i) =>
    draftFile(`src/mod/file-${String(i + 1).padStart(2, '0')}.ts`, {
      additions: 12,
      deletions: 0,
      patch: [
        '@@ -0,0 +1,12 @@',
        ...Array.from({ length: 12 }, (_, l) => `+export const f${i + 1}_line_${l + 1} = ${l + 1};`),
      ].join('\n'),
    }),
  );
  let reads = 0;
  const { chat } = await openOrderDraft(page, building(), {
    behavior(query) {
      const pageNum = query.page ?? 1;
      if (pageNum === 1) reads += 1;
      const prepended =
        reads >= 2
          ? [draftFile('src/mod/aaa-new-file.ts', { additions: 1, deletions: 0, patch: '@@ -0,0 +1 @@\n+export const brandNew = true;' }), ...manyFiles]
          : manyFiles;
      const start = (pageNum - 1) * 20;
      const slice = prepended.slice(start, start + 20);
      return {
        version: 1,
        state: 'ok',
        at: new Date(now + reads * 60_000).toISOString(),
        base: baseSha,
        head: headSha,
        uncommitted: true,
        page: pageNum,
        total: prepended.length,
        more: start + slice.length < prepended.length,
        partial: false,
        files: slice,
      };
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('24 fichiers');
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toBeVisible();
  await expect(draft).toContainText('20 fichiers sur 24');

  // Load page 2 via Lire la suite.
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(draft.locator('[data-row="src/mod/file-22.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);

  // Open file-03.ts inside the folder and scroll down slightly.
  const file3 = draft.locator('[data-row="src/mod/file-03.ts"]');
  await file3.locator('summary').click();
  await expect(file3.locator('details')).toHaveAttribute('open', '');
  await expect(file3).toContainText('f3_line_1');

  const refresh = draft.getByRole('button', { name: 'Relire' });
  await refresh.focus();
  await expect(refresh).toBeFocused();
  const scroller = sheet(page);
  await scroller.evaluate((el) => {
    el.scrollTop = 180;
  });
  const topBefore = await refresh.evaluate((el) => el.getBoundingClientRect().top);

  // Trigger Relire while focused on Relire (a new file prepends on refresh!).
  await refresh.press('Enter');
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('25 fichiers');
  // Focus stays on Relire.
  await expect(refresh).toBeFocused();
  // Open file-03.ts stays open (did not collapse or jump to the newly prepended file).
  await expect(draft.locator('[data-row="src/mod/file-03.ts"] details')).toHaveAttribute('open', '');
  await expect(draft.locator('[data-row="src/mod/aaa-new-file.ts"] details')).not.toHaveAttribute('open', '');
  // Refresh button stays at the same vertical position (place preserved).
  await expect
    .poll(() => refresh.evaluate((el, before) => Math.abs(el.getBoundingClientRect().top - before), topBefore))
    .toBeLessThan(4);
  // Two pages re-read on refresh: initial p1, loadMore p2, refresh p1 + p2.
  expect(chat.draftChange.calls.map((c) => c.page)).toEqual([1, 2, 1, 2]);
});

test('returning from Aujourd’hui, another order or a tab keeps Relire, Lire la suite and in-flight opens working', { tag: '@flow' }, async ({ page }) => {
  const secondOrder = building({ id: 'ord-b', slug: 'second', title: 'Second ordre', threadId: 't1' });
  const makePage = (versionTag: number, pageNum: number) => {
    const all = Array.from({ length: 25 }, (_, i) =>
      draftFile(`src/mod/v${versionTag}-f-${String(i + 1).padStart(2, '0')}.ts`, {
        additions: 1,
        deletions: 0,
        patch: `@@ -0,0 +1 @@\n+export const v${versionTag}_${i + 1} = true;`,
      }),
    );
    const start = (pageNum - 1) * 20;
    const slice = all.slice(start, start + 20);
    return {
      version: 1 as const,
      state: 'ok' as const,
      at: new Date(now + versionTag * 60_000).toISOString(),
      base: baseSha,
      head: headSha,
      uncommitted: true,
      page: pageNum,
      total: all.length,
      more: start + slice.length < all.length,
      partial: false,
      files: slice,
    };
  };

  let rev = 1;
  let holdFirstOpen = false;
  let releaseOpen: (() => void) | null = null;
  await read(page, building(), {
    subjects: [
      worker,
      { id: 't1', agent: 'Nora', project: 'portail', slug: 'second', pane: { agent: 'Nora', state: 'working', harness: 'Claude' }, said: 'En cours.' },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      chat.factory.orders = [...chat.factory.orders, secondOrder];
      chat.draftChange.byThread.set(worker.id, (q) => makePage(rev, q.page ?? 1));
      chat.draftChange.byThread.set('t1', { files: [draftFile('src/other.ts')] });
      const orig = chat.handle;
      chat.handle = (q) => {
        if (q['agent-change'] && holdFirstOpen) {
          holdFirstOpen = false;
          const reply = orig(q);
          return new Promise((resolve) => {
            releaseOpen = () => resolve(reply);
          }) as ReturnType<typeof orig>;
        }
        return orig(q);
      };
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');

  // 1. Leave to Aujourd’hui while the first read is in flight, come back, and finish loading cleanly.
  holdFirstOpen = true;
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => releaseOpen !== null).toBe(true);
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'redirection').click();
  await sheet(page).waitFor();
  releaseOpen!();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('25 fichiers');
  await expect(draft.locator('[data-row="src/mod/v1-f-01.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Relire' })).toHaveAttribute('aria-disabled', 'false');

  // 2. Round-trip via Aujourd’hui, then Relire must succeed and re-enable.
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'redirection').click();
  await sheet(page).waitFor();
  rev = 2;
  await draft.getByRole('button', { name: 'Relire' }).click();
  await expect(draft.locator('[data-row="src/mod/v2-f-01.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Relire' })).toHaveAttribute('aria-disabled', 'false');

  // 3. Round-trip via another order, then Lire la suite must load page 2.
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'ord-b').click();
  await expect(sheet(page).getByRole('heading', { level: 1 })).toHaveText('Second ordre');
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'redirection').click();
  await expect(sheet(page).getByRole('heading', { level: 1 })).toHaveText(/Corriger la redirection/);
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(draft.locator('[data-row="src/mod/v2-f-25.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);

  // 4. Round-trip via Aujourd’hui and back by the top tab, then Relire must succeed.
  await visit(page, 'Aujourd’hui');
  await page.getByRole('navigation', { name: 'Travaux ouverts' }).getByRole('button', { name: /Corriger la redirection/ }).first().click();
  await sheet(page).waitFor();
  rev = 3;
  await draft.getByRole('button', { name: 'Relire' }).click();
  await expect(draft.locator('[data-row="src/mod/v3-f-01.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Relire' })).toHaveAttribute('aria-disabled', 'false');
});

test('worktree drift between pages warns clearly, removes dead Lire la suite and recovers on Relire', { tag: '@flow' }, async ({ page }) => {
  const makeFiles = (count: number, start = 1) =>
    Array.from({ length: count }, (_, i) =>
      draftFile(`src/mod/f-${String(start + i).padStart(2, '0')}.ts`, {
        additions: 3,
        deletions: 0,
        patch: `@@ -0,0 +1,3 @@\n+const f${start + i} = 1;\n+const b = 2;\n+const c = 3;`,
      }),
    );

  // Case A: a file disappears between page 1 and page 2 (41 -> 40).
  const all41 = makeFiles(41, 1);
  let filesNow = all41;
  let headNow = headSha;
  await openOrderDraft(page, building(), {
    behavior(query) {
      const pageNum = query.page ?? 1;
      const start = (pageNum - 1) * 20;
      const slice = filesNow.slice(start, start + 20);
      return {
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        base: baseSha,
        head: headNow,
        uncommitted: true,
        page: pageNum,
        total: filesNow.length,
        more: start + slice.length < filesNow.length,
        partial: false,
        files: slice,
      };
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('41 fichiers');

  // File f-01 leaves before page 2 is read.
  filesNow = all41.slice(1);
  await draft.getByRole('button', { name: 'Lire la suite' }).click();

  const drifted = draft.locator('[data-part=draft-drifted]');
  await expect(drifted).toBeVisible();
  await expect(drifted).toContainText(/changé entre deux pages/i);
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);
  // Header must NOT claim a complete 40-file list.
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('au moins');

  // Relire recovers the exact 40-file list cleanly.
  await draft.locator('[data-part=draft-drift-refresh]').click();
  await expect(drifted).toHaveCount(0);
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('40 fichiers');
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(draft.locator('[data-row="src/mod/f-21.ts"]')).toBeVisible();
  await expect(draft.locator('[data-row="src/mod/f-01.ts"]')).toHaveCount(0);

  // Case B: a file arrives between page 1 and page 2 (30 -> 31).
  await draft.getByRole('button', { name: 'Fermer le brouillon' }).click();
  const all30 = makeFiles(30, 1);
  filesNow = all30;
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('30 fichiers');

  filesNow = [draftFile('src/mod/f-00.ts', { additions: 1, deletions: 0 }), ...all30];
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(drifted).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);

  await draft.locator('[data-part=draft-drift-refresh]').click();
  await expect(drifted).toHaveCount(0);
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('31 fichiers');
  await expect(draft.locator('[data-row="src/mod/f-00.ts"]')).toBeVisible();

  // Case C: HEAD commit changes between page 1 and page 2 with identical count.
  headNow = 'c'.repeat(40);
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(drifted).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);
});

test('Relire keeps open files unfolded and focused when folder grouping appears (12 -> 13) and disappears (13 -> 12)', { tag: '@flow' }, async ({ page }) => {
  const base12 = Array.from({ length: 12 }, (_, i) =>
    draftFile(`src/mod/f-${String(i + 1).padStart(2, '0')}.ts`, {
      additions: 4,
      deletions: 0,
      patch: `@@ -0,0 +1,4 @@\n+const f${i + 1}_1 = 1;\n+const f${i + 1}_2 = 2;\n+const f${i + 1}_3 = 3;\n+const f${i + 1}_4 = 4;`,
    }),
  );
  const file13 = draftFile('src/mod/f-13.ts', {
    additions: 2,
    deletions: 0,
    patch: '@@ -0,0 +1,2 @@\n+const f13_1 = 1;\n+const f13_2 = 2;',
  });
  let filesNow = base12;
  await openOrderDraft(page, building(), {
    behavior: (query) => ({
      version: 1,
      state: 'ok',
      at: new Date(now).toISOString(),
      base: baseSha,
      head: headSha,
      uncommitted: true,
      page: query.page ?? 1,
      total: filesNow.length,
      more: false,
      partial: false,
      files: filesNow,
    }),
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(draft.locator('[data-row="src/mod/f-01.ts"] pre')).toBeVisible();
  await draft.locator('[data-row="src/mod/f-05.ts"] summary').click();
  await expect(draft.locator('[data-row="src/mod/f-05.ts"] pre')).toBeVisible();

  // Focus inside f-01.ts diff, then grow from 12 to 13 files (folder grouping appears).
  const pre1 = draft.locator('[data-row="src/mod/f-01.ts"] pre');
  await pre1.focus();
  await expect(pre1).toBeFocused();
  filesNow = [...base12, file13];
  await draft.getByRole('button', { name: 'Relire' }).evaluate((b) => (b as HTMLButtonElement).click());

  await expect(draft.locator('[data-part=draft-meta]')).toContainText('13 fichiers');
  await expect(draft.locator('[data-row="src/mod/"] details').first()).toHaveAttribute('open', '');
  await expect(draft.locator('[data-row="src/mod/f-01.ts"] pre')).toBeVisible();
  await expect(draft.locator('[data-row="src/mod/f-05.ts"] pre')).toBeVisible();
  await expect(draft.locator('[data-row="src/mod/f-01.ts"] pre')).toBeFocused();

  // Focus inside f-05.ts diff, then shrink from 13 back to 12 files (folder grouping disappears).
  const pre5 = draft.locator('[data-row="src/mod/f-05.ts"] pre');
  await pre5.focus();
  await expect(pre5).toBeFocused();
  filesNow = base12;
  await draft.getByRole('button', { name: 'Relire' }).evaluate((b) => (b as HTMLButtonElement).click());

  await expect(draft.locator('[data-part=draft-meta]')).toContainText('12 fichiers');
  await expect(draft.locator('[data-row="src/mod/"]')).toHaveCount(0);
  await expect(draft.locator('[data-row="src/mod/f-01.ts"] pre')).toBeVisible();
  await expect(draft.locator('[data-row="src/mod/f-05.ts"] pre')).toBeVisible();
  await expect(draft.locator('[data-row="src/mod/f-05.ts"] pre')).toBeFocused();
});

test('keyboard open, Escape, last Lire la suite and retry from unavailable keep focus inside Brouillon', { tag: '@flow' }, async ({ page }) => {
  const many25 = Array.from({ length: 25 }, (_, i) =>
    draftFile(`src/mod/f-${String(i + 1).padStart(2, '0')}.ts`, {
      additions: 2,
      deletions: 0,
      patch: `@@ -0,0 +1,2 @@\n+const k${i + 1} = 1;\n+export { k${i + 1} };`,
    }),
  );
  let available = false;
  await openOrderDraft(page, building(), {
    behavior(query) {
      if (!available) return { version: 1, state: 'unavailable' };
      const pageNum = query.page ?? 1;
      const start = (pageNum - 1) * 20;
      const slice = many25.slice(start, start + 20);
      return {
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        base: baseSha,
        head: headSha,
        uncommitted: true,
        page: pageNum,
        total: many25.length,
        more: start + slice.length < many25.length,
        partial: false,
        files: slice,
      };
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  const openBtn = draft.getByRole('button', { name: 'Voir le brouillon' });
  await openBtn.focus();
  await page.keyboard.press('Enter');

  // 1. Opening by keyboard keeps focus inside the draft even while unavailable, and Escape closes draft before sheet.
  await expect(draft.locator('[data-part=draft-problem]')).toBeVisible();
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(openBtn).toBeFocused();

  // 2. Reopen by keyboard, recover via Relire inside the problem panel: focus stays in draft and first file auto-unfolds.
  await page.keyboard.press('Enter');
  const problem = draft.locator('[data-part=draft-problem]');
  await expect(problem).toBeVisible();
  available = true;
  await problem.getByRole('button', { name: 'Relire' }).focus();
  await page.keyboard.press('Enter');
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('25 fichiers');
  await expect(draft.locator('pre')).toHaveCount(1);
  const focusAfterRetry = await page.evaluate(() => {
    const active = document.activeElement;
    return active !== document.body && !!active?.closest('[data-part=draft-change]');
  });
  expect(focusAfterRetry).toBe(true);

  // Tab from the draft heading reaches Relire.
  await draft.getByRole('heading', { name: 'Brouillon' }).focus();
  await page.keyboard.press('Tab');
  await expect(draft.getByRole('button', { name: 'Relire' })).toBeFocused();

  // 3. Pressing Enter on the last Lire la suite keeps focus inside the draft (never BODY), and Escape closes draft first.
  const more = draft.getByRole('button', { name: 'Lire la suite' });
  await more.focus();
  await page.keyboard.press('Enter');
  await expect(more).toHaveCount(0);
  await expect(draft.locator('[data-row="src/mod/f-21.ts"]')).toBeVisible();
  const focusAfterMore = await page.evaluate(() => {
    const active = document.activeElement;
    return active !== document.body && !!active?.closest('[data-part=draft-change]');
  });
  expect(focusAfterMore).toBe(true);

  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(openBtn).toBeFocused();
});

test('folder disappearing during Lire la suite, Relire or drift recovery keeps focus in Brouillon so Escape closes it', { tag: '@flow' }, async ({ page }) => {
  const all41 = Array.from({ length: 41 }, (_, i) =>
    draftFile(`src/mod/g-${String(i + 1).padStart(2, '0')}.ts`, {
      additions: 2,
      deletions: 0,
      patch: `@@ -0,0 +1,2 @@\n+const g${i + 1} = 1;\n+export { g${i + 1} };`,
    }),
  );
  let filesNow = all41;
  let goneNow = false;
  await openOrderDraft(page, building(), {
    behavior(query) {
      if (goneNow) return { version: 1, state: 'gone' };
      const pageNum = query.page ?? 1;
      const start = (pageNum - 1) * 20;
      const slice = filesNow.slice(start, start + 20);
      return {
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        base: baseSha,
        head: headSha,
        uncommitted: true,
        page: pageNum,
        total: filesNow.length,
        more: start + slice.length < filesNow.length,
        partial: false,
        files: slice,
      };
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  const openBtn = draft.getByRole('button', { name: 'Voir le brouillon' });

  // 1. Folder disappears during Lire la suite (keyboard Enter).
  await openBtn.click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('41 fichiers');
  goneNow = true;
  await draft.getByRole('button', { name: 'Lire la suite' }).focus();
  await page.keyboard.press('Enter');
  await expect(draft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(openBtn).toBeFocused();

  // 2. Folder disappears during Relire while focus is in an open diff.
  goneNow = false;
  await openBtn.click();
  const pre = draft.locator('pre').first();
  await pre.focus();
  await expect(pre).toBeFocused();
  goneNow = true;
  await draft.getByRole('button', { name: 'Relire' }).evaluate((b) => (b as HTMLButtonElement).click());
  await expect(draft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(openBtn).toBeFocused();

  // 3. Folder disappears during Relire le brouillon after page drift.
  goneNow = false;
  filesNow = all41;
  await openBtn.click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('41 fichiers');
  filesNow = all41.slice(1);
  await draft.getByRole('button', { name: 'Lire la suite' }).focus();
  await page.keyboard.press('Enter');
  await expect(draft.locator('[data-part=draft-drifted]')).toBeVisible();
  await expect(draft.locator('[data-part=draft-drift-refresh]')).toBeFocused();
  goneNow = true;
  await page.keyboard.press('Enter');
  await expect(draft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(openBtn).toBeFocused();
});

test('per-file notices explain secret (name only), binary, tooLarge, truncated patch and partial list', { tag: '@component' }, async ({ page }) => {
  await openOrderDraft(page, building(), {
    behavior: {
      uncommitted: false,
      partial: true,
      files: [
        draftFile('.env.production', { secret: true, additions: null, deletions: null, patch: null }),
        draftFile('assets/logo.png', { binary: true, additions: null, deletions: null, patch: null }),
        draftFile('data/huge.json', { tooLarge: true, additions: 15000, deletions: 0, patch: null }),
        draftFile('src/long.ts', {
          partial: true,
          additions: 120,
          deletions: 4,
          patch: '@@ -1 +1,2 @@\n+const firstPart = true;',
        }),
      ],
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();

  await expect(draft.locator('[data-part=draft-partial]')).toContainText('Liste partielle');
  await expect(draft.locator('[data-part=draft-uncommitted]')).toHaveCount(0);

  // Secret: name only, secret badge, clear notice, no lines or counts.
  const secretRow = draft.locator('[data-row=".env.production"]');
  await expect(secretRow).toContainText('.env.production');
  await expect(secretRow).toContainText('secret');
  await secretRow.locator('summary').click();
  await expect(secretRow.locator('[data-part=draft-file-note]')).toContainText('seul son nom est affiché');
  await expect(secretRow.locator('.lines')).toHaveCount(0);

  // Binary: binaire badge & notice.
  const binaryRow = draft.locator('[data-row="assets/logo.png"]');
  await expect(binaryRow).toContainText('binaire');
  await binaryRow.locator('summary').click();
  await expect(binaryRow.locator('[data-part=draft-file-note]')).toContainText('binaire');

  // Too large: trop long badge & notice.
  const largeRow = draft.locator('[data-row="data/huge.json"]');
  await expect(largeRow).toContainText('trop long');
  await largeRow.locator('summary').click();
  await expect(largeRow.locator('[data-part=draft-file-note]')).toContainText('trop long');

  // Truncated patch: extrait badge & notice under the diff, exact line counts without "au moins".
  const partialRow = draft.locator('[data-row="src/long.ts"]');
  await expect(partialRow).toContainText('extrait');
  await expect(partialRow).toContainText('+120');
  await expect(partialRow).toContainText('−4');
  await expect(partialRow).not.toContainText('au moins');
  await expect(partialRow.locator('.lines')).toContainText('firstPart = true');
  await expect(partialRow.locator('[data-part=draft-file-note]')).toContainText('tronqué');
});

test('file-level partial reports uncompared renames/mode-only accurately and empty partial list never claims no changes', { tag: '@component' }, async ({ page }) => {
  let emptyPartial = false;
  await openOrderDraft(page, building(), {
    behavior: () =>
      emptyPartial
        ? {
            version: 1,
            state: 'ok',
            at: new Date(now).toISOString(),
            base: baseSha,
            head: headSha,
            uncommitted: false,
            page: 1,
            total: 0,
            more: false,
            partial: true,
            files: [],
          }
        : {
            version: 1,
            state: 'ok',
            at: new Date(now).toISOString(),
            base: baseSha,
            head: headSha,
            uncommitted: true,
            page: 1,
            total: 4,
            more: false,
            partial: false,
            files: [
              draftFile('a/renamed-unread.ts', {
                status: 'renamed',
                previousPath: 'old/was.ts',
                partial: true,
                patch: null,
                additions: null,
                deletions: null,
              }),
              draftFile('b/renamed-pure.ts', {
                status: 'renamed',
                previousPath: 'old/pure.ts',
                partial: false,
                patch: null,
                additions: 0,
                deletions: 0,
              }),
              draftFile('c/long.ts', {
                partial: true,
                additions: 120,
                deletions: 4,
                patch: '@@ -1 +1,2 @@\n+const cutHere = true;',
              }),
              draftFile('d/chmod.sh', {
                status: 'modified',
                partial: true,
                additions: 0,
                deletions: 0,
                patch: null,
              }),
            ],
          },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();

  // Header total has "au moins" because a/renamed-unread.ts has null counts.
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('au moins +120');

  // Uncompared rename says "pas pu être comparé", never "sans ligne modifiée".
  const unreadRename = draft.locator('[data-row="a/renamed-unread.ts"]');
  await unreadRename.locator('summary').click();
  await expect(unreadRename.locator('[data-part=draft-file-note]')).toContainText('pas pu être comparé');
  await expect(unreadRename.locator('[data-part=draft-file-note]')).not.toContainText('sans ligne modifiée');

  // Pure rename (partial: false) says "sans ligne modifiée".
  const pureRename = draft.locator('[data-row="b/renamed-pure.ts"]');
  await pureRename.locator('summary').click();
  await expect(pureRename.locator('[data-part=draft-file-note]')).toContainText('sans ligne modifiée');

  // Truncated patch file has exact counts without "au moins".
  const longRow = draft.locator('[data-row="c/long.ts"]');
  await expect(longRow).toContainText('+120');
  await expect(longRow).not.toContainText('au moins');

  // Mode-only file has no misleading "au moins +0 −0" and reports "pas pu être comparé".
  const chmodRow = draft.locator('[data-row="d/chmod.sh"]');
  await chmodRow.locator('summary').click();
  await expect(chmodRow).not.toContainText('au moins');
  await expect(chmodRow).not.toContainText('+0');
  await expect(chmodRow.locator('[data-part=draft-file-note]')).toContainText('pas pu être comparé');

  // Empty + partial list never claims "Aucun changement dans le dossier de travail".
  emptyPartial = true;
  await draft.getByRole('button', { name: 'Relire' }).click();
  await expect(draft.locator('[data-part=draft-partial]')).toBeVisible();
  await expect(draft.locator('[data-part=draft-empty]')).toHaveCount(0);
  await expect(draft).not.toContainText('Aucun changement dans le dossier de travail');
});

test('renamed and copied files always show their previous path whether modified or not', { tag: '@component' }, async ({ page }) => {
  await openOrderDraft(page, building(), {
    behavior: {
      uncommitted: true,
      files: [
        draftFile('b/renamed-edited.ts', {
          status: 'renamed',
          previousPath: 'old/edited-was.ts',
          additions: 2,
          deletions: 1,
          patch: '@@ -1 +1,2 @@\n-const a = 1;\n+const a = 2;\n+export { a };',
        }),
        draftFile('a/renamed-pure.ts', {
          status: 'renamed',
          previousPath: 'old/pure-was.ts',
          additions: 0,
          deletions: 0,
          patch: null,
        }),
        draftFile('c/copied-edited.ts', {
          status: 'copied',
          previousPath: 'old/source.ts',
          additions: 1,
          deletions: 0,
          patch: '@@ -1 +1,2 @@\n export const base = 1;\n+export const copy = 2;',
        }),
      ],
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();

  const edited = draft.locator('[data-row="b/renamed-edited.ts"]');
  await expect(edited).toContainText('depuis old/edited-was.ts');
  await expect(edited.locator('.lines')).toContainText('const a = 2;');

  const pure = draft.locator('[data-row="a/renamed-pure.ts"]');
  await expect(pure).toContainText('depuis old/pure-was.ts');

  const copied = draft.locator('[data-row="c/copied-edited.ts"]');
  await expect(copied).toContainText('depuis old/source.ts');
});

test('non-ok states (refused, gone, unavailable) and transport errors each show a helpful sentence and an exit', { tag: '@flow' }, async ({ page }) => {
  const cases: { behavior: DraftBehavior; expected: RegExp; hasRetry: boolean }[] = [
    { behavior: { state: 'refused' }, expected: /pas accessible/i, hasRetry: false },
    { behavior: { state: 'gone' }, expected: /n’existe plus/i, hasRetry: false },
    { behavior: { state: 'unavailable' }, expected: /momentanément indisponible/i, hasRetry: true },
    { behavior: 'timeout', expected: /expiré/i, hasRetry: true },
  ];

  let current: DraftBehavior = cases[0].behavior;
  await openOrderDraft(page, building(), {
    behavior: () => {
      if (typeof current === 'string') return current;
      if ('state' in current) return { version: 1, state: current.state };
      return { version: 1, state: 'unavailable' };
    },
  });

  const code = sheet(page).locator('[data-part=order-part][data-step=building]');
  for (const item of cases) {
    current = item.behavior;
    await code.getByRole('button', { name: 'Voir le brouillon' }).click();
    const problem = code.locator('[data-part=draft-problem]');
    await expect(problem).toBeVisible();
    await expect(problem).toContainText(item.expected);
    if (item.hasRetry) {
      await expect(problem.getByRole('button', { name: 'Relire' })).toBeVisible();
    }
    const closeBtn = problem.getByRole('button', { name: 'Fermer le brouillon' });
    await expect(closeBtn).toBeVisible();
    await closeBtn.click();
    await expect(code.getByRole('button', { name: 'Voir le brouillon' })).toBeFocused();
  }
});

test('closing cancels an in-flight read and a late reply from another epoch or another agent never displays', { tag: '@flow' }, async ({ page }) => {
  const firstOrder = building({ id: 'ord-a', slug: 'premier', title: 'Premier ordre', threadId: 't0' });
  const secondOrder = building({ id: 'ord-b', slug: 'second', title: 'Second ordre', threadId: 't1' });
  const pending: { thread: string; epoch: string; release: () => void }[] = [];
  let epochNow = 'epoch-1';
  let firstReads = 0;

  await read(page, firstOrder, {
    subjects: [
      worker,
      { id: 't1', agent: 'Nora', project: 'portail', slug: 'second', pane: { agent: 'Nora', state: 'working', harness: 'Claude' }, said: 'En cours.' },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
      board.desktop.feed.cursor.epoch = epochNow;
      board.desktop.history.epoch = epochNow;
    },
    prepare(chat) {
      chat.factory.orders = [firstOrder, secondOrder];
      chat.draftChange.byThread.set('t0', (q) => {
        firstReads += 1;
        const tag = firstReads === 1 ? 'STALE_CANCELLED_OPEN' : `FRESH_OPEN_${firstReads}_${q.epoch}`;
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          base: baseSha,
          head: headSha,
          uncommitted: true,
          page: 1,
          total: 1,
          more: false,
          partial: false,
          files: [draftFile(`src/${tag}.ts`, { patch: `@@ -0,0 +1 @@\n+const marker = "${tag}";` })],
        };
      });
      chat.draftChange.byThread.set('t1', {
        uncommitted: true,
        files: [draftFile('src/second.ts', { patch: '@@ -0,0 +1 @@\n+const SECOND_AGENT = 2;' })],
      });
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q['agent-change']) {
          const reply = prev(q);
          return new Promise((resolve) => {
            pending.push({ thread: q['agent-change']!.thread, epoch: q['agent-change']!.epoch, release: () => resolve(reply) });
          }) as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });

  // 1. Close while in flight cancels: even after reopening immediately, the late reply from the closed open never displays.
  const code = sheet(page).locator('[data-part=order-part][data-step=building]');
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const cancelledOpen = pending.shift()!;
  await code.getByRole('button', { name: 'Fermer le brouillon' }).click();
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const secondOpen = pending.shift()!;
  cancelledOpen.release();
  // Give microtasks a chance by verifying the second request's loading state is still active and stale text is absent.
  await expect(code.locator('[data-part=draft-loading]')).toBeVisible();
  await expect(code).not.toContainText('STALE_CANCELLED_OPEN');
  secondOpen.release();
  await expect(code).toContainText('FRESH_OPEN_2_epoch-1');
  await expect(code).not.toContainText('STALE_CANCELLED_OPEN');

  // 2. Epoch changes while in flight: reopening on epoch-2 ignores the late reply from epoch-1.
  await code.getByRole('button', { name: 'Relire' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const staleEpoch = pending.shift()!;
  epochNow = 'epoch-2';
  await poll(page);
  if (!(await sheet(page).isVisible())) {
    await visit(page, 'Aujourd’hui');
    await lineOf(page, 'ord-a').click();
    await sheet(page).waitFor();
  }
  await expect(code.getByRole('button', { name: 'Voir le brouillon' })).toBeVisible();
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const freshEpoch = pending.shift()!;
  staleEpoch.release();
  await expect(code.locator('[data-part=draft-loading]')).toBeVisible();
  await expect(code).not.toContainText('epoch-1');
  freshEpoch.release();
  await expect(code).toContainText('epoch-2');

  // 3. Switch to another order while in flight: late reply from first agent never appears on second agent.
  await code.getByRole('button', { name: 'Relire' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const staleAgent = pending.shift()!;
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'ord-b').click();
  await expect(sheet(page).getByRole('heading', { level: 1 })).toHaveText('Second ordre');
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => pending.length).toBe(1);
  const secondAgent = pending.shift()!;
  staleAgent.release();
  await expect(code.locator('[data-part=draft-loading]')).toBeVisible();
  await expect(sheet(page)).not.toContainText('FRESH_OPEN_');
  secondAgent.release();
  await expect(sheet(page)).toContainText('SECOND_AGENT');
});

test('open draft stays open with focus preserved across agent questions, daemon restart and arriving version', { tag: '@flow' }, async ({ page }) => {
  let reads = 0;
  let chatRef!: Parameters<NonNullable<NonNullable<Parameters<typeof read>[2]>['prepare']>>[0];
  await read(page, mending(), {
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      chatRef = chat;
      chat.draftChange.byThread.set(worker.id, () => {
        reads += 1;
        return {
          version: 1,
          state: 'ok',
          at: new Date(now + reads * 60_000).toISOString(),
          base: baseSha,
          head: headSha,
          uncommitted: true,
          page: 1,
          total: 1,
          more: false,
          partial: false,
          files: [draftFile('src/keep-open.ts', { patch: `@@ -0,0 +1 @@\n+export const readCount = ${reads};` })],
        };
      });
    },
  });

  const draft = sheet(page).locator('[data-part=draft-change]');
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  const pre = draft.locator('[data-row="src/keep-open.ts"] pre');
  await pre.focus();
  await expect(pre).toBeFocused();

  // 1. Agent asks a question: who flips to fleet (Chief), then owner (user).
  chatRef.factory.orders = [
    {
      ...chatRef.factory.orders[0],
      who: 'fleet',
      thread: 'blocked',
      movedAt: now + 1,
      action: 'the Chief answers its question, or hands it to you: `fleet context --question q1`',
    },
  ];
  await poll(page);
  await expect(draft).toHaveAttribute('data-open', '');
  await expect(pre).toBeFocused();

  chatRef.factory.orders = [
    {
      ...chatRef.factory.orders[0],
      who: 'owner',
      thread: 'blocked',
      movedAt: now + 2,
      action: 'answer its question: `fleet context --question q1`',
    },
  ];
  await poll(page);
  await expect(draft).toHaveAttribute('data-open', '');
  await expect(pre).toBeFocused();

  // 2. Daemon restarts and re-reads the PR: who becomes fleet with stale: true, then returns to agent.
  chatRef.factory.orders = [
    {
      ...chatRef.factory.orders[0],
      who: 'fleet',
      stale: true,
      thread: 'working',
      movedAt: now + 3,
      action: 'reads the PR again after its start',
    },
  ];
  await poll(page);
  await expect(draft).toHaveAttribute('data-open', '');
  await expect(pre).toBeFocused();
  // Zero polling on restart; manual Relire still reads cleanly.
  expect(chatRef.draftChange.calls).toHaveLength(1);
  await draft.getByRole('button', { name: 'Relire' }).click();
  await expect(draft).toContainText('readCount = 2');

  // 3. Version moves to GitHub checking while open: draft is never yanked away and closing keeps focus on the sheet.
  await pre.focus();
  await expect(pre).toBeFocused();
  chatRef.factory.orders = [
    {
      ...chatRef.factory.orders[0],
      phase: 'checking',
      who: 'github',
      stale: false,
      movedAt: now + 4,
      action: 'checks.required: tests runs',
    },
  ];
  await poll(page);
  await expect(sheet(page)).toContainText('GitHub vérifie cette version');
  await expect(draft).toHaveAttribute('data-open', '');
  await expect(pre).toBeFocused();

  await draft.getByRole('button', { name: 'Fermer le brouillon' }).click();
  await expect(draft).toHaveCount(0);
  await expect
    .poll(() =>
      page.evaluate(() => {
        const active = document.activeElement;
        return active !== document.body && !!active?.closest('[data-part=sheet]');
      }),
    )
    .toBe(true);
});

test('open draft on agent page transitions to gone with Fermer and keeps focus without polling when folder is cleaned', { tag: '@flow' }, async ({ page }) => {
  let cleaned = false;
  let agentChat!: Parameters<NonNullable<Parameters<typeof day>[1]['prepare']>>[0];
  await day(page, {
    subjects: [{ id: 't-wt', agent: 'Nora', project: 'portail', slug: 'atelier-brouillon', branch: 'fleet/t', kept: false, said: 'J’avance.' }],
    adjust(board) {
      board.desktop.agentChange = true;
      if (cleaned) {
        for (const m of board.desktop.missions.flatMap((one) => one.members)) {
          if (m.id === 't-wt') Object.assign(m, { state: 'resolved', kept: false });
        }
      }
    },
    prepare(chat) {
      agentChat = chat;
      chat.draftChange.byThread.set('t-wt', {
        uncommitted: true,
        files: [draftFile('src/old-agent-draft.ts', { patch: '@@ -0,0 +1 @@\n+export const oldAgentDraft = 1;' })],
      });
    },
  });

  await page.getByRole('button', { name: /Atelier brouillon/ }).click();
  const agentDraft = page.locator('[data-part=draft-change]:visible');
  await agentDraft.getByRole('button', { name: 'Voir le brouillon' }).click();
  const agentPre = agentDraft.locator('pre').first();
  await agentPre.focus();
  await expect(agentPre).toBeFocused();
  expect(agentChat.draftChange.calls).toHaveLength(1);

  cleaned = true;
  await poll(page);
  await expect(agentDraft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(agentDraft).toContainText('Le dossier de travail de cet agent n’existe plus.');
  await expect(agentDraft).not.toContainText('oldAgentDraft');
  expect(agentChat.draftChange.calls).toHaveLength(1);
  await expect(agentDraft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(agentDraft).toHaveCount(0);
});

test('open draft on order sheet transitions to gone with Fermer and keeps focus without polling when delivered or thread vanishes', { tag: '@flow' }, async ({ page }) => {
  let orderChat!: Parameters<NonNullable<NonNullable<Parameters<typeof read>[2]>['prepare']>>[0];
  await read(page, mending(), {
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      orderChat = chat;
      chat.draftChange.byThread.set(worker.id, {
        uncommitted: true,
        files: [draftFile('src/old-order-draft.ts', { patch: '@@ -0,0 +1 @@\n+export const oldOrderDraft = 1;' })],
      });
    },
  });

  const orderDraft = sheet(page).locator('[data-part=draft-change]');
  await orderDraft.getByRole('button', { name: 'Voir le brouillon' }).click();
  const orderPre = orderDraft.locator('pre').first();
  await orderPre.focus();
  await expect(orderPre).toBeFocused();
  expect(orderChat.draftChange.calls).toHaveLength(1);

  const was = orderChat.factory.orders[0];
  orderChat.factory.orders = [
    { ...was, closedAt: now + 1, movedAt: now + 1, phase: 'delivered', who: 'nobody' } as unknown as typeof was,
  ];
  await poll(page);
  await expect(orderDraft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(orderDraft).toContainText('Le dossier de travail de cet agent n’existe plus.');
  await expect(orderDraft).not.toContainText('oldOrderDraft');
  expect(orderChat.draftChange.calls).toHaveLength(1);
  await expect(orderDraft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(orderDraft).toHaveCount(0);

  // Thread disappears (thread: null, threadId: null) also transitions cleanly to gone without polling.
  orderChat.factory.orders = [was];
  await poll(page);
  await orderDraft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await orderDraft.locator('pre').first().focus();
  const callsBeforeVanish = orderChat.draftChange.calls.length;
  orderChat.factory.orders = [
    { ...was, thread: null, threadId: null, movedAt: now + 2 } as unknown as typeof was,
  ];
  await poll(page);
  await expect(orderDraft.locator('[data-part=draft-problem][data-state=gone]')).toBeVisible();
  await expect(orderDraft).not.toContainText('oldOrderDraft');
  expect(orderChat.draftChange.calls).toHaveLength(callsBeforeVanish);
  await expect(orderDraft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(orderDraft).toHaveCount(0);
});

test('older daemon without desktop.agentChange shows nothing on an order sheet and makes zero requests', { tag: '@component' }, async ({ page }) => {
  const { chat } = await openOrderDraft(page, building(), { agentChange: false });
  await expect(sheet(page).getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);
  expect(chat.draftChange.calls).toHaveLength(0);
});

test('older daemon without desktop.agentChange shows nothing on a standalone agent page', { tag: '@component' }, async ({ page }) => {
  await day(page, {
    subjects: [{ id: 't-wt', agent: 'Nora', project: 'portail', slug: 'ancien-daemon', branch: 'fleet/t-wt', said: 'Ok.' }],
    adjust(board) {
      board.desktop.agentChange = false;
    },
  });
  await page.getByRole('button', { name: /Ancien daemon/ }).click();
  await expect(page.getByRole('region', { name: 'Conversation de l’agent' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Voir le brouillon' })).toHaveCount(0);
});

test('window connected to another machine reads Brouillon there and ignores late replies after switching machines', { tag: '@flow' }, async ({ page }) => {
  let releaseLocal!: () => void;
  let callIndex = 0;

  await openOrderDraft(page, building(), {
    prepare(chat) {
      const original = chat.handle;
      chat.handle = (q) => {
        if (q['agent-change']) {
          callIndex += 1;
          if (callIndex === 1) {
            return new Promise((resolve) => {
              releaseLocal = () =>
                resolve({
                  version: 1,
                  state: 'ok',
                  at: new Date(now).toISOString(),
                  base: baseSha,
                  head: headSha,
                  uncommitted: true,
                  page: 1,
                  total: 1,
                  more: false,
                  partial: false,
                  files: [draftFile('src/stale-local.ts', { patch: '@@ -0,0 +1 @@\n+const STALE_LOCAL = true;' })],
                } as unknown as ReturnType<typeof original>);
            }) as ReturnType<typeof original>;
          }
          return {
            version: 1,
            state: 'ok',
            at: new Date(now).toISOString(),
            base: baseSha,
            head: headSha,
            uncommitted: true,
            page: 1,
            total: 1,
            more: false,
            partial: false,
            files: [draftFile('src/remote-host.ts', { patch: '@@ -0,0 +1 @@\n+export const onMacbookWork = true;' })],
          } as unknown as ReturnType<typeof original>;
        }
        return original(q);
      };
    },
  });

  // Start reading on local, then switch the window to macbook-work before local replies.
  const code = sheet(page).locator('[data-part=order-part][data-step=building]');
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect.poll(() => callIndex).toBe(1);

  await choose(page, 'macbook-work');
  await expect(page.getByRole('button', { name: /Machine : macbook-work/ })).toBeVisible();
  releaseLocal();
  await expect(page.getByText('STALE_LOCAL')).toHaveCount(0);

  // Open the order on macbook-work and read Brouillon from that connected machine.
  await visit(page, 'Aujourd’hui');
  await lineOf(page, 'redirection').click();
  await sheet(page).waitFor();
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(code.locator('[data-part=draft-change]')).toContainText('onMacbookWork = true');
  await expect(code.locator('[data-part=draft-change]')).not.toContainText('STALE_LOCAL');
  expect(callIndex).toBe(2);
});

test('no file text leaks into localStorage, sessionStorage, URL or console logs', { tag: '@component' }, async ({ page }) => {
  const canary = 'CANARY_DRAFT_CONTENT_7731_NEVER_STORE';
  const canaryPath = 'src/canary_file_7731.ts';
  const logs: string[] = [];
  page.on('console', (msg) => logs.push(msg.text()));

  await openOrderDraft(page, building(), {
    behavior: {
      uncommitted: true,
      files: [
        draftFile(canaryPath, {
          additions: 1,
          deletions: 0,
          patch: `@@ -0,0 +1 @@\n+export const token = "${canary}";`,
        }),
      ],
    },
  });

  const code = sheet(page).locator('[data-part=order-part][data-step=building]');
  await code.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(code.locator('.lines')).toContainText(canary);

  const storageDump = await page.evaluate(() => ({
    local: JSON.stringify(Object.entries(localStorage)),
    session: JSON.stringify(Object.entries(sessionStorage)),
    href: location.href,
  }));
  expect(storageDump.local).not.toContain(canary);
  expect(storageDump.local).not.toContain(canaryPath);
  expect(storageDump.session).not.toContain(canary);
  expect(storageDump.session).not.toContain(canaryPath);
  expect(storageDump.href).not.toContain(canary);
  expect(storageDump.href).not.toContain(canaryPath);
  expect(logs.join('\n')).not.toContain(canary);
});

test.describe('phone viewports (portrait 390x844 and landscape 844x390 with touch)', () => {
  test.use({ isMobile: true, hasTouch: true });

  for (const [label, viewport] of [
    ['portrait 390x844', { width: 390, height: 844 }],
    ['landscape 844x390', { width: 844, height: 390 }],
  ] as const) {
    test(`Brouillon works cleanly by touch on ${label}`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize(viewport);
      await openOrderDraft(page, building(), {
        behavior: {
          uncommitted: true,
          files: [
            draftFile('src/phone/layout.ts', {
              additions: 2,
              deletions: 1,
              patch:
                '@@ -1 +1,2 @@\n-const narrow = true;\n+const longHorizontalLine = "abcdefghijklmnopqrstuvwxyz0123456789_very_long_identifier_for_sideways_scroll";\n+export { longHorizontalLine };',
            }),
            draftFile('.env.local', { secret: true, additions: null, deletions: null, patch: null }),
          ],
        },
      });

      const code = sheet(page).locator('[data-part=order-part][data-step=building]');
      const trigger = code.getByRole('button', { name: 'Voir le brouillon' });
      await expect(trigger).toBeVisible();
      await trigger.tap();

      const draft = code.locator('[data-part=draft-change]');
      await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeVisible();
      await expect(draft.locator('[data-part=draft-uncommitted]')).toHaveText('pas encore commité');

      // On phone (opens = 0), unfold the file by touch and verify diff + touch target sizes.
      const row = draft.locator('[data-row="src/phone/layout.ts"] summary');
      await row.tap();
      await expect(draft.locator('.lines')).toContainText('longHorizontalLine');

      // Page itself does not overflow horizontally.
      const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      expect(overflow).toBeLessThanOrEqual(1);

      // Every control on the page (including inside draft) meets >= 44 px touch target and stays within viewport.
      expect(await unfit(page)).toEqual([]);

      // Close by touch.
      await draft.getByRole('button', { name: 'Fermer le brouillon' }).tap();
      await expect(code.getByRole('button', { name: 'Voir le brouillon' })).toBeVisible();
    });
  }
});

test('placed work opens from Tous les sujets, the day and search with its draft and no field, jump or act', { tag: '@flow' }, async ({ page }) => {
  let chatRef: Parameters<NonNullable<Parameters<typeof day>[1]['prepare']>>[0] | undefined;
  const rig = await day(page, {
    subjects: [
      {
        id: 't-remote',
        agent: 'Nora',
        project: 'portail',
        slug: 'export-distant',
        branch: 'fleet/t-remote-export-distant',
        kept: false,
        remote: true,
      },
      {
        id: 't-remote-stalled',
        agent: 'Nora',
        project: 'portail',
        slug: 'suivi-silencieux',
        branch: 'fleet/t-remote-stalled',
        kept: false,
        remote: true,
        activity: { tool: 'Bash', at: new Date(now - 14 * 60_000).toISOString(), stalled: true },
      },
      {
        id: 't-remote-done',
        agent: 'Nora',
        project: 'portail',
        slug: 'travail-distant-fini',
        state: 'resolved',
        stage: 'done',
        branch: 'fleet/t-remote-done',
        kept: true,
        remote: true,
      },
      {
        id: 't-remote-blocked',
        agent: 'Nora',
        project: 'portail',
        slug: 'terminal-distant',
        branch: 'fleet/t-remote-blocked',
        kept: false,
        remote: true,
        pane: { agent: null, state: 'blocked', harness: '' },
      },
      {
        id: 't-remote-asked',
        agent: 'Nora',
        project: 'portail',
        slug: 'question-distante',
        branch: 'fleet/t-remote-asked',
        kept: false,
        remote: true,
      },
    ],
    asks: [{ id: 'q-rem', of: 't-remote-asked', text: 'Question distante ?' }],
    adjust(board) {
      board.desktop.agentChange = true;
      board.desktop.jump = true;
    },
    prepare(chat) {
      chatRef = chat;
      chat.draftChange.byThread.set('t-remote', {
        uncommitted: true,
        files: [
          draftFile('src/remote/export.ts', {
            additions: 2,
            deletions: 0,
            patch: '@@ -0,0 +1,2 @@\n+export const remoteExport = true;\n+export const format = "csv";',
          }),
        ],
      });
      chat.draftChange.byThread.set('t-remote-done', {
        uncommitted: false,
        files: [
          draftFile('src/remote/done.ts', {
            additions: 1,
            deletions: 0,
            patch: '@@ -0,0 +1 @@\n+export const remoteDone = true;',
          }),
        ],
      });
    },
  });

  const remoteNotice = 'Ce travail continue sur une autre machine : tu peux seulement le lire d’ici.';

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Export distant/ }).click();
  const subjectRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
  await expect(subjectRegion).toBeVisible();
  await expect(subjectRegion).toContainText(remoteNotice);
  await expect(subjectRegion.getByRole('textbox')).toHaveCount(0);
  await expect(subjectRegion.getByRole('button', { name: /Écrire à l’agent|Demander une suite au Chief|Y répondre|Relancer/ })).toHaveCount(0);

  const aside = page.getByRole('complementary', { name: /Discussion · Export distant/ });
  await aside.getByRole('button', { name: 'Détails' }).click();
  await expect(page.getByRole('dialog', { name: 'État et liens' })).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Ouvrir son terminal' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'État et liens' })).toHaveCount(0);

  await subjectRegion.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(subjectRegion.locator('[data-part=draft-change]')).toContainText('remoteExport = true');
  expect(chatRef!.draftChange.calls).toHaveLength(1);
  expect(
    rig.calls.filter(
      (q) =>
        q.jump ||
        (q['agent-history'] ?? q['agent-stream'] ?? q['agent-message'])?.target?.thread === 't-remote',
    ),
  ).toEqual([]);

  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=day]').getByRole('button', { name: /Export distant/ }).click();
  await expect(subjectRegion).toBeVisible();
  await expect(subjectRegion).toContainText(remoteNotice);
  await expect(subjectRegion.locator('[data-part=draft-change]')).toContainText('remoteExport = true');

  await visit(page, 'Aujourd’hui');
  await page.keyboard.press('Control+k');
  const searchDialog = page.getByRole('dialog', { name: 'Rechercher' });
  await searchDialog.getByRole('searchbox').fill('Export distant');
  await searchDialog.getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Export distant/ }).click();
  await expect(subjectRegion).toBeVisible();
  await expect(subjectRegion).toContainText(remoteNotice);
  await expect(subjectRegion.locator('[data-part=draft-change]')).toContainText('remoteExport = true');

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Suivi silencieux/ }).click();
  await expect(subjectRegion).toContainText(remoteNotice);
  await expect(subjectRegion).not.toContainText('Plus rien ne bouge');
  await expect(subjectRegion).not.toContainText('ce poste');
  await expect(subjectRegion.getByRole('button', { name: /Relancer|Ouvrir son terminal/ })).toHaveCount(0);

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Travail distant fini/ }).click();
  await expect(subjectRegion).toContainText('Ce travail s’est terminé sur une autre machine');
  await expect(subjectRegion.getByRole('textbox')).toHaveCount(0);
  await expect(subjectRegion.getByRole('button', { name: /Demander une suite au Chief/ })).toHaveCount(0);
  await subjectRegion.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(subjectRegion.locator('[data-part=draft-change]')).toContainText('remoteDone = true');

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.locator('[data-subject]').filter({ hasText: 'Question distante' }).click();
  await expect(subjectRegion).toContainText(remoteNotice);
  await expect(subjectRegion.getByRole('button', { name: 'Y répondre' })).toHaveCount(0);

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Terminal distant/ }).click();
  await expect(subjectRegion).toContainText('Son terminal attend une réponse sur une autre machine : elle ne peut pas partir d’ici.');
  await expect(subjectRegion.getByRole('textbox')).toHaveCount(0);
});

test('placed work draft handles unavailable, refused, gone, tooLarge and multiple pages', { tag: '@flow' }, async ({ page }) => {
  const manyFiles = [
    draftFile('src/remote/huge.json', { tooLarge: true, additions: 15000, deletions: 0, patch: null }),
    ...Array.from({ length: 23 }, (_, i) =>
      draftFile(`src/remote/part-${String(i + 1).padStart(2, '0')}.ts`, {
        additions: 2,
        deletions: 0,
        patch: `@@ -0,0 +1,2 @@\n+export const part${i + 1} = ${i + 1};\n+export const ok = true;`,
      }),
    ),
  ];
  let mode: 'unavailable' | 'refused' | 'gone' | 'tooLarge' | 'ok' = 'unavailable';
  let okReads = 0;
  let chatRef: Parameters<NonNullable<Parameters<typeof day>[1]['prepare']>>[0] | undefined;

  await day(page, {
    subjects: [
      {
        id: 't-remote',
        agent: 'Nora',
        project: 'portail',
        slug: 'brouillon-distant',
        branch: 'fleet/t-remote-brouillon-distant',
        kept: false,
        remote: true,
      },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      chatRef = chat;
      chat.draftChange.byThread.set('t-remote', (query) => {
        if (mode === 'tooLarge') return 'tooLarge';
        if (mode !== 'ok') return { version: 1, state: mode };
        const pageNum = query.page ?? 1;
        if (pageNum === 1) okReads += 1;
        const files =
          okReads >= 2
            ? [
                draftFile('src/remote/aaa-fresh.ts', {
                  additions: 1,
                  deletions: 0,
                  patch: '@@ -0,0 +1 @@\n+export const refreshed = true;',
                }),
                ...manyFiles,
              ]
            : manyFiles;
        const start = (pageNum - 1) * 20;
        const slice = files.slice(start, start + 20);
        return {
          version: 1,
          state: 'ok',
          at: new Date(now + okReads * 60_000).toISOString(),
          base: baseSha,
          head: headSha,
          uncommitted: true,
          page: pageNum,
          total: files.length,
          more: start + slice.length < files.length,
          partial: false,
          files: slice,
        };
      });
    },
  });

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Brouillon distant/ }).click();
  const subjectRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
  const draft = subjectRegion.locator('[data-part=draft-change]');

  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  const problem = draft.locator('[data-part=draft-problem]');
  await expect(problem).toContainText('injoignable');
  await expect(problem).toContainText('Fleet est trop ancien');
  await expect(problem.getByRole('button', { name: 'Relire' })).toBeVisible();
  await problem.getByRole('button', { name: 'Fermer le brouillon' }).click();

  mode = 'refused';
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(problem).toContainText('Ce brouillon n’est pas accessible pour cet agent.');
  await expect(problem.getByRole('button', { name: 'Relire' })).toHaveCount(0);
  await problem.getByRole('button', { name: 'Fermer le brouillon' }).click();

  mode = 'gone';
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(problem).toContainText('Le dossier de travail de cet agent n’existe plus.');
  await expect(problem.getByRole('button', { name: 'Relire' })).toHaveCount(0);
  await problem.getByRole('button', { name: 'Fermer le brouillon' }).click();

  mode = 'tooLarge';
  await draft.getByRole('button', { name: 'Voir le brouillon' }).click();
  await expect(problem).toContainText('Ce brouillon est trop volumineux pour être lu ici.');
  await expect(problem.getByRole('button', { name: 'Relire' })).toBeVisible();

  mode = 'ok';
  await problem.getByRole('button', { name: 'Relire' }).click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('24 fichiers');
  await expect(draft).toContainText('20 fichiers sur 24');
  await draft.getByRole('button', { name: 'Lire la suite' }).click();
  await expect(draft.locator('[data-row="src/remote/part-23.ts"]')).toBeVisible();
  await expect(draft.getByRole('button', { name: 'Lire la suite' })).toHaveCount(0);

  const largeRow = draft.locator('[data-row="src/remote/huge.json"]');
  await expect(largeRow).toContainText('trop long');
  await largeRow.locator('summary').click();
  await expect(largeRow.locator('[data-part=draft-file-note]')).toContainText('Fichier trop long pour être affiché ici.');

  await draft.getByRole('button', { name: 'Relire' }).click();
  await expect(draft.locator('[data-part=draft-meta]')).toContainText('25 fichiers');
  await expect(draft.locator('[data-row="src/remote/aaa-fresh.ts"]')).toBeVisible();
  expect(chatRef!.draftChange.calls.slice(-4).map((c) => c.page)).toEqual([1, 2, 1, 2]);
});

test('placed work works with the keyboard alone and restores focus on close', { tag: '@flow' }, async ({ page }) => {
  await day(page, {
    subjects: [
      {
        id: 't-remote',
        agent: 'Nora',
        project: 'portail',
        slug: 'clavier-distant',
        branch: 'fleet/t-remote-clavier-distant',
        kept: false,
        remote: true,
      },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
    },
    prepare(chat) {
      chat.draftChange.byThread.set('t-remote', {
        uncommitted: true,
        files: [
          draftFile('src/remote/keys.ts', {
            additions: 1,
            deletions: 0,
            patch: '@@ -0,0 +1 @@\n+export const keyboardOnly = true;',
          }),
        ],
      });
    },
  });

  await pressTool(page, 'Tous les sujets');
  const listRow = page.getByRole('complementary', { name: 'Tous les sujets' }).getByRole('button', { name: /Clavier distant/ });
  await listRow.focus();
  await expect(listRow).toBeFocused();
  await page.keyboard.press('Enter');

  const aside = page.getByRole('complementary', { name: /Discussion · Clavier distant/ });
  const heading = aside.getByRole('heading', { level: 2 });
  await expect(heading).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(heading).toBeFocused();

  const openDraftBtn = aside.getByRole('button', { name: 'Voir le brouillon' });
  for (let i = 0; i < 6; i += 1) {
    if (await openDraftBtn.evaluate((el) => el === document.activeElement)) break;
    await page.keyboard.press('Tab');
  }
  await expect(openDraftBtn).toBeFocused();
  await page.keyboard.press('Enter');

  const draft = aside.locator('[data-part=draft-change]');
  await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeFocused();
  await expect(draft).toContainText('keyboardOnly = true');

  await page.keyboard.press('Escape');
  await expect(openDraftBtn).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(aside).toHaveCount(0);
  await expect(listRow).toBeFocused();

  await page.keyboard.press('Escape');
  const dayRow = page.locator('[data-part=day]').getByRole('button', { name: /Clavier distant/ });
  await dayRow.focus();
  await expect(dayRow).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(heading).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(aside).toHaveCount(0);
  await expect(dayRow).toBeFocused();
});

test('local member keeps its field, jump, chief follow-up and host notice alongside a placed work', { tag: '@flow' }, async ({ page }) => {
  await day(page, {
    subjects: [
      {
        id: 't-remote',
        agent: 'Nora',
        project: 'portail',
        slug: 'export-distant',
        branch: 'fleet/t-remote-export-distant',
        kept: false,
        remote: true,
      },
      {
        id: 't-local',
        agent: 'Iris',
        project: 'portail',
        slug: 'fil-local',
        branch: 'fleet/t-local-fil-local',
        kept: false,
        said: 'Je termine les tests.',
      },
      {
        id: 't-local-no-root',
        agent: 'Léo',
        project: 'portail',
        slug: 'fil-sans-racine',
        branch: 'fleet/t-local-no-root',
        kept: false,
      },
      {
        id: 't-local-done',
        agent: 'Mila',
        project: 'portail',
        slug: 'fil-local-fini',
        state: 'resolved',
        stage: 'done',
        branch: 'fleet/t-local-done',
        kept: true,
        said: 'Terminé.',
      },
    ],
    adjust(board) {
      board.desktop.agentChange = true;
      board.desktop.jump = true;
      for (const member of board.desktop.missions.flatMap((m) => m.members)) {
        if (member.id === 't-local-no-root') member.privateRoot = null;
      }
    },
  });

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Iris/ }).click();
  const subjectRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
  await expect(subjectRegion).not.toContainText('une autre machine');
  await expect(subjectRegion.getByRole('textbox')).toBeVisible();
  await expect(subjectRegion.getByRole('button', { name: 'Voir le brouillon' })).toBeVisible();
  const localAside = page.getByRole('complementary', { name: /Discussion · Iris/ });
  await localAside.getByRole('button', { name: 'Détails' }).click();
  await expect(page.getByRole('menuitem', { name: 'Ouvrir son terminal' })).toBeVisible();
  await page.keyboard.press('Escape');

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Léo/ }).click();
  await expect(subjectRegion).toContainText('Discussion indisponible pour ce fil sur cet hôte.');
  await expect(subjectRegion).not.toContainText('une autre machine');

  await (await menu(page)).getByRole('menuitem', { name: 'Tous les sujets' }).click();
  await page.getByRole('button', { name: /Mila/ }).click();
  await expect(subjectRegion.getByRole('button', { name: /Demander une suite au Chief/ })).toBeVisible();
});

test.describe('placed work on a 360 px phone', () => {
  test.use(smallPhone);

  test('opens a placed work and reads its draft by touch at 360 px', { tag: '@flow' }, async ({ page }) => {
    await day(page, {
      subjects: [
        {
          id: 't-remote',
          agent: 'Nora',
          project: 'portail',
          slug: 'mobile-distant',
          branch: 'fleet/t-remote-mobile-distant',
          kept: false,
          remote: true,
        },
      ],
      adjust(board) {
        board.desktop.agentChange = true;
        board.desktop.jump = true;
      },
      prepare(chat) {
        chat.draftChange.byThread.set('t-remote', {
          uncommitted: true,
          files: [
            draftFile('src/remote/mobile.ts', {
              additions: 2,
              deletions: 1,
              patch:
                '@@ -1 +1,2 @@\n-const narrow = true;\n+const longRemoteIdentifier = "abcdefghijklmnopqrstuvwxyz0123456789_very_long_remote_draft_line";\n+export { longRemoteIdentifier };',
            }),
          ],
        });
      },
    });

    await page.locator('[data-part=day]').getByRole('button', { name: /Mobile distant/ }).tap();
    const subjectRegion = page.getByRole('region', { name: 'Conversation de l’agent' });
    await expect(subjectRegion).toBeVisible();
    await expect(subjectRegion).toContainText('Ce travail continue sur une autre machine : tu peux seulement le lire d’ici.');
    await expect(subjectRegion.getByRole('textbox')).toHaveCount(0);

    const openBtn = subjectRegion.getByRole('button', { name: 'Voir le brouillon' });
    await openBtn.tap();
    const draft = subjectRegion.locator('[data-part=draft-change]');
    await expect(draft.getByRole('heading', { name: 'Brouillon' })).toBeVisible();
    await draft.locator('[data-row="src/remote/mobile.ts"] summary').tap();
    await expect(draft.locator('.lines')).toContainText('longRemoteIdentifier');

    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow).toBeLessThanOrEqual(1);
    expect(await unfit(page)).toEqual([]);

    await draft.getByRole('button', { name: 'Fermer le brouillon' }).tap();
    await expect(openBtn).toBeVisible();
  });
});
