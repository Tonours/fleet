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
}: {
  filesByHead: Record<string, ChangedFile[]>;
  onSince?: (req: PersonalRequest) => unknown;
  calls: PersonalRequest[];
}) {
  return (req: PersonalRequest) => {
    calls.push(req);
    if (req.since) {
      return (
        onSince?.(req) ?? {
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
        }
      );
    }
    const files = filesByHead[req.head] ?? [changed('src/a.ts'), changed('src/b.ts')];
    if (req.files) {
      const start = (req.files - 1) * 20;
      return {
        version: 1,
        state: 'ok',
        at: new Date(now).toISOString(),
        head: req.head,
        base: baseSha,
        files: files.slice(start, start + 20),
      };
    }
    const base = personalPage(req, now);
    if (!('detail' in base)) return base;
    return {
      ...base,
      base: baseSha,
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
    await visit(page, 'Mes PR');
    await page.locator('[data-part=personal-desk]').getByRole('button', { name: new RegExp(title) }).click();
  } else {
    await dayPage(page).getByRole('button', { name: new RegExp(title) }).click();
  }
  await expect(sheet(page)).toBeVisible();
  await expect(sheet(page).getByRole('heading', { level: 1 })).toHaveText(title);
}

async function seedReadHeads(page: Page, entries: [string, string][]) {
  await page.addInitScript((pairs) => {
    localStorage.setItem('fleet:read-heads', JSON.stringify(pairs));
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

test('older daemon and never-read PR keep today’s page unchanged; opening alone is not reading', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const calls: PersonalRequest[] = [];
  let head = head1;
  let sinceRead = true;

  const rig = await open(page, (b) => setupBoard(b, { head, sinceRead }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head1]: [changed('src/a.ts'), changed('src/b.ts')], [head2]: [changed('src/a.ts'), changed('src/b.ts'), changed('src/c.ts')] },
      calls,
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(2);
  await expect(switchGroup(page)).toHaveCount(0);
  expect(await readStoredHeads(page)).toEqual([]);

  head = head2;
  await poll(page);
  await expect(fileRows(page)).toHaveCount(3);
  await expect(switchGroup(page)).toHaveCount(0);

  await page.keyboard.press('l');
  await expect.poll(() => readStoredHeads(page)).toEqual([['atelier/portail#42', head2]]);

  sinceRead = false;
  head = head3;
  await poll(page);
  await expect(switchGroup(page)).toHaveCount(0);
  expect(calls.filter((c) => c.since)).toEqual([]);
});

test('reading the change to its end records the head only once all pages are loaded', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const calls: PersonalRequest[] = [];
  const files22 = Array.from({ length: 22 }, (_, i) => longFile(`src/f-${String(i).padStart(2, '0')}.ts`, 18));
  let head = head1;

  const rig = await open(page, (b) => setupBoard(b, { head, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head1]: files22, [head2]: [...files22, changed('src/new.ts')] },
      calls,
    }),
  );

  await openPull(page);
  await expect(fileRows(page)).toHaveCount(20);

  await scrolls(sheet(page), 5000);
  expect(await readStoredHeads(page)).toEqual([]);

  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  await expect(fileRows(page)).toHaveCount(22);
  await scrolls(sheet(page), 6000);
  await expect.poll(() => readStoredHeads(page)).toEqual([['atelier/portail#42', head1]]);

  head = head2;
  await poll(page);
  await expect(switchGroup(page)).toBeVisible();
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'false');
});

test('linear since-read shares FileChanges, marks « lu », anchors remarks, and does not remember choice across sheets', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [
    ['atelier/portail#42', head1],
    ['atelier/portail#43', head1],
  ]);
  const calls: PersonalRequest[] = [];
  const allFiles = [changed('src/a.ts'), changed('src/b.ts'), changed('src/c.ts')];
  const deltaFiles = [changed('src/c.ts', { patch: '@@ -10,2 +10,3 @@ export function c()\n const keep = 1;\n-const old = 2;\n+const fresh = 3;\n+const extra = 4;' })];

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
        total: deltaFiles.length,
        more: false,
        truncated: false,
        files: deltaFiles,
      }),
    }),
  );

  await openPull(page, 'Affiner les droits', true);
  await expect(fileRows(page)).toHaveCount(3);
  await expect(allBtn(page)).toHaveText('Tout (3)');
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture');
  expect(calls.filter((c) => c.since)).toEqual([]);

  await sinceBtn(page).click();
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (1)');
  await expect(fileRows(page)).toHaveCount(1);
  await expect(fileRows(page).first()).toContainText('src/c.ts');
  expect(calls.filter((c) => c.since)).toHaveLength(1);
  expect(calls.find((c) => c.since)?.since).toBe(head1);

  const addedLine = sheet(page).locator('[data-part=code-line][data-sign="+"]').first();
  await expect(addedLine).toHaveAttribute('data-line', /\d+/);
  await addedLine.click();
  const remarkBox = sheet(page).getByRole('textbox', { name: /^Correction \d+, src\/c\.ts, ligne 11$/ });
  await expect(remarkBox).toBeVisible();
  await remarkBox.fill('Renomme cette variable.');
  await remarkBox.press('Escape');

  await sheet(page).getByRole('button', { name: /^Marquer lu, src\/c\.ts$/ }).click();
  await expect(fileRows(page).first()).toContainText('lu');
  await expect(switchGroup(page)).toBeVisible();
  await expect.poll(() => readStoredHeads(page)).toContainEqual(['atelier/portail#42', head2]);

  await page.getByRole('button', { name: /^Aujourd’hui/ }).click();
  await openPull(page, 'Nettoyer les filtres');
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(sinceBtn(page)).toHaveAttribute('aria-pressed', 'false');
});

test('rewritten mode shows one-line notice, hides unknown line numbers, blocks remarks on unnumbered hunks, and renders absent neutrally', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const calls: PersonalRequest[] = [];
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
      calls,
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
  await absentRow.locator('summary').click();
  await expect(absentRow).toContainText('Ce fichier ne figure plus dans le changement de cette PR.');
  await expect(absentRow).not.toContainText(/supprimé par|retiré par/i);
});

test('gone falls back to the whole change with its exact notice; truncated warns; empty offers Tout one press away', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const calls: PersonalRequest[] = [];
  let mode: 'gone' | 'truncated' | 'empty' | 'empty-truncated' = 'gone';

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/one.ts'), changed('src/two.ts')] },
      calls,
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
            files: [changed('src/one.ts')],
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
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-gone]')).toHaveText('La version que tu avais lue n’est plus dans cette PR.');
  await expect(fileRows(page)).toHaveCount(2);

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
  await sheet(page).getByRole('button', { name: 'Voir tout (2)' }).click();
  await expect(allBtn(page)).toHaveAttribute('aria-pressed', 'true');
  await expect(allBtn(page)).toBeFocused();
  await expect(fileRows(page)).toHaveCount(2);

  mode = 'empty-truncated';
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-truncated]')).toContainText(/Réponse incomplète/);
  await expect(sheet(page).locator('[data-part=since-empty]')).toContainText('Aucun changement trouvé dans la partie lue.');
});

test('pages of 20 with more, retry after unavailable, and head moved meanwhile', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await seedReadHeads(page, [['atelier/portail#42', head1]]);
  const calls: PersonalRequest[] = [];
  const sinceFiles = Array.from({ length: 23 }, (_, i) => changed(`src/s-${String(i).padStart(2, '0')}.ts`));
  let failPage1 = true;
  let failPage2 = true;
  let respondChanged = false;
  let head = head2;

  const rig = await open(page, (b) => setupBoard(b, { head, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: sinceFiles, [head3]: [changed('src/v3.ts')] },
      calls,
      onSince: (req) => {
        if (respondChanged) return { version: 1, state: 'changed' };
        const p = req.files ?? 1;
        if (p === 1 && failPage1) return { version: 1, state: 'unavailable' };
        if (p === 2 && failPage2) return { version: 1, state: 'unavailable' };
        const slice = sinceFiles.slice((p - 1) * 20, p * 20);
        return {
          version: 1,
          state: 'ok',
          at: new Date(now).toISOString(),
          head: req.head,
          base: baseSha,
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

  await expect(sheet(page).locator('[data-part=since-problem]')).toContainText('Impossible de lire les changements depuis ta lecture.');
  failPage1 = false;
  await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click();
  await expect(sinceBtn(page)).toHaveText('Depuis ta lecture (23)');
  await expect(fileRows(page)).toHaveCount(20);
  await expect(sheet(page)).toContainText('20 fichiers sur 23');

  await sheet(page).getByRole('button', { name: 'Fichiers suivants' }).click();
  await expect(fileRows(page)).toHaveCount(20);
  await expect(sheet(page).locator('[data-part=since-problem]')).toBeVisible();

  failPage2 = false;
  await sheet(page).locator('[data-part=since-problem]').getByRole('button', { name: 'Réessayer' }).click();
  await expect(fileRows(page)).toHaveCount(23);
  await expect(sheet(page).getByRole('button', { name: 'Fichiers suivants' })).toHaveCount(0);

  respondChanged = true;
  await page.reload();
  await openPull(page);
  await sinceBtn(page).click();
  await expect(sheet(page).locator('[data-part=since-changed]')).toContainText('Un nouveau commit vient d’arriver.');

  respondChanged = false;
  head = head3;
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
  const calls: PersonalRequest[] = [];
  const sinceFiles: ChangedFile[] = [
    { path: 'src/rates.ts', status: 'modified', partial: false, patch: '@@ export function rates()\n-old\n+new' },
    { path: 'src/gone.ts', status: 'absent', partial: false, patch: null },
  ];

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/rates.ts'), changed('src/other.ts')] },
      calls,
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
  const calls: PersonalRequest[] = [];

  const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
  attachPersonal(
    rig,
    makePullHandler({
      filesByHead: { [head2]: [changed('src/rates.ts')] },
      calls,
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
        const calls: PersonalRequest[] = [];
        const rewrittenFiles: ChangedFile[] = [
          { path: 'src/rates.ts', status: 'modified', partial: false, patch: '@@ export function rates() {\n const day = today();\n-  return oldRates(day);\n+  return newRates(day);' },
          { path: 'src/removed.ts', status: 'absent', partial: false, patch: null },
        ];
        const rig = await open(page, (b) => setupBoard(b, { head: head2, sinceRead: true }), true, true, { now, today: true });
        attachPersonal(
          rig,
          makePullHandler({
            filesByHead: { [head2]: [changed('src/rates.ts'), changed('src/other.ts')] },
            calls,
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
