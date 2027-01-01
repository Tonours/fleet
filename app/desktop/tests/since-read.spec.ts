import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { ChangedFile } from '../src/pull';
import { personal, personalPage } from './personal';
import { changed } from './pull';
import { open, poll, scrolls, visit } from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-07-16T06:12:00Z');
const githubAt = '2026-07-16T06:10:00Z';
const head1 = '1'.repeat(40);
const head2 = '2'.repeat(40);
const head3 = '3'.repeat(40);
const baseSha = 'c'.repeat(40);

type PersonalRequest = {
  repo: string;
  number: number;
  head: string;
  base?: string;
  files?: number;
  demo?: boolean;
  since?: string;
};

const dayPage = (page: Page) => page.getByRole('region', { name: 'Aujourd’hui' });
const sheet = (page: Page) => page.getByRole('region', { name: 'Détail GitHub' });
const switchGroup = (page: Page) => sheet(page).getByRole('group', { name: 'Affichage du changement' });
const sinceBtn = (page: Page) => switchGroup(page).getByRole('button', { name: /^Depuis ta lecture/ });
const allBtn = (page: Page) => switchGroup(page).getByRole('button', { name: /^Tout/ });
const fileList = (page: Page) => sheet(page).getByRole('list', { name: 'Fichiers changés' });
const fileRows = (page: Page) => fileList(page).locator('[data-row]:not([data-row$="/"])');
const changeStep = (page: Page) =>
  sheet(page).getByRole('navigation', { name: 'Dans ce travail' }).getByRole('button').filter({ hasText: /^Changement/ });
const foot = (page: Page) => sheet(page).locator('[data-part=act]');

function longFile(path: string, lines = 30): ChangedFile {
  const body = Array.from({ length: lines }, (_, i) => (i % 4 === 0 ? `+const line${i} = ${i};` : ` const keep${i} = ${i};`));
  return {
    path,
    status: 'modified',
    partial: false,
    patch: [`@@ -1,${lines} +1,${lines + 8} @@ export function run()`, ...body].join('\n'),
  };
}

function setupBoard(
  board: Reading,
  {
    head = head1,
    sinceRead = true,
    withAgent = false,
    secondPr = false,
  }: { head?: string; sinceRead?: boolean; withAgent?: boolean; secondPr?: boolean } = {},
) {
  personal(board);
  board.desktop.sinceRead = sinceRead;
  board.desktop.proofs = false;
  board.desktop.agentSend = withAgent;
  board.desktop.agentDialogue = withAgent;
  const items = [
    {
      repo: 'atelier/portail',
      number: 42,
      title: 'Affiner les droits',
      fact: 'Ready to merge',
      head,
      updatedAt: '2026-07-16T06:00:00Z',
      forYou: true,
    },
    ...(secondPr
      ? [
          {
            repo: 'atelier/portail',
            number: 43,
            title: 'Nettoyer les filtres',
            fact: 'Ready to merge',
            head,
            updatedAt: '2026-07-16T05:55:00Z',
            forYou: true,
          },
        ]
      : []),
  ];
  board.prs!.groups = [{ key: 'merge', items }];
  board.sources = [{ name: 'github', stale: false, readAt: githubAt }];
  if (withAgent) {
    board.desktop.missions = [
      {
        id: 'm-42',
        name: 'Affiner les droits',
        fact: 'Working',
        decisions: [],
        members: [
          {
            id: 't-42',
            slug: 'droits',
            project: 'portail',
            state: 'working',
            stage: 'review',
            fact: 'Working',
            note: null,
            session: 'sess-42',
            generation: 'gen-42',
            privateRoot: 'root-42',
            wake: null,
            pane: { agent: 'Iris', harness: 'Claude', state: 'working' },
            activity: null,
            pr: { number: 42, title: 'Affiner les droits', state: 'OPEN', url: 'https://github.com/atelier/portail/pull/42' },
          },
        ],
      },
    ];
  }
}

function makePullHandler({
  filesByHead,
  onSince,
  calls,
  getBase = () => baseSha,
  getHead,
  getAt = () => now,
}: {
  filesByHead: Record<string, ChangedFile[]>;
  onSince?: (req: PersonalRequest) => unknown;
  calls: PersonalRequest[];
  getBase?: () => string;
  getHead?: () => string;
  getAt?: () => number;
}) {
  return (req: PersonalRequest) => {
    calls.push(req);
    const liveBase = getBase();
    const liveHead = getHead?.();
    if (liveHead && req.head !== liveHead) return { version: 1, state: 'changed' };
    if (req.since) {
      return (
        onSince?.(req) ?? {
          version: 1,
          state: 'ok',
          at: new Date(getAt()).toISOString(),
          head: req.head,
          base: liveBase,
          since: req.since,
          rewritten: false,
          total: 0,
          more: false,
          truncated: false,
          files: [],
        }
      );
    }
    const files = filesByHead[req.head] ?? [changed('src/a.ts'), changed('src/b.ts')];
    if (req.files) {
      if (req.base && req.base !== liveBase) return { version: 1, state: 'changed' };
      const start = (req.files - 1) * 20;
      return {
        version: 1,
        state: 'ok',
        at: new Date(getAt()).toISOString(),
        head: req.head,
        base: liveBase,
        files: files.slice(start, start + 20),
      };
    }
    const base = personalPage(req, getAt());
    if (!('detail' in base)) return base;
    return {
      ...base,
      base: liveBase,
      detail: {
        ...base.detail,
        changed: files.length,
        checks: {
          partial: false,
          summary: 'SUCCESS',
          items: [{ name: 'tests', status: 'SUCCESS', url: null }],
        },
        comments: { partial: false, items: [] },
        threads: [],
      },
    };
  };
}

async function openPull(page: Page, title = 'Affiner les droits', fromPersonal = false) {
  if (fromPersonal) {
    await page.keyboard.press('Control+k');
    const search = page.getByRole('dialog', { name: 'Rechercher' });
    await search.getByRole('searchbox').fill(title);
    await search.getByRole('option', { name: new RegExp(`${title}.*Ta PR`) }).first().click();
  } else {
    await dayPage(page).getByRole('button', { name: new RegExp(title) }).click();
  }
  await expect(sheet(page)).toBeVisible();
  await expect(sheet(page).getByRole('heading', { level: 1 })).toHaveText(title);
}

async function seedReadHeads(page: Page, entries: [string, string][]) {
  await page.addInitScript((pairs) => {
    if (!sessionStorage.getItem('since-seeded')) {
      sessionStorage.setItem('since-seeded', '1');
      localStorage.setItem('fleet:read-heads', JSON.stringify(pairs));
    }
  }, entries);
}

function attachPersonal(rig: Awaited<ReturnType<typeof open>>, handler: (req: PersonalRequest) => unknown) {
  const original = rig.chat.handle.bind(rig.chat);
  rig.chat.handle = (q: Record<string, unknown>) =>
    ('personal' in q ? handler(q.personal as PersonalRequest) : original(q)) as ReturnType<typeof original>;
}

async function readStoredHeads(page: Page): Promise<[string, string][]> {
  return page.evaluate(() => {
    const raw = localStorage.getItem('fleet:read-heads');
    return raw ? JSON.parse(raw) : [];
  });
}

const wholeC = changed('src/c.ts', {
  patch: [
    '@@ -1,3 +1,5 @@',
    ' const a = 1;',
    '-const gone = compute(1);',
    '+const first = compute(1);',
    '+const second = compute(2);',
    '@@ -40,2 +42,3 @@ export function c()',
    ' const keep = 1;',
    '+const fresh = compute(3);',
  ].join('\n'),
});

const deltaC = changed('src/c.ts', {
  patch: ['@@ -41,2 +42,2 @@ export function c()', ' const keep = 1;', '-const older = compute(9);', '+const fresh = compute(3);'].join('\n'),
});

test('older daemon and unread or partially read PR keep today’s page; head is recorded only when whole change has no file left', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const calls: PersonalRequest[] = [];
  let head = head1;
  let sinceRead = true;

  const rig = await open(page, (b) => setupBoard(b, { head, sinceRead }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: {
        [head1]: [changed('src/a.ts'), changed('src/b.ts')],
        [head2]: [changed('src/a.ts'), changed('src/b.ts'), changed('src/c.ts')],
        [head3]: [changed('src/a.ts'), changed('src/b.ts'), changed('src/c.ts'), changed('src/d.ts')],
      },
      calls,
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(2);
  await expect(switchGroup(page)).toHaveCount(0);
  expect(await readStoredHeads(page)).toEqual([]);

  await page.keyboard.press('l');
  await expect(changeStep(page)).toHaveText('Changement, 1 à lire');
  expect(await readStoredHeads(page)).toEqual([]);

  head = head2;
  await poll(page);
  await expect(fileRows(page)).toHaveCount(3);
  await expect(switchGroup(page)).toHaveCount(0);

  await page.keyboard.press('l');
  await expect(changeStep(page)).toHaveText('Changement, 1 à lire');
  expect(await readStoredHeads(page)).toEqual([]);

  await page.keyboard.press('l');
  await expect(changeStep(page)).toHaveText('Changement, tout lu');
  await expect(foot(page)).toContainText('Plus aucun fichier à lire');
  await expect.poll(() => readStoredHeads(page)).toEqual([['atelier/portail#42', head2]]);

  sinceRead = false;
  head = head3;
  await poll(page);
  await expect(switchGroup(page)).toHaveCount(0);
  expect(calls.filter((c) => c.since)).toEqual([]);
});

test('scrolling past folded files or reading only page 1 never records a head', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const files = Array.from({ length: 5 }, (_, i) => longFile(`src/f-${i}.ts`, 12));

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: files },
      calls: [],
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(5);
  await expect(switchGroup(page)).toBeVisible();
  await expect(fileList(page).locator('details[open]')).toHaveCount(0);

  await scrolls(sheet(page), 4000);
  await sheet(page).getByRole('button', { name: /^Contrôles/ }).click();
  expect(await readStoredHeads(page)).toEqual([['atelier/portail#42', head1]]);

  await page.reload();
  await openPull(page);
  await expect(switchGroup(page)).toBeVisible();
});

test('H1 & H2 · steps and merge foot reflect whole change, marks sync both ways, and unloaded whole pages load before offering marks', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [
    ['atelier/portail#42', head1],
    ['atelier/portail#43', head1],
  ]);
  const calls: PersonalRequest[] = [];
  const allFiles = [changed('src/a.ts'), changed('src/b.ts'), changed('src/d.ts'), wholeC];

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true, withAgent: true, secondPr: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: allFiles },
      calls,
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: false,
        total: 1,
        more: false,
        truncated: false,
        files: [deltaC],
      }),
    }),
  );

  await openPull(page, 'Affiner les droits', true);
  await expect(fileRows(page)).toHaveCount(4);
  await expect(changeStep(page)).toHaveText('Changement, 4 à lire');
  await expect(foot(page)).toContainText('4 fichiers à lire');
  await expect(allBtn(page)).toHaveText('Tout (4)');
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  expect(calls.filter((c) => c.since)).toEqual([]);

  await sinceBtn(page).click();
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (1)');
  await expect(fileRows(page)).toHaveCount(1);
  await expect(changeStep(page)).toHaveText('Changement, 4 à lire');
  await expect(foot(page)).toContainText('4 fichiers à lire');

  await sheet(page).getByRole('button', { name: 'Marquer lu, src/c.ts' }).click();
  await expect(fileRows(page).first()).toContainText('lu');
  await expect(changeStep(page)).toHaveText('Changement, 3 à lire');
  await expect(foot(page)).toContainText('3 fichiers à lire');
  await expect(foot(page)).not.toContainText('Plus aucun fichier à lire');
  expect(await readStoredHeads(page)).toContainEqual(['atelier/portail#42', head1]);

  await allBtn(page).click();
  await expect(fileList(page).locator('[data-row="src/c.ts"] summary')).toContainText('lu');
  await expect(fileList(page).locator('[data-row="src/a.ts"] summary')).toContainText('à lire');

  await fileList(page).locator('[data-row="src/c.ts"] summary').click();
  await sheet(page).getByRole('button', { name: 'Remettre à lire, src/c.ts' }).click();
  await expect(changeStep(page)).toHaveText('Changement, 4 à lire');
  await sinceBtn(page).click();
  await expect(fileList(page).locator('[data-row="src/c.ts"] summary')).toContainText('à lire');

  await page.getByRole('button', { name: /^Aujourd’hui/ }).click();
  await openPull(page, 'Nettoyer les filtres');
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'false');
});

test('H2 · since view loads missing whole-change page before offering a mark for a file past page 1', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const files22 = Array.from({ length: 22 }, (_, i) => changed(`src/f-${String(i).padStart(2, '0')}.ts`));
  const delta21 = changed('src/f-21.ts', { patch: '@@ -1,2 +1,2 @@\n-old delta\n+new delta' });
  let releasePage2!: () => void;
  const page2Gate = new Promise<void>((done) => {
    releasePage2 = done;
  });
  let page2Requested = 0;

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  const baseHandler = makePullHandler({
    filesByHead: { [head2]: files22 },
    calls: [],
    onSince: (req) => ({
      version: 1,
      state: 'ok',
      at: new Date(now).toISOString(),
      head: req.head,
      base: baseSha,
      since: req.since,
      rewritten: false,
      total: 1,
      more: false,
      truncated: false,
      files: [delta21],
    }),
  });
  attachPersonal(rig, async (req) => {
    if (!req.since && req.files === 2) {
      page2Requested++;
      await page2Gate;
    }
    return baseHandler(req);
  });

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(20);

  await sinceBtn(page).click();
  await expect(fileList(page).locator('[data-row="src/f-21.ts"]')).toBeVisible();
  await expect.poll(() => page2Requested).toBe(1);
  await expect(sheet(page).getByRole('button', { name: 'Marquer lu, src/f-21.ts' })).toHaveCount(0);

  releasePage2();
  const markBtn = sheet(page).getByRole('button', { name: 'Marquer lu, src/f-21.ts' });
  await expect(markBtn).toBeVisible();
  await markBtn.click();
  await allBtn(page).click();
  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  await expect(fileList(page).locator('[data-row="src/f-21.ts"] summary')).toContainText('lu');
});

test('M1 & M2 · linear since view says pas affichée ici for off-delta corrections and opens no correction on removed lines', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true, withAgent: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [wholeC] },
      calls: [],
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: false,
        total: 1,
        more: false,
        truncated: false,
        files: [deltaC],
      }),
    }),
  );

  await openPull(page, 'Affiner les droits', true);
  const code = sheet(page).getByRole('group', { name: 'Changements de src/c.ts' });
  await code.locator('[data-sign="+"]').first().click();
  const remark = sheet(page).getByRole('textbox', { name: /^Correction/ });
  await remark.fill('Sur une ligne toujours présente');
  await remark.press('Escape');

  await sinceBtn(page).click();
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (1)');
  const adrift = sheet(page).getByRole('region', { name: 'Une correction sans sa ligne' });
  await expect(adrift).toContainText('pas affichée ici');
  await expect(adrift).not.toContainText('disparue depuis');

  const removedLine = code.locator('[data-part=code-line][data-sign="-"]').first();
  await expect(removedLine).not.toHaveAttribute('data-line');
  await removedLine.click();
  await expect(fileList(page).getByRole('textbox', { name: /^Correction/ })).toHaveCount(0);
  await expect(sheet(page).getByRole('textbox', { name: /^Correction/ })).toHaveCount(1);

  const addedLine = code.locator('[data-part=code-line][data-sign="+"]').first();
  await expect(addedLine).toHaveAttribute('data-line', /\d+/);
  await addedLine.click();
  await expect(sheet(page).getByRole('textbox', { name: /^Correction \d+, src\/c\.ts, ligne 43$/ })).toBeVisible();
});

test('H4 · base move keeps the active correction box while writing and keeps old since list until replacement arrives', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  let base = baseSha;
  let minutes = 0;
  const calls: PersonalRequest[] = [];
  let holdReplacement = false;
  let releaseReplacement!: () => void;
  const replacementGate = new Promise<void>((done) => {
    releaseReplacement = done;
  });

  const rig = await open(
    page,
    (b) => {
      setupBoard(b, { head: head2, sinceRead: true, withAgent: true });
      b.at = new Date(now + minutes * 60_000).toISOString();
    },
    true,
    true,
    { now, today: true },
  );
  const inner = makePullHandler({
    filesByHead: { [head2]: [wholeC] },
    calls,
    getBase: () => base,
    getAt: () => now + minutes * 60_000,
    onSince: async (req) => {
      if (req.base && req.base !== base) return { version: 1, state: 'changed' };
      if (holdReplacement && base === 'd'.repeat(40)) await replacementGate;
      return {
        version: 1,
        state: 'ok',
        at: new Date(now + minutes * 60_000).toISOString(),
        head: req.head,
        base,
        since: req.since,
        rewritten: false,
        total: 1,
        more: false,
        truncated: false,
        files: [base === 'd'.repeat(40) ? changed('src/after-base.ts') : deltaC],
      };
    },
  });
  attachPersonal(rig, inner);

  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();
  const code = sheet(page).getByRole('group', { name: 'Changements de src/c.ts' });
  await expect(code).toBeVisible();
  await code.locator('[data-sign="+"]').last().click();
  const box = sheet(page).getByRole('textbox', { name: /^Correction/ });
  await box.pressSequentially('abc');

  await page.evaluate(() => {
    const w = window as unknown as { boxRemoved: boolean };
    w.boxRemoved = false;
    const ta = document.activeElement!;
    new MutationObserver(() => {
      if (!ta.isConnected) w.boxRemoved = true;
    }).observe(document.body, { childList: true, subtree: true });
  });

  base = 'd'.repeat(40);
  minutes = 7;
  holdReplacement = true;
  const beforeCalls = calls.length;
  await poll(page);
  await expect.poll(() => calls.length).toBeGreaterThan(beforeCalls);

  await page.keyboard.type('def');
  expect(await box.inputValue()).toBe('abcdef');
  expect(await page.evaluate(() => (window as unknown as { boxRemoved: boolean }).boxRemoved)).toBe(false);

  await box.press('Escape');
  await expect(fileList(page).locator('[data-row="src/c.ts"]')).toBeVisible();
  releaseReplacement();
  await expect(fileList(page).locator('[data-row="src/after-base.ts"]')).toBeVisible();
});

test('rewritten mode shows notice, hides unknown line numbers, blocks remarks on unnumbered hunks, and absent has no mark', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const unnumberedPatch = [
    '@@ export function rates() {',
    ' const day = today();',
    '-  return oldRates(day);',
    '+  return newRates(day);',
  ].join('\n');
  const numberedPatch = [
    '@@ -4,2 +4,3 @@ export function taxes() {',
    ' const rate = 0.2;',
    '+const extra = 0.05;',
  ].join('\n');
  const rewrittenFiles: ChangedFile[] = [
    { path: 'src/rates.ts', status: 'modified', partial: false, patch: unnumberedPatch },
    { path: 'src/taxes.ts', status: 'modified', partial: false, patch: numberedPatch },
    { path: 'src/removed-from-diff.ts', status: 'absent', partial: false, patch: null },
  ];

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true, withAgent: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/rates.ts'), changed('src/taxes.ts')] },
      calls: [],
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: true,
        total: rewrittenFiles.length,
        more: false,
        truncated: false,
        files: rewrittenFiles,
      }),
    }),
  );

  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();

  await expect(sheet(page).locator('[data-part=since-rewritten]')).toContainText(/Branche réécrite/);
  await expect(fileRows(page)).toHaveCount(3);

  const ratesCode = sheet(page).getByRole('group', { name: 'Changements de src/rates.ts' });
  await expect(ratesCode).toBeVisible();
  const unnumberedAdded = ratesCode.locator('[data-part=code-line][data-sign="+"]');
  await expect(unnumberedAdded).toHaveCount(1);
  await expect(unnumberedAdded).not.toHaveAttribute('data-line');
  await expect(unnumberedAdded.locator('[data-part=number] > span').nth(0)).toHaveText('');
  await expect(unnumberedAdded.locator('[data-part=number] > span').nth(1)).toHaveText('');
  await unnumberedAdded.click();
  await expect(sheet(page).locator('[data-part=remark]')).toHaveCount(0);

  const taxesCode = sheet(page).getByRole('group', { name: 'Changements de src/taxes.ts' });
  const numberedAdded = taxesCode.locator('[data-part=code-line][data-sign="+"]');
  await expect(numberedAdded).toHaveAttribute('data-line', /\d+/);
  await expect(numberedAdded.locator('[data-part=number] > span').nth(1)).toHaveText('5');
  await numberedAdded.click();
  await expect(sheet(page).getByRole('textbox', { name: /^Correction \d+, src\/taxes\.ts, ligne 5$/ })).toBeVisible();
  await page.keyboard.press('Escape');

  const absentRow = fileList(page).locator('[data-row="src/removed-from-diff.ts"]');
  await expect(absentRow).toContainText('plus dans le changement');
  await expect(absentRow.locator('summary')).not.toContainText(/à lire|lu$/);
  await absentRow.locator('summary').click();
  await expect(absentRow).toContainText('Ce fichier ne figure plus dans le changement de cette PR.');
  await expect(absentRow).not.toContainText(/supprimé par|retiré par/i);
  await expect(absentRow.getByRole('button', { name: /Marquer lu/ })).toHaveCount(0);
});

test('M4 · gone restores whole-change scroll place with its notice; truncated warns; empty offers Tout one press away', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  let mode: 'gone' | 'truncated' | 'empty' | 'empty-truncated' = 'gone';
  const eightFiles = Array.from({ length: 8 }, (_, i) => longFile(`src/f-${i}.ts`, 35));

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: eightFiles },
      calls: [],
      onSince: (req) => {
        if (mode === 'gone') {
          return { version: 1, state: 'gone', at: new Date(now).toISOString(), head: req.head, base: baseSha, since: req.since };
        }
        if (mode === 'truncated') {
          return {
            version: 1,
            state: 'ok',
            at: new Date(now).toISOString(),
            head: req.head,
            base: baseSha,
            since: req.since,
            rewritten: false,
            total: 1,
            more: false,
            truncated: true,
            files: [eightFiles[0]],
          };
        }
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          head: req.head,
          base: baseSha,
          since: req.since,
          rewritten: false,
          total: 0,
          more: false,
          truncated: mode === 'empty-truncated',
          files: [],
        };
      },
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(8);
  await scrolls(sheet(page), 300);
  const wasTop = await sheet(page).evaluate((el) => el.scrollTop);
  expect(wasTop).toBeGreaterThanOrEqual(250);

  await sinceBtn(page).evaluate((el) => (el as HTMLButtonElement).click());
  await expect(sheet(page).locator('[data-part=since-gone]')).toHaveText('La version que tu avais lue n’est plus dans cette PR.');
  await expect(fileRows(page)).toHaveCount(8);
  await expect.poll(() => sheet(page).evaluate((el) => el.scrollTop)).toBe(wasTop);

  mode = 'truncated';
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-truncated]')).toContainText(/Réponse incomplète/);
  await expect(sheet(page)).toContainText(/au moins/);
  await expect(fileRows(page)).toHaveCount(1);

  mode = 'empty';
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-empty]')).toContainText('Rien n’a changé depuis ta lecture.');
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (0)');
  await sheet(page).getByRole('button', { name: 'Voir tout (8)' }).click();
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(allBtn(page)).toBeFocused();
  await expect(fileRows(page)).toHaveCount(8);

  mode = 'empty-truncated';
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-truncated]')).toContainText(/Réponse incomplète/);
  await expect(sheet(page).locator('[data-part=since-empty]')).toContainText('Aucun changement trouvé dans la partie lue.');
});

test('M3 & L1 · pages of 20, retry focuses the switch, and changed with same head reloads detail without claiming a new commit', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const calls: PersonalRequest[] = [];
  const sinceFiles = Array.from({ length: 23 }, (_, i) => changed(`src/s-${String(i).padStart(2, '0')}.ts`));
  let failPage1 = true;
  let failPage2 = true;
  let base = baseSha;
  let liveHead = head2;
  let boardHead = head2;

  const rig = await open(page, (b) => setupBoard(b, { head: boardHead, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: sinceFiles, [head3]: [changed('src/v3.ts')] },
      calls,
      getBase: () => base,
      getHead: () => liveHead,
      onSince: (req) => {
        if (req.base && req.base !== base) return { version: 1, state: 'changed' };
        const p = req.files ?? 1;
        if (p === 1 && failPage1) return { version: 1, state: 'unavailable' };
        if (p === 2 && failPage2) return { version: 1, state: 'unavailable' };
        const slice = sinceFiles.slice((p - 1) * 20, p * 20);
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          head: req.head,
          base,
          since: req.since,
          rewritten: false,
          total: sinceFiles.length,
          more: p * 20 < sinceFiles.length,
          truncated: false,
          files: slice,
        };
      },
    }),
  );

  await openPull(page);
  await sinceBtn(page).click();

  const retryBtn = sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' });
  await expect(retryBtn).toBeVisible();
  failPage1 = false;
  await retryBtn.focus();
  await page.keyboard.press('Enter');
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (23)');
  await expect(sinceBtn(page)).toBeFocused();
  await expect(fileRows(page)).toHaveCount(20);
  await expect(sheet(page)).toContainText('20 fichiers sur 23');

  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  await expect(fileRows(page)).toHaveCount(20);
  await expect(sheet(page).locator('[data-part=since-problem]')).toBeVisible();

  failPage2 = false;
  await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click();
  await expect(fileRows(page)).toHaveCount(23);
  await expect(sheet(page).getByRole('button', { name: 'Fichiers suivants' })).toHaveCount(0);

  await page.reload();
  await openPull(page);
  await expect(fileRows(page)).toHaveCount(20);
  base = 'd'.repeat(40);
  await sinceBtn(page).click();
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (23)');
  await expect(sheet(page).locator('[data-part=since-changed]')).toHaveCount(0);
  await expect(fileRows(page)).toHaveCount(20);

  base = 'e'.repeat(40);
  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  await expect(fileRows(page)).toHaveCount(20);
  await expect(sheet(page).locator('[data-part=since-changed]')).toHaveCount(0);

  liveHead = head3;
  await page.reload();
  await openPull(page);
  await expect(sheet(page)).toContainText('La révision a changé');
  boardHead = head3;
  await poll(page);
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(fileRows(page)).toHaveCount(1);
});

test('delayed loader waits 300 ms and reader scroll place is kept when switching views back and forth', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const calls: PersonalRequest[] = [];
  let releaseSince!: () => void;
  const gate = new Promise<void>((done) => {
    releaseSince = done;
  });

  const allFiles = Array.from({ length: 6 }, (_, i) => longFile(`src/all-${i}.ts`, 35));
  const sinceFiles = Array.from({ length: 4 }, (_, i) => longFile(`src/since-${i}.ts`, 35));

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: allFiles },
      calls,
      onSince: async (req) => {
        await gate;
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          head: req.head,
          base: baseSha,
          since: req.since,
          rewritten: false,
          total: sinceFiles.length,
          more: false,
          truncated: false,
          files: sinceFiles,
        };
      },
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(6);

  const scroller = sheet(page);
  await scrolls(scroller, 240);
  const allTop = await scroller.evaluate((el) => el.scrollTop);
  expect(allTop).toBeGreaterThanOrEqual(200);

  await page.clock.pauseAt(now + 60_000);
  await sinceBtn(page).evaluate((el) => (el as HTMLButtonElement).click());

  await page.clock.runFor(299);
  await expect(sheet(page).locator('[data-part=since-loading]')).toHaveText('');
  await page.clock.runFor(2);
  await expect(sheet(page).locator('[data-part=since-loading]')).toContainText('Lecture des changements…');
  await expect(sheet(page).locator('[data-part=since-loading] [data-part=turning]')).toBeVisible();

  releaseSince();
  await page.clock.resume();
  await expect(fileRows(page)).toHaveCount(4);

  await scrolls(scroller, 620);
  const sinceTop = await scroller.evaluate((el) => el.scrollTop);
  expect(sinceTop).toBeGreaterThanOrEqual(550);

  await allBtn(page).evaluate((el) => (el as HTMLButtonElement).click());
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(allTop);

  await sinceBtn(page).evaluate((el) => (el as HTMLButtonElement).click());
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => scroller.evaluate((el) => el.scrollTop)).toBe(sinceTop);
});

test('keyboard navigation, phone viewports (390 px and 844×390), and reduced motion', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const sinceFiles: ChangedFile[] = [
    { path: 'src/rates.ts', status: 'modified', partial: false, patch: '@@ export function rates()\n-old\n+new' },
    { path: 'src/gone.ts', status: 'absent', partial: false, patch: null },
  ];

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/rates.ts'), changed('src/other.ts')] },
      calls: [],
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: true,
        total: sinceFiles.length,
        more: false,
        truncated: false,
        files: sinceFiles,
      }),
    }),
  );

  await openPull(page);
  await sinceBtn(page).focus();
  await expect(sinceBtn(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toBeFocused();
  await expect(fileRows(page)).toHaveCount(2);

  await page.keyboard.press('Tab');
  await expect(allBtn(page)).toBeFocused();
  await page.keyboard.press('Space');
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');

  for (const viewport of [
    { width: 390, height: 844 },
    { width: 844, height: 390 },
  ]) {
    await page.setViewportSize(viewport);
    await sinceBtn(page).click();
    await expect(fileRows(page)).toHaveCount(2);
    const overflow = await sheet(page).evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow, `${viewport.width}x${viewport.height}`).toBeLessThanOrEqual(1);
    const box = await sinceBtn(page).boundingBox();
    expect(box).not.toBeNull();
    expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width);
  }
});

test('touch targets are at least 44 px under a coarse pointer in both themes', { tag: '@flow' }, async ({ browser }) => {
  const context = await browser.newContext({
    hasTouch: true,
    viewport: { width: 390, height: 844 },
    colorScheme: 'dark',
    reducedMotion: 'reduce',
    timezoneId: 'Europe/Paris',
  });
  const page = await context.newPage();
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/rates.ts')] },
      calls: [],
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: false,
        total: 0,
        more: false,
        truncated: false,
        files: [],
      }),
    }),
  );

  await openPull(page);
  for (const btn of [sinceBtn(page), allBtn(page)] as Locator[]) {
    const rect = await btn.boundingBox();
    expect(rect).not.toBeNull();
    expect(rect!.height).toBeGreaterThanOrEqual(44);
  }
  await sinceBtn(page).tap();
  const showAll = sheet(page).getByRole('button', { name: 'Voir tout (1)' });
  await expect(showAll).toBeVisible();
  const showAllRect = await showAll.boundingBox();
  expect(showAllRect!.height).toBeGreaterThanOrEqual(44);
  await context.close();
});

for (const answer of ['unavailable', 'broken'] as const) {
  test(`B1 · a base that moves, then a since reading that fails (${answer}), asks once and offers « Réessayer »`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await seedReadHeads(page, [['atelier/portail#42', head1]]);
    const b2 = 'd'.repeat(40);
    let base = baseSha;
    let minutes = 0;
    let well = false;
    const calls: PersonalRequest[] = [];
    const rig = await open(
      page,
      (b) => {
        setupBoard(b, { head: head2, sinceRead: true });
        b.at = new Date(now + minutes * 60_000).toISOString();
      },
      true,
      true,
      { now, today: true },
    );
    const inner = makePullHandler({
      filesByHead: { [head2]: [wholeC] },
      calls,
      getBase: () => base,
      onSince: (req) =>
        base === b2 && !well
          ? { version: 1, state: answer === 'broken' ? 'ok' : answer }
          : {
              version: 1,
              state: 'ok',
              at: new Date(now + minutes * 60_000).toISOString(),
              head: req.head,
              base,
              since: req.since,
              rewritten: false,
              total: 1,
              more: false,
              truncated: false,
              files: [deltaC],
            },
    });
    attachPersonal(rig, async (req) => {
      await new Promise((go) => setTimeout(go, 80));
      const res = (await inner(req)) as { state: string };
      return res.state === 'ok' ? { ...res, at: new Date(now + minutes * 60_000).toISOString() } : res;
    });

    await openPull(page);
    // The first reading adds this line over the button: a press under way would end beside it.
    await expect(sheet(page).getByText(/^Dernière page lue/)).toBeVisible();
    await sinceBtn(page).click();
    await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (1)');

    base = b2;
    minutes = 7;
    const before = calls.length;
    await poll(page);
    await expect.poll(() => calls.slice(before).filter((c) => c.since).length).toBeGreaterThan(0);
    await expect(sheet(page).locator('[data-part=since-problem]')).toBeVisible();
    await page.waitForTimeout(1500);
    expect(calls.slice(before).filter((c) => c.since).length).toBeLessThanOrEqual(2);

    well = true;
    await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click({ timeout: 3000 });
    await expect(fileRows(page)).toHaveCount(1);
    await expect(sheet(page).locator('[data-part=since-problem]')).toHaveCount(0);
  });
}

test('B1 & L5 · changed, gone on base move, and outage return never loop endlessly', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const b2 = 'd'.repeat(40);
  let base = baseSha;
  let minutes = 0;
  let staleGithub = false;
  let sinceMode: 'changed' | 'gone' | 'unavailable' = 'changed';
  const calls: PersonalRequest[] = [];
  const files = Array.from({ length: 10 }, (_, i) => longFile(`src/f-${i}.ts`, 35));
  const rig = await open(
    page,
    (b) => {
      setupBoard(b, { head: head2, sinceRead: true });
      b.at = new Date(now + minutes * 60_000).toISOString();
      b.sources = [{ name: 'github', stale: staleGithub, readAt: githubAt }];
    },
    true,
    true,
    { now, today: true },
  );
  const inner = makePullHandler({
    filesByHead: { [head2]: files },
    calls,
    getBase: () => base,
    onSince: (req) => {
      if (sinceMode === 'changed') return { version: 1, state: 'changed' };
      if (sinceMode === 'unavailable') return { version: 1, state: 'unavailable' };
      return base === b2
        ? {
            version: 1,
            state: 'ok',
            at: new Date(now + minutes * 60_000).toISOString(),
            head: req.head,
            base,
            since: req.since,
            rewritten: false,
            total: 1,
            more: false,
            truncated: false,
            files: [deltaC],
          }
        : { version: 1, state: 'gone', head: req.head, base, since: req.since };
    },
  });
  attachPersonal(rig, (req) => {
    const res = inner(req) as { state: string };
    return res.state === 'ok' ? { ...res, at: new Date(now + minutes * 60_000).toISOString() } : res;
  });

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(10);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-problem]')).toBeVisible();
  const afterChanged = calls.length;
  await page.waitForTimeout(800);
  expect(calls.slice(afterChanged).filter((c) => c.since).length).toBe(0);

  sinceMode = 'unavailable';
  await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click();
  await expect(sheet(page).locator('[data-part=since-problem]')).toBeVisible();
  staleGithub = true;
  await poll(page);
  staleGithub = false;
  const beforeReturn = calls.length;
  await poll(page);
  await page.waitForTimeout(600);
  expect(calls.slice(beforeReturn).filter((c) => c.since).length).toBe(0);

  sinceMode = 'gone';
  await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click();
  await expect(sheet(page).locator('[data-part=since-gone]')).toBeVisible();
  await expect(fileRows(page)).toHaveCount(10);
  await scrolls(sheet(page), 900);
  const scrolledTop = await sheet(page).evaluate((el) => el.scrollTop);
  base = b2;
  minutes = 7;
  const beforeGoneBase = calls.length;
  await poll(page);
  await page.waitForTimeout(600);
  expect(calls.slice(beforeGoneBase).filter((c) => c.since).length).toBe(0);
  await expect(sheet(page).locator('[data-part=since-gone]')).toBeVisible();
  await expect(fileRows(page)).toHaveCount(10);
  expect(await sheet(page).evaluate((el) => el.scrollTop)).toBeGreaterThanOrEqual(scrolledTop - 40);
});

test('a base move reads every loaded since page again when a reply comes before the window is drawn', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const b2 = 'd'.repeat(40);
  let base = baseSha;
  let at = now;
  const calls: PersonalRequest[] = [];
  const files = Array.from({ length: 50 }, (_, i) => changed(`src/f-${String(i).padStart(2, '0')}.ts`));
  const answer = (req: PersonalRequest) => {
    const p = req.files ?? 1;
    return {
      version: 1, state: 'ok', at: new Date(at).toISOString(), head: req.head, base, since: req.since, rewritten: false,
      total: 50, more: p * 20 < 50, truncated: false, files: files.slice((p - 1) * 20, p * 20),
    };
  };
  const rig = await open(page, (b) => {
    setupBoard(b, { head: head2, sinceRead: true, withAgent: true });
    b.at = new Date(at).toISOString();
  }, true, true, { now, today: true });
  attachPersonal(rig, makePullHandler({ filesByHead: { [head2]: files }, calls, getBase: () => base, getAt: () => at, onSince: answer }));
  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();
  for (const count of [40, 50]) {
    await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
    await expect(fileRows(page)).toHaveCount(count);
  }
  const row = fileList(page).locator('[data-row="src/f-45.ts"]');
  await row.locator('summary').click();
  await row.locator('[data-sign="+"]').first().click();
  const box = sheet(page).getByRole('textbox', { name: /^Correction/ });
  await box.pressSequentially('abc');
  base = b2;
  at = now + 7 * 60_000;
  await page.evaluate(
    (replies) => {
      type Invoke = (name: string, query: { request?: { personal?: { since?: string; files?: number } } }) => Promise<unknown>;
      const native = window as unknown as { __TAURI_INTERNALS__: { invoke: Invoke }; asked: number[] };
      const invoke = native.__TAURI_INTERNALS__.invoke;
      native.asked = [];
      native.__TAURI_INTERNALS__.invoke = (name, query) => {
        const ask = query?.request?.personal;
        if (!ask?.since || !ask.files) return invoke(name, query);
        native.asked.push(ask.files);
        return Promise.resolve(replies[ask.files - 1]);
      };
    },
    [1, 2, 3].map((files) => answer({ head: head2, since: head1, files } as PersonalRequest)),
  );
  const before = calls.length;
  await poll(page);
  await expect.poll(() => calls.slice(before).some((c) => !c.since && !c.files)).toBe(true);
  await expect(page.locator('main')).toHaveAttribute('aria-busy', 'false');
  await box.press('Escape');
  await expect.poll(() => page.evaluate(() => (window as unknown as { asked: number[] }).asked)).toEqual([1, 2, 3]);
  await expect(fileRows(page)).toHaveCount(50);
});

test('M1 & H4 · past 20 files, a base move keeps all loaded since pages, scroll place, and correction line', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const b2 = 'd'.repeat(40);
  let base = baseSha;
  let minutes = 0;
  const files50 = Array.from({ length: 50 }, (_, i) => changed(`src/f-${String(i).padStart(2, '0')}.ts`));
  const calls: PersonalRequest[] = [];
  const rig = await open(
    page,
    (b) => {
      setupBoard(b, { head: head2, sinceRead: true, withAgent: true });
      b.at = new Date(now + minutes * 60_000).toISOString();
    },
    true,
    true,
    { now, today: true },
  );
  const inner = makePullHandler({
    filesByHead: { [head2]: files50 },
    calls,
    getBase: () => base,
    onSince: (req) => {
      if (req.base && req.base !== base) return { version: 1, state: 'changed' };
      const p = req.files ?? 1;
      return {
        version: 1,
        state: 'ok',
        at: new Date(now + minutes * 60_000).toISOString(),
        head: req.head,
        base,
        since: req.since,
        rewritten: false,
        total: 50,
        more: p * 20 < 50,
        truncated: false,
        files: files50.slice((p - 1) * 20, p * 20),
      };
    },
  });
  attachPersonal(rig, (req) => {
    const res = inner(req) as { state: string };
    return res.state === 'ok' ? { ...res, at: new Date(now + minutes * 60_000).toISOString() } : res;
  });

  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (50)');
  for (const count of [40, 50]) {
    await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
    await expect(fileRows(page)).toHaveCount(count);
  }
  const row45 = fileList(page).locator('[data-row="src/f-45.ts"]');
  await row45.locator('summary').click();
  await row45.locator('[data-sign="+"]').first().click();
  const box = sheet(page).getByRole('textbox', { name: /^Correction/ });
  await box.pressSequentially('abc');
  const topBefore = await sheet(page).evaluate((el) => el.scrollTop);
  expect(topBefore).toBeGreaterThan(500);

  base = b2;
  minutes = 7;
  const before = calls.length;
  await poll(page);
  await expect.poll(() => calls.slice(before).some((c) => !c.since && !c.files)).toBe(true);
  await expect(box).toBeVisible();
  await expect(fileRows(page)).toHaveCount(50);

  await box.press('Escape');
  await expect.poll(() => calls.slice(before).filter((c) => c.since && c.base === b2).length).toBeGreaterThanOrEqual(3);
  await expect(fileRows(page)).toHaveCount(50);
  await expect(row45).toBeVisible();
  await expect(sheet(page).getByText(/sans sa ligne/)).toHaveCount(0);
  const topAfter = await sheet(page).evaluate((el) => el.scrollTop);
  expect(Math.abs(topAfter - topBefore)).toBeLessThan(80);
});

test('M1 · since pages that come before their wait is drawn are all read again when the base moves', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const b2 = 'd'.repeat(40);
  let base = baseSha;
  let minutes = 0;
  const files50 = Array.from({ length: 50 }, (_, i) => changed(`src/f-${String(i).padStart(2, '0')}.ts`));
  const at = () => new Date(now + minutes * 60_000).toISOString();
  const rig = await open(
    page,
    (b) => {
      setupBoard(b, { head: head2, sinceRead: true, withAgent: true });
      b.at = at();
    },
    true,
    true,
    { now, today: true },
  );
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: files50 },
      calls: [],
      getBase: () => base,
      getAt: () => now + minutes * 60_000,
      onSince: (req) => {
        if (req.base && req.base !== base) return { version: 1, state: 'changed' };
        const p = req.files ?? 1;
        return {
          version: 1,
          state: 'ok',
          at: at(),
          head: req.head,
          base,
          since: req.since,
          rewritten: false,
          total: 50,
          more: p * 20 < 50,
          truncated: false,
          files: files50.slice((p - 1) * 20, p * 20),
        };
      },
    }),
  );
  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();
  for (const count of [40, 50]) {
    await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
    await expect(fileRows(page)).toHaveCount(count);
  }

  /** The first page brings the answers of the others, which then come at once: no frame is drawn while they are awaited. */
  await page.evaluate((b2) => {
    type Query = { request?: { personal?: { base?: string; since?: string; files: number } } };
    const host = window as unknown as { asked: number[]; __TAURI_INTERNALS__: { invoke: (name: string, query: Query) => Promise<unknown> } };
    const native = host.__TAURI_INTERNALS__;
    const invoke = native.invoke;
    const ready = new Map<number, unknown>();
    host.asked = [];
    native.invoke = async (name, query) => {
      const personal = query?.request?.personal;
      if (!personal?.since || personal.base !== b2) return invoke(name, query);
      host.asked.push(personal.files);
      if (personal.files === 1)
        for (const files of [1, 2, 3]) ready.set(files, await invoke(name, { ...query, request: { personal: { ...personal, files } } }));
      return ready.get(personal.files);
    };
  }, b2);
  base = b2;
  minutes = 7;
  await poll(page);
  await expect.poll(() => page.evaluate(() => (window as unknown as { asked: number[] }).asked)).toEqual([1, 2, 3]);
  await expect(fileRows(page)).toHaveCount(50);
});

test('M2 & L3 · L on a file without a mark marks nothing else, and a reverted file correction says pas affichée ici in Tout', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const reverted = changed('src/b-reverted.ts', { patch: '@@ -5,2 +5,2 @@\n const keep = 1;\n-const other = compute(9);\n+const restored = compute(3);' });
  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true, withAgent: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [wholeC, changed('src/z.ts')] },
      calls: [],
      onSince: (req) => ({
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        since: req.since,
        rewritten: false,
        total: 2,
        more: false,
        truncated: false,
        files: [reverted, deltaC],
      }),
    }),
  );

  await openPull(page, 'Affiner les droits', true);
  await sinceBtn(page).click();
  await expect(fileRows(page)).toHaveCount(2);
  await expect(fileList(page).locator('[data-row="src/b-reverted.ts"] summary')).toContainText('plus dans le changement');
  await expect(sheet(page).getByRole('button', { name: 'Marquer lu, src/b-reverted.ts' })).toHaveCount(0);

  await sheet(page).getByRole('group', { name: 'Changements de src/b-reverted.ts' }).focus();
  await page.keyboard.press('l');
  await expect(fileList(page).locator('[data-row="src/c.ts"] summary')).toContainText('à lire');
  await expect(fileList(page).locator('[data-row="src/c.ts"] summary')).not.toContainText(/\blu\b/);

  await sheet(page).getByRole('group', { name: 'Changements de src/b-reverted.ts' }).locator('[data-sign="+"]').first().click();
  const box = sheet(page).getByRole('textbox', { name: /^Correction/ });
  await box.fill('Pas comme avant');
  await box.press('Escape');
  await allBtn(page).click();
  const adrift = sheet(page).getByRole('region', { name: 'Une correction sans sa ligne' });
  await expect(adrift).toContainText('pas affichée ici');
  await expect(adrift).not.toContainText('disparue depuis');
});

test('M3 · a file that left the change does not load every page of Tout, and a failed lookup page keeps Fusionner', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const files600 = Array.from({ length: 600 }, (_, i) => changed(`src/f-${String(i).padStart(3, '0')}.ts`));
  const calls: PersonalRequest[] = [];
  let failPage3 = false;
  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  const inner = makePullHandler({
    filesByHead: { [head2]: files600 },
    calls,
    onSince: (req) => ({
      version: 1,
      state: 'ok',
      at: new Date(now).toISOString(),
      head: req.head,
      base: baseSha,
      since: req.since,
      rewritten: false,
      total: 1,
      more: false,
      truncated: false,
      files: [changed('src/reverted.ts')],
    }),
  });
  attachPersonal(rig, (req) => {
    if (failPage3 && !req.since && req.files === 3) {
      calls.push(req);
      return { version: 1, state: 'unavailable' };
    }
    return inner(req);
  });

  await openPull(page);
  await expect(allBtn(page)).toHaveText('Tout (600)');
  await expect(sheet(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  await sinceBtn(page).click();
  await expect(fileList(page).locator('[data-row="src/reverted.ts"]')).toBeVisible();
  await page.waitForTimeout(800);
  const wholePages = calls.filter((c) => !c.since && c.files).map((c) => c.files!);
  expect(wholePages.length).toBeLessThanOrEqual(6);
  expect(Math.max(...wholePages)).toBeLessThanOrEqual(6);
  await expect(sheet(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();

  failPage3 = true;
  await page.reload();
  await openPull(page);
  await expect(sheet(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
  await sinceBtn(page).click();
  await expect.poll(() => calls.some((c) => !c.since && c.files === 3)).toBe(true);
  await page.waitForTimeout(500);
  await expect(sheet(page).getByRole('link', { name: /Fusionner #42/ })).toBeVisible();
  await expect(sheet(page)).not.toContainText('Lecture GitHub incomplète');
});

test('L1 & L4 · marking old files while a new base loads never records head, and page-2 retry keeps focus near Fichiers suivants', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const b2 = 'd'.repeat(40);
  let base = baseSha;
  let minutes = 0;
  let releaseNewBase!: () => void;
  let newBaseWaiting = false;
  const newBaseGate = new Promise<void>((done) => {
    releaseNewBase = done;
  });
  const rig = await open(
    page,
    (b) => {
      setupBoard(b, { head: head2, sinceRead: true });
      b.at = new Date(now + minutes * 60_000).toISOString();
    },
    true,
    true,
    { now, today: true },
  );
  const inner = makePullHandler({
    filesByHead: { [head2]: [changed('src/a.ts')] },
    calls: [],
    getBase: () => base,
  });
  attachPersonal(rig, async (req) => {
    if (base === b2 && !req.since && req.files) {
      newBaseWaiting = true;
      await newBaseGate;
      return {
        version: 1,
        state: 'ok',
        at: new Date(now + minutes * 60_000).toISOString(),
        head: req.head,
        base,
        files: [changed('src/a.ts', { patch: '@@ -1 +1 @@\n-was\n+never seen' })],
      };
    }
    const res = inner(req) as { state: string };
    return res.state === 'ok' ? { ...res, at: new Date(now + minutes * 60_000).toISOString() } : res;
  });

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(1);
  base = b2;
  minutes = 7;
  await poll(page);
  await expect.poll(() => newBaseWaiting).toBe(true);
  await sheet(page).getByRole('button', { name: 'Marquer lu, src/a.ts' }).click();
  await page.waitForTimeout(250);
  expect(await readStoredHeads(page)).toEqual([['atelier/portail#42', head1]]);
  releaseNewBase();
  await expect(fileList(page).locator('[data-row="src/a.ts"] summary')).toContainText('à lire');
  expect(await readStoredHeads(page)).toEqual([['atelier/portail#42', head1]]);

  const files30 = Array.from({ length: 30 }, (_, i) => changed(`src/s-${String(i).padStart(2, '0')}.ts`));
  let failP2 = true;
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: files30 },
      calls: [],
      onSince: (req) => {
        if (req.files === 2 && failP2) return { version: 1, state: 'unavailable' };
        const p = req.files ?? 1;
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          head: req.head,
          base: baseSha,
          since: req.since,
          rewritten: false,
          total: 30,
          more: p * 20 < 30,
          truncated: false,
          files: files30.slice((p - 1) * 20, p * 20),
        };
      },
    }),
  );
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(fileRows(page)).toHaveCount(20);
  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  const retryP2 = sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' });
  await expect(retryP2).toBeVisible();
  failP2 = false;
  await retryP2.focus();
  await page.keyboard.press('Enter');
  await expect(fileRows(page)).toHaveCount(30);
  await expect(sinceBtn(page)).not.toBeFocused();
  const focusedRow = await page.evaluate(() => document.activeElement?.closest('[data-row]')?.getAttribute('data-row') ?? '');
  expect(focusedRow).toMatch(/^src\/s-20\.ts|^src\/$/);
});

test.describe('visual captures for manual inspection', () => {
  const out = process.env.CAPTURE_SINCE_SHOTS;
  test.skip(!out);

  for (const theme of ['light', 'dark'] as const) {
    for (const [label, viewport, touch] of [
      ['1440', { width: 1440, height: 900 }, false],
      ['1024', { width: 1024, height: 768 }, false],
      ['390', { width: 390, height: 844 }, true],
      ['844x390', { width: 844, height: 390 }, true],
    ] as const) {
      test(`capture ${label} ${theme}`, async ({ browser }) => {
        const context = await browser.newContext({
          viewport,
          hasTouch: touch,
          colorScheme: theme,
          reducedMotion: 'reduce',
          timezoneId: 'Europe/Paris',
        });
        const page = await context.newPage();
        await page.clock.install({ time: now });
        await seedReadHeads(page, [['atelier/portail#42', head1]]);
        const rewrittenFiles: ChangedFile[] = [
          { path: 'src/rates.ts', status: 'modified', partial: false, patch: '@@ export function rates() {\n const day = today();\n-  return oldRates(day);\n+  return newRates(day);' },
          { path: 'src/removed.ts', status: 'absent', partial: false, patch: null },
        ];
        const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
        attachPersonal(
          rig,
          makePullHandler({
            filesByHead: { [head2]: [changed('src/rates.ts'), changed('src/other.ts')] },
            calls: [],
            onSince: (req) => ({
              version: 1,
              state: 'ok',
              at: new Date(now).toISOString(),
              head: req.head,
              base: baseSha,
              since: req.since,
              rewritten: true,
              total: rewrittenFiles.length,
              more: false,
              truncated: true,
              files: rewrittenFiles,
            }),
          }),
        );
        await openPull(page);
        await sinceBtn(page).click();
        await expect(sheet(page).locator('[data-part=since-rewritten]')).toBeVisible();
        await expect(fileRows(page)).toHaveCount(2);
        await fileList(page).locator('[data-row="src/removed.ts"] summary').click();
        await expect(sheet(page)).toContainText('Ce fichier ne figure plus dans le changement de cette PR.');
        await page.screenshot({ path: `${out}/since-${label}-${theme}.png` });
        await context.close();
      });
    }
  }
});
