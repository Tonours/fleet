import { expect, test, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import type { CheckLog, PersonalRead } from '../src/usePull';
import { personal, personalPage } from './personal';
import { finger, pocket, unfit } from './phone';
import { open, poll, visit } from './rig';
import { checking, links, part, passed, read, ready, second, sheet, step } from './sheet';

const headA = 'a'.repeat(40);
const headB = 'b'.repeat(40);
const baseSha = 'c'.repeat(40);

type PersonalQuery = PersonalRead[0];

const sampleLog = (over: Partial<CheckLog> = {}): CheckLog => ({
  name: 'tests',
  status: 'FAILURE',
  url: 'https://github.com/atelier/portail/actions/runs/77/job/88',
  actions: true,
  step: 'Run unit tests',
  failedSteps: ['Run unit tests'],
  lines: [
    'FAIL src/auth.test.ts',
    'Expected 200 but received 500',
    '##[error]Process completed with exit code 1.',
  ],
  truncated: false,
  ...over,
});

function withPersonalChecks(
  page: Page,
  {
    checkLog = true,
    partial = false,
    head = () => headA,
    base = () => baseSha,
    updatedAt,
    items = [
      { name: 'tests', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' },
      { name: 'build', status: 'SUCCESS', url: 'https://github.com/atelier/portail/actions/runs/77/job/87' },
      { name: 'lint', status: 'SKIPPED', url: null },
    ],
    onCheck,
  }: {
    checkLog?: boolean;
    partial?: boolean;
    head?: () => string;
    base?: () => string;
    updatedAt?: () => string | undefined;
    items?: { name: string; status: string; url: string | null }[];
    onCheck?: (query: PersonalQuery) => unknown;
  } = {},
) {
  const calls: PersonalQuery[] = [];
  const checkCalls = () => calls.filter((q) => q.check !== undefined);
  const start = open(
    page,
    (board: Reading) => {
      personal(board);
      board.desktop.checkLog = checkLog;
      board.prs!.groups![0].items[0].head = head();
      const at = updatedAt?.();
      if (at) board.prs!.groups![0].items[0].updatedAt = at;
    },
    true,
    false,
    {
      prepare(chat) {
        const prev = chat.handle;
        chat.handle = (q) => {
          if (q.personal) {
            calls.push(q.personal);
            if (q.personal.check !== undefined) {
              if (onCheck) return onCheck(q.personal) as ReturnType<typeof prev>;
              return {
                version: 1,
                state: 'ok',
                at: new Date().toISOString(),
                head: q.personal.head,
                base: base(),
                log: sampleLog({ name: q.personal.check }),
              } as ReturnType<typeof prev>;
            }
            const reply = personalPage(q.personal, Date.now());
            if ('detail' in reply && reply.detail) {
              return {
                ...reply,
                base: base(),
                detail: { ...reply.detail, checks: { partial, summary: 'FAILURE', items } },
              } as ReturnType<typeof prev>;
            }
            return reply as ReturnType<typeof prev>;
          }
          return prev(q);
        };
      },
    },
  );
  return { start, calls, checkCalls };
}

async function openPersonalSheet(page: Page) {
  await visit(page, 'Mes PR');
  await page.locator('[data-part=personal-desk]').getByRole('button', { name: /Affiner les droits/ }).click();
  const detail = page.getByRole('region', { name: 'Détail GitHub' });
  await expect(detail.locator('[data-step=checking]')).toBeVisible();
  return detail;
}

test('Personal PR sheet reads failed check log on demand once per head, copies and opens daemon link', { tag: '@flow' }, async ({ page }) => {
  let currentHead = headA;
  const setup = withPersonalChecks(page, {
    head: () => currentHead,
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        truncated: true,
        failedSteps: ['Run unit tests', 'Post summary'],
      }),
    }),
  });
  const rig = await setup.start;
  const browser = await links(page);
  await page.evaluate(() => {
    const w = window as unknown as { __copied?: string[] };
    w.__copied = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: (text: string) => Promise.resolve(w.__copied!.push(text)) },
    });
  });

  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  await expect(checks.getByRole('button', { name: /^tests/ })).toHaveAttribute('aria-expanded', 'false');
  await expect(checks.getByRole('link', { name: /Ouvrir le contrôle build/ })).toBeVisible();
  expect(setup.checkCalls()).toHaveLength(0);

  const trigger = checks.getByRole('button', { name: /^tests/ });
  await trigger.click();
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
  const panel = checks.locator('[data-part=check-log-panel]');
  await expect(panel).toContainText('Étape en échec : Run unit tests (+1 autre)');
  await expect(panel).toContainText('FAIL src/auth.test.ts');
  await expect(panel).toContainText('Extrait coupé');
  const font = await panel.locator('[data-part=check-log-code]').evaluate((el) => getComputedStyle(el).fontFamily);
  expect(font).toMatch(/Geist Mono|monospace/);

  expect(setup.checkCalls()).toHaveLength(1);
  expect(setup.checkCalls()[0]).toMatchObject({
    repo: 'atelier/portail',
    number: 42,
    head: headA,
    check: 'tests',
  });
  expect(setup.checkCalls()[0].base).toBeUndefined();

  await panel.getByRole('button', { name: 'Copier', exact: true }).click();
  await expect(panel).toContainText('Copié');
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual([
    'FAIL src/auth.test.ts\nExpected 200 but received 500\n##[error]Process completed with exit code 1.',
  ]);

  await panel.getByRole('button', { name: 'Copier le lien de tests' }).click();
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied.at(-1))).toBe(
    'https://github.com/atelier/portail/actions/runs/77/job/88',
  );

  await panel.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened).toEqual(['https://github.com/atelier/portail/actions/runs/77/job/88']);

  await trigger.click();
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  await expect(panel).toHaveCount(0);
  await trigger.click();
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
  await expect(panel).toContainText('FAIL src/auth.test.ts');
  expect(setup.checkCalls()).toHaveLength(1);

  currentHead = headB;
  await rig.refresh();
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  expect(setup.checkCalls()).toHaveLength(1);
  await trigger.click();
  await expect(panel).toContainText('FAIL src/auth.test.ts');
  expect(setup.checkCalls()).toHaveLength(2);
  expect(setup.checkCalls()[1].head).toBe(headB);
});

test('Only renders Ouvrir sur GitHub when the daemon provides a safe URL', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'no-url', status: 'FAILURE', url: null },
      { name: 'bad-url', status: 'FAILURE', url: 'javascript:alert(1)' },
    ],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        url: q.check === 'no-url' ? null : 'javascript:alert(1)',
      }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');

  await checks.getByRole('button', { name: /no-url/ }).click();
  const firstPanel = checks.locator('[data-part=check-log-panel]').first();
  await expect(firstPanel).toContainText('FAIL src/auth.test.ts');
  await expect(firstPanel.getByRole('link')).toHaveCount(0);

  await checks.getByRole('button', { name: /bad-url/ }).click();
  const secondPanel = checks.locator('[data-part=check-log-panel]').nth(1);
  await expect(secondPanel).toContainText('FAIL src/auth.test.ts');
  await expect(secondPanel.getByRole('link')).toHaveCount(0);
});

test('Order sheet reads required and optional failed checks on demand and skips orders without full head', { tag: '@flow' }, async ({ page }) => {
  const checkCalls: PersonalQuery[] = [];
  const orderWithFails = ready({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [...passed('build'), { name: 'tests', state: 'failed' }],
      optional: { failed: ['visual'], more: 1, running: false, whole: true },
    },
  });
  const orderNoHead = ready({
    id: 'o9k2m9x4qa',
    slug: 'sans-head',
    title: 'Ordre sans head',
    pr: {
      number: 242,
      url: 'https://github.com/atelier/portail/pull/242',
      weakened: [],
      checks: [{ name: 'tests', state: 'failed' }],
      optional: { failed: ['visual'], more: 0, running: false, whole: true },
    },
  });
  await read(page, orderWithFails, {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      chat.factory.orders = [orderWithFails, orderNoHead];
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) {
          checkCalls.push(q.personal);
          return {
            version: 1,
            state: 'ok',
            at: new Date().toISOString(),
            head: q.personal.head,
            base: baseSha,
            log: sampleLog({
              name: q.personal.check,
              step: q.personal.check === 'visual' ? 'Visual diff' : 'Run tests',
              lines: [`failure in ${q.personal.check}`],
            }),
          } as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });

  const checks = part(page, 'Contrôles');
  await expect(checks).toBeVisible();
  expect(checkCalls).toHaveLength(0);

  const reqBtn = checks.getByRole('list', { name: 'Contrôles exigés' }).getByRole('button', { name: /^tests/ });
  await reqBtn.click();
  await expect(checks).toContainText('Étape en échec : Run tests');
  await expect(checks).toContainText('failure in tests');
  expect(checkCalls).toHaveLength(1);
  await reqBtn.click();
  await reqBtn.click();
  expect(checkCalls).toHaveLength(1);

  const optBtn = checks.getByRole('list', { name: 'Contrôles facultatifs' }).getByRole('button', { name: /^visual/ });
  await optBtn.click();
  await expect(checks).toContainText('Étape en échec : Visual diff');
  await expect(checks).toContainText('failure in visual');
  expect(checkCalls).toHaveLength(2);
  await expect(checks.getByRole('list', { name: 'Contrôles facultatifs' }).getByRole('button', { name: /1 de plus/ })).toHaveCount(0);

  await sheet(page).getByRole('button', { name: 'Usine' }).click();
  await page.getByRole('list', { name: 'Ordres' }).locator('[data-order=o9k2m9x4qa] [data-item]').click();
  await expect(part(page, 'Contrôles')).toContainText('tests');
  await expect(part(page, 'Contrôles').locator('[data-part=check-log-trigger]')).toHaveCount(0);
});

test('All check log states: delayed loader without height jump, actions:false, empty, unavailable with retry, changed, refused', { tag: '@flow' }, async ({ page }) => {
  const fixedNow = Date.UTC(2027, 0, 1, 10, 0, 0);
  await page.clock.install({ time: fixedNow });
  let mode: 'hold' | 'no-actions' | 'no-actions-null' | 'empty' | 'unavailable' | 'ready' | 'changed' | 'refused' = 'hold';
  let release: (() => void) | undefined;
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'slow', status: 'FAILURE', url: null },
      { name: 'external', status: 'FAILURE', url: null },
      { name: 'external-nolink', status: 'FAILURE', url: null },
      { name: 'empty', status: 'FAILURE', url: null },
      { name: 'flaky', status: 'FAILURE', url: null },
      { name: 'moved', status: 'FAILURE', url: null },
      { name: 'denied', status: 'FAILURE', url: null },
    ],
    onCheck: async (q) => {
      if (q.check === 'slow') {
        await new Promise<void>((resolve) => {
          release = resolve;
        });
        return { version: 1, state: 'ok', at: new Date().toISOString(), head: q.head, base: baseSha, log: sampleLog({ name: 'slow' }) };
      }
      if (q.check === 'external') {
        return {
          version: 1,
          state: 'ok',
          at: new Date().toISOString(),
          head: q.head,
          base: baseSha,
          log: { name: 'external', status: 'FAILURE', url: 'https://ci.example.test/runs/9', actions: false, step: null, failedSteps: [], lines: [], truncated: false },
        };
      }
      if (q.check === 'external-nolink') {
        return {
          version: 1,
          state: 'ok',
          at: new Date().toISOString(),
          head: q.head,
          base: baseSha,
          log: { name: 'external-nolink', status: 'FAILURE', url: null, actions: false, step: null, failedSteps: [], lines: [], truncated: false },
        };
      }
      if (q.check === 'empty') {
        return {
          version: 1,
          state: 'ok',
          at: new Date().toISOString(),
          head: q.head,
          base: baseSha,
          log: sampleLog({ name: 'empty', lines: [], step: 'Upload artifacts' }),
        };
      }
      if (q.check === 'flaky') {
        if (mode === 'unavailable') {
          mode = 'ready';
          return { version: 1, state: 'unavailable' };
        }
        return { version: 1, state: 'ok', at: new Date().toISOString(), head: q.head, base: baseSha, log: sampleLog({ name: 'flaky', lines: ['recovered line'] }) };
      }
      if (q.check === 'moved') return { version: 1, state: 'changed' };
      return { version: 1, state: 'refused' };
    },
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');

  await page.clock.pauseAt(fixedNow + 60_000);
  const slowBtn = checks.getByRole('button', { name: /^slow\s+Échec$/ });
  await slowBtn.click();
  const slowPanel = checks.getByRole('region', { name: 'Journal du contrôle slow', exact: true });
  await expect(slowPanel).toBeVisible();
  await expect(slowPanel.getByText('Lecture du journal…')).toBeHidden();
  const heightBefore = (await slowPanel.boundingBox())!.height;
  await page.clock.runFor(299);
  await expect(slowPanel.getByText('Lecture du journal…')).toBeHidden();
  await page.clock.runFor(2);
  await expect(slowPanel.getByText('Lecture du journal…')).toBeVisible();
  await expect(slowPanel.locator('[data-part=turning]')).toBeVisible();
  const heightAfter = (await slowPanel.boundingBox())!.height;
  expect(Math.abs(heightAfter - heightBefore)).toBeLessThanOrEqual(0.5);
  await page.clock.resume();
  release!();
  await expect(slowPanel).toContainText('FAIL src/auth.test.ts');

  await checks.getByRole('button', { name: /^external\s+Échec$/ }).click();
  const extPanel = checks.getByRole('region', { name: 'Journal du contrôle external', exact: true });
  await expect(extPanel).toContainText('Ce contrôle ne vient pas de GitHub Actions');
  await expect(extPanel.getByRole('button', { name: 'Copier', exact: true })).toHaveCount(0);
  await extPanel.getByRole('link', { name: 'Ouvrir sur ci.example.test' }).click();
  expect(browser.opened).toEqual(['https://ci.example.test/runs/9']);

  await checks.getByRole('button', { name: /^external-nolink\s+Échec$/ }).click();
  const extNoLink = checks.getByRole('region', { name: 'Journal du contrôle external-nolink', exact: true });
  await expect(extNoLink).toContainText('Ce contrôle ne vient pas de GitHub Actions');
  await expect(extNoLink.getByRole('link')).toHaveCount(0);

  await checks.getByRole('button', { name: /^empty\s+Échec$/ }).click();
  const emptyPanel = checks.getByRole('region', { name: 'Journal du contrôle empty', exact: true });
  await expect(emptyPanel).toContainText('Étape en échec : Upload artifacts');
  await expect(emptyPanel).toContainText('Aucune ligne de journal n’a été conservée');
  await expect(emptyPanel.getByRole('button', { name: 'Copier', exact: true })).toHaveCount(0);
  await expect(emptyPanel.getByRole('link', { name: 'Ouvrir sur GitHub' })).toBeVisible();

  mode = 'unavailable';
  const flakyBtn = checks.getByRole('button', { name: /^flaky\s+Échec$/ });
  await flakyBtn.click();
  const flakyPanel = checks.getByRole('region', { name: 'Journal du contrôle flaky', exact: true });
  await expect(flakyPanel).toContainText('Journal indisponible');
  await flakyPanel.getByRole('button', { name: 'Réessayer' }).click();
  await expect(flakyBtn).toBeFocused();
  await expect(flakyPanel).toContainText('recovered line');

  const detailsBefore = setup.calls.filter((q) => q.check === undefined && q.files === undefined).length;
  await checks.getByRole('button', { name: /^moved\s+Échec$/ }).click();
  const movedPanel = checks.getByRole('region', { name: 'Journal du contrôle moved', exact: true });
  await expect(movedPanel).toContainText('La version a changé sur GitHub');
  await movedPanel.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect.poll(() => setup.calls.filter((q) => q.check === undefined && q.files === undefined).length).toBeGreaterThan(detailsBefore);

  await checks.getByRole('button', { name: /^denied\s+Échec$/ }).click();
  const deniedPanel = checks.getByRole('region', { name: 'Journal du contrôle denied', exact: true });
  await expect(deniedPanel).toContainText('Pas de journal à lire ici pour ce contrôle.');
  await expect(deniedPanel.getByRole('button')).toHaveCount(0);
});

test('Same-named checks distinguish own address on PR sheet and warn on order sheet', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'build', status: 'FAILURE', url: 'https://ci.example.com/build/1' },
      { name: 'build', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' },
      { name: 'build', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/76/job/80' },
    ],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({ name: q.check, step: 'Step of job 88', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' }),
    }),
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  const rows = checks.locator('[data-part=check-log-row]');

  for (let i = 0; i < 3; i++) {
    await rows.nth(i).locator('[data-part=check-log-trigger]').click();
    await expect(rows.nth(i).locator('[data-part=check-log-code]')).toBeVisible();
  }

  await expect(rows.nth(0)).toContainText('Ce journal est celui d’un autre contrôle du même nom.');
  await rows.nth(0).getByRole('link', { name: 'Ouvrir sur ci.example.com' }).click();

  await expect(rows.nth(1)).not.toContainText('autre contrôle du même nom');
  await rows.nth(1).getByRole('link', { name: 'Ouvrir sur GitHub' }).click();

  await expect(rows.nth(2)).toContainText('Ce journal est celui d’un autre contrôle du même nom.');
  await rows.nth(2).getByRole('link', { name: 'Ouvrir sur GitHub' }).click();

  expect(browser.opened).toEqual([
    'https://ci.example.com/build/1',
    'https://github.com/atelier/portail/actions/runs/77/job/88',
    'https://github.com/atelier/portail/actions/runs/76/job/80',
  ]);
});

test('Order sheet warns when two checks share one name', { tag: '@flow' }, async ({ page }) => {
  const dupOrder = ready({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [...passed('build')],
      optional: { failed: ['visual', 'visual'], more: 0, running: false, whole: true },
    },
  });
  await read(page, dupOrder, {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) {
          return {
            version: 1,
            state: 'ok',
            at: new Date().toISOString(),
            head: q.personal.head,
            base: baseSha,
            log: sampleLog({ name: q.personal.check }),
          } as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });
  const checks = part(page, 'Contrôles');
  await checks.locator('[data-part=check-log-trigger]').first().click();
  await expect(checks.locator('[data-part=check-log-panel]').first()).toContainText('Plusieurs contrôles portent ce nom');
});

test('Every state including loading and Fleet cut off keeps the row link and compact address copy', { tag: '@flow' }, async ({ page }) => {
  let state: 'unavailable' | 'changed' | 'refused' = 'unavailable';
  let releaseLoading: (() => void) | undefined;
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'c0', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/80' },
      { name: 'c1', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/81' },
      { name: 'c2', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/82' },
      { name: 'c3', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/83' },
      { name: 'c4', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/84' },
    ],
    onCheck: (q) => {
      if (q.check === 'c0') {
        return new Promise((resolve) => {
          releaseLoading = () => resolve({ version: 1, state: 'unavailable' });
        });
      }
      return { version: 1, state };
    },
  });
  const rig = await setup.start;
  const browser = await links(page);
  await page.evaluate(() => {
    const w = window as unknown as { __copied?: string[] };
    w.__copied = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: (text: string) => Promise.resolve(w.__copied!.push(text)) },
    });
  });

  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');

  const loadingRow = checks.locator('[data-part=check-log-row]').nth(0);
  await loadingRow.locator('[data-part=check-log-trigger]').click();
  await expect(loadingRow.locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', 'loading');
  await loadingRow.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  await loadingRow.getByRole('button', { name: 'Copier le lien de c0' }).click();
  releaseLoading!();

  for (const [i, next, expectedUrl] of [
    [1, 'unavailable', 'https://github.com/atelier/portail/actions/runs/77/job/81'],
    [2, 'changed', 'https://github.com/atelier/portail/actions/runs/77/job/82'],
    [3, 'refused', 'https://github.com/atelier/portail/actions/runs/77/job/83'],
  ] as const) {
    state = next;
    const row = checks.locator('[data-part=check-log-row]').nth(i);
    await row.locator('[data-part=check-log-trigger]').click();
    await expect(row.locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', next);
    await row.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
    await row.getByRole('button', { name: `Copier le lien de c${i}` }).click();
    expect(browser.opened.at(-1)).toBe(expectedUrl);
  }

  rig.options.failure = 'offline';
  await poll(page);
  const offlineRow = checks.locator('[data-part=check-log-row]').nth(4);
  await offlineRow.locator('[data-part=check-log-trigger]').click();
  await expect(offlineRow.locator('[data-part=check-log-panel]')).toContainText('Fleet ne répond plus');
  await offlineRow.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  await offlineRow.getByRole('button', { name: 'Copier le lien de c4' }).click();

  expect(browser.opened).toEqual([
    'https://github.com/atelier/portail/actions/runs/77/job/80',
    'https://github.com/atelier/portail/actions/runs/77/job/81',
    'https://github.com/atelier/portail/actions/runs/77/job/82',
    'https://github.com/atelier/portail/actions/runs/77/job/83',
    'https://github.com/atelier/portail/actions/runs/77/job/84',
  ]);
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual(browser.opened);
});

test('Open log stays open and keeps focus on PR sheet when another check fails above it or base moves', { tag: '@flow' }, async ({ page }) => {
  const items = [
    { name: 'a11y', status: 'IN_PROGRESS', url: null as string | null },
    { name: 'tests', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' },
  ];
  let currentBase = baseSha;
  let mark: string | undefined;
  const setup = withPersonalChecks(page, {
    items,
    base: () => currentBase,
    updatedAt: () => mark,
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: currentBase,
      log: sampleLog({ name: q.check }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  await checks.getByRole('button', { name: /^tests/ }).click();
  const pre = checks.locator('[data-part=check-log-code]');
  await expect(pre).toBeVisible();
  await pre.focus();

  items[0].status = 'FAILURE';
  mark = new Date(Date.now() + 1000).toISOString();
  await poll(page);
  await expect(checks.getByRole('button', { name: /^a11y/ })).toBeVisible();
  await expect(checks.locator('[data-part=check-log-panel]')).toHaveCount(1);
  await expect(pre).toBeFocused();
  expect(setup.checkCalls()).toHaveLength(1);

  currentBase = 'd'.repeat(40);
  await detail.getByRole('button', { name: 'Actualiser le détail' }).click();
  await poll(page);
  await expect(checks.locator('[data-part=check-log-panel]')).toHaveCount(1);
  expect(setup.checkCalls()).toHaveLength(1);
  expect(setup.checkCalls()[0].base).toBeUndefined();
});

test('Open optional log on order sheet stays open and keeps focus when another optional check fails above it', { tag: '@flow' }, async ({ page }) => {
  const calls: PersonalQuery[] = [];
  const mk = (failed: string[]) =>
    ready({
      pr: {
        number: 241,
        url: 'https://github.com/atelier/portail/pull/241',
        weakened: [],
        head: headA,
        checks: [...passed('build')],
        optional: { failed, more: 0, running: true, whole: true },
      },
    });
  const rig = await read(page, mk(['visual']), {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) {
          calls.push(q.personal);
          return {
            version: 1,
            state: 'ok',
            at: new Date().toISOString(),
            head: q.personal.head,
            base: baseSha,
            log: sampleLog({ name: q.personal.check }),
          } as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });
  const checks = part(page, 'Contrôles');
  await checks.getByRole('button', { name: /visual/ }).click();
  const pre = checks.locator('[data-part=check-log-code]');
  await expect(pre).toBeVisible();
  await pre.focus();

  const next = mk(['a11y', 'visual']);
  rig.chat.factory.orders = [{ ...next, movedAt: (next.movedAt ?? 0) + 1000 }];
  await poll(page);
  await expect(checks.getByRole('button', { name: /a11y/ })).toBeVisible();
  await expect(checks.locator('[data-part=check-log-panel]')).toHaveCount(1);
  await expect(pre).toBeFocused();
  expect(calls).toHaveLength(1);
});

test('Rerunning a failed check on the same commit drops the stale log and reads the new run', { tag: '@flow' }, async ({ page }) => {
  const items = [{ name: 'tests', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' }];
  let job = 88;
  const setup = withPersonalChecks(page, {
    items,
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        url: `https://github.com/atelier/portail/actions/runs/77/job/${job}`,
        lines: [`failure of job ${job}`],
      }),
    }),
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const trigger = detail.locator('[data-part=check-log-trigger]').first();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toContainText('failure of job 88');

  job = 99;
  items[0].url = 'https://github.com/atelier/portail/actions/runs/77/job/99';
  const before = setup.calls.length;
  await detail.getByRole('button', { name: 'Actualiser le détail' }).click();
  await expect.poll(() => setup.calls.length).toBeGreaterThan(before);
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  expect(setup.checkCalls()).toHaveLength(1);

  await trigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toContainText('failure of job 99');
  await detail.locator('[data-part=check-log-panel]').getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened).toEqual(['https://github.com/atelier/portail/actions/runs/77/job/99']);
  expect(setup.checkCalls()).toHaveLength(2);
});

test('Asks daemon with raw check name containing bidi marks while displaying the clean name', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'te\u200Ests', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/80' },
      { name: 'tests', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/88' },
    ],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        url: q.check === 'te\u200Ests'
          ? 'https://github.com/atelier/portail/actions/runs/77/job/80'
          : 'https://github.com/atelier/portail/actions/runs/77/job/88',
        lines: [`log for ${q.check === 'te\u200Ests' ? 'raw-bidi' : 'plain'}`],
      }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const firstTrigger = detail.locator('[data-part=check-log-trigger]').first();
  await expect(firstTrigger).toContainText('tests');
  expect(await firstTrigger.innerText()).not.toContain('\u200E');
  await firstTrigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toContainText('log for raw-bidi');
  expect(setup.checkCalls().map((q) => q.check)).toEqual(['te\u200Ests']);
});

test('Escape on the trigger button closes the open log first, then closes the PR sheet', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page);
  await setup.start;
  const detail = await openPersonalSheet(page);
  const trigger = detail.locator('[data-part=check-log-trigger]').first();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toBeVisible();
  await expect(trigger).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(detail).toBeVisible();
  await expect(detail.locator('[data-part=check-log-panel]')).toHaveCount(0);
  await expect(trigger).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(detail).toBeHidden();
});

test('Escape on the trigger button closes the open log first, then closes the order sheet', { tag: '@flow' }, async ({ page }) => {
  const orderFail = ready({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [...passed('build'), { name: 'tests', state: 'failed' }],
    },
  });
  await read(page, orderFail, {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) {
          return {
            version: 1,
            state: 'ok',
            at: new Date().toISOString(),
            head: q.personal.head,
            base: baseSha,
            log: sampleLog({ name: q.personal.check }),
          } as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });
  const trigger = part(page, 'Contrôles').locator('[data-part=check-log-trigger]').first();
  await trigger.click();
  await expect(part(page, 'Contrôles').locator('[data-part=check-log-code]')).toBeVisible();
  await expect(trigger).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeVisible();
  await expect(part(page, 'Contrôles').locator('[data-part=check-log-panel]')).toHaveCount(0);
  await expect(trigger).toBeFocused();

  await page.keyboard.press('Escape');
  await expect(sheet(page)).toBeHidden();
});

test('Long log opens scrolled to its last lines', { tag: '@flow' }, async ({ page }) => {
  const lines = [...Array.from({ length: 119 }, (_, i) => `noise line ${i}`), '##[error]the cause'];
  const setup = withPersonalChecks(page, {
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({ name: q.check, truncated: true, lines }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  await detail.locator('[data-part=check-log-trigger]').first().click();
  const pre = detail.locator('[data-part=check-log-code]');
  await expect(pre).toBeVisible();

  const scroll = await pre.evaluate((el) => ({
    top: el.scrollTop,
    seen: el.clientHeight,
    all: el.scrollHeight,
  }));
  expect(scroll.all).toBeGreaterThan(scroll.seen);
  expect(scroll.top).toBeGreaterThan(0);
  expect(scroll.top + scroll.seen).toBeGreaterThanOrEqual(scroll.all - 2);
});

test('Refused copy of a multiline log preserves line breaks in the fallback', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({ name: q.check, lines: ['first line', 'second line', '##[error]the cause'] }),
    }),
  });
  await setup.start;
  await page.evaluate(() =>
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: () => Promise.reject(new Error('denied')) },
    }),
  );
  const detail = await openPersonalSheet(page);
  await detail.locator('[data-part=check-log-trigger]').first().click();
  const panel = detail.locator('[data-part=check-log-panel]');
  await panel.getByRole('button', { name: 'Copier', exact: true }).click();
  await expect(panel).toContainText('Copie impossible');
  const fallback = await detail.locator('.check-log-acts code').evaluate((code) => {
    const sel = window.getSelection()!;
    sel.selectAllChildren(code);
    return { text: sel.toString(), ws: getComputedStyle(code).whiteSpace };
  });
  expect(fallback.ws).toBe('pre-wrap');
  expect(fallback.text).toContain('first line\nsecond line\n##[error]the cause');
});

test('N1 & N4 · Lone check rerun uses new log link without mismatch; passed namesake does not count', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'alone', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/70' },
      { name: 'build', status: 'SUCCESS', url: 'https://github.com/atelier/portail/actions/runs/77/job/60' },
      { name: 'build', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/80' },
    ],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        url: q.check === 'alone'
          ? 'https://github.com/atelier/portail/actions/runs/77/job/99'
          : 'https://github.com/atelier/portail/actions/runs/77/job/95',
      }),
    }),
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const rows = detail.locator('[data-step=checking] [data-part=check-log-row]');

  for (let i = 0; i < 2; i++) {
    await rows.nth(i).locator('[data-part=check-log-trigger]').click();
    await expect(rows.nth(i).locator('[data-part=check-log-code]')).toBeVisible();
    await expect(rows.nth(i)).not.toContainText('autre contrôle du même nom');
    await rows.nth(i).getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  }
  expect(browser.opened).toEqual([
    'https://github.com/atelier/portail/actions/runs/77/job/99',
    'https://github.com/atelier/portail/actions/runs/77/job/95',
  ]);
});

test('N1 · Partial check list still warns and keeps row link when addresses differ', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    partial: true,
    items: [{ name: 'alone', status: 'FAILURE', url: 'https://github.com/atelier/portail/actions/runs/77/job/70' }],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({ name: q.check, url: 'https://github.com/atelier/portail/actions/runs/77/job/99' }),
    }),
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const row = detail.locator('[data-step=checking] [data-part=check-log-row]').first();
  await row.locator('[data-part=check-log-trigger]').click();
  await expect(row).toContainText('Ce journal est celui d’un autre contrôle du même nom.');
  await row.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened).toEqual(['https://github.com/atelier/portail/actions/runs/77/job/70']);
});

test('N2 · Reopening after changed or refused rereads once on PR and order sheets, ready does not', { tag: '@flow' }, async ({ page }) => {
  let prMode: 'changed' | 'refused' | 'ok' = 'changed';
  const setup = withPersonalChecks(page, {
    onCheck: (q) =>
      prMode === 'ok'
        ? { version: 1, state: 'ok', at: new Date().toISOString(), head: q.head, base: baseSha, log: sampleLog({ name: q.check, lines: ['fresh pr log'] }) }
        : { version: 1, state: prMode },
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const trigger = detail.locator('[data-part=check-log-trigger]').first();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', 'changed');
  expect(setup.checkCalls()).toHaveLength(1);

  prMode = 'refused';
  await trigger.click();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', 'refused');
  expect(setup.checkCalls()).toHaveLength(2);

  prMode = 'ok';
  await trigger.click();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toContainText('fresh pr log');
  expect(setup.checkCalls()).toHaveLength(3);

  await trigger.click();
  await trigger.click();
  await expect(detail.locator('[data-part=check-log-code]')).toContainText('fresh pr log');
  expect(setup.checkCalls()).toHaveLength(3);
});

test('N2 & N3 & N4 · Order sheet rereads after refused, links to PR checks in dead-end states, and ignores passed namesakes', { tag: '@flow' }, async ({ page }) => {
  let mode: 'loading' | 'unavailable' | 'changed' | 'refused' | 'ok' = 'refused';
  let releaseLoading: (() => void) | undefined;
  const calls: PersonalQuery[] = [];
  const orderChecks = ready({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [
        { name: 'build', state: 'passed' },
        { name: 'build', state: 'failed' },
        { name: 'c1', state: 'failed' },
        { name: 'c2', state: 'failed' },
        { name: 'c3', state: 'failed' },
        { name: 'c4', state: 'failed' },
      ],
    },
  });
  await read(page, orderChecks, {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) {
          calls.push(q.personal);
          if (q.personal.check === 'c1' && mode === 'loading') {
            return new Promise((resolve) => {
              releaseLoading = () => resolve({ version: 1, state: 'unavailable' });
            }) as ReturnType<typeof prev>;
          }
          if (mode !== 'ok') return { version: 1, state: mode } as ReturnType<typeof prev>;
          return {
            version: 1,
            state: 'ok',
            at: new Date().toISOString(),
            head: q.personal.head,
            base: baseSha,
            log: sampleLog({ name: q.personal.check, lines: ['order recovered'] }),
          } as ReturnType<typeof prev>;
        }
        return prev(q);
      };
    },
  });
  const browser = await links(page);
  const checks = part(page, 'Contrôles');
  const rows = checks.locator('[data-part=check-log-row]');
  const prChecksUrl = 'https://github.com/atelier/portail/pull/241/checks';

  const buildRow = rows.nth(0);
  await buildRow.locator('[data-part=check-log-trigger]').click();
  await expect(buildRow.locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', 'refused');
  await buildRow.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened.at(-1)).toBe(prChecksUrl);

  mode = 'ok';
  await buildRow.locator('[data-part=check-log-trigger]').click();
  await buildRow.locator('[data-part=check-log-trigger]').click();
  await expect(buildRow.locator('[data-part=check-log-code]')).toContainText('order recovered');
  await expect(buildRow).not.toContainText('Plusieurs contrôles portent ce nom');
  await expect(buildRow).not.toContainText('autre contrôle du même nom');
  await buildRow.getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened.at(-1)).toBe('https://github.com/atelier/portail/actions/runs/77/job/88');
  expect(calls).toHaveLength(2);

  mode = 'loading';
  await rows.nth(1).locator('[data-part=check-log-trigger]').click();
  await expect(rows.nth(1).locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', 'loading');
  await rows.nth(1).getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
  expect(browser.opened.at(-1)).toBe(prChecksUrl);
  releaseLoading!();

  for (const [idx, st] of [
    [2, 'unavailable'],
    [3, 'changed'],
  ] as const) {
    mode = st;
    await rows.nth(idx).locator('[data-part=check-log-trigger]').click();
    await expect(rows.nth(idx).locator('[data-part=check-log-panel]')).toHaveAttribute('data-state', st);
    await rows.nth(idx).getByRole('link', { name: 'Ouvrir sur GitHub' }).click();
    expect(browser.opened.at(-1)).toBe(prChecksUrl);
  }
});

test('N5 · Shared-name no-actions rows show no mismatch sentence and link to their own address', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, {
    items: [
      { name: 'ext', status: 'FAILURE', url: 'https://ci.example.com/1' },
      { name: 'ext', status: 'FAILURE', url: 'https://ci.example.com/2' },
    ],
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: { name: q.check, status: 'FAILURE', url: 'https://ci.example.com/2', actions: false, step: null, failedSteps: [], lines: [], truncated: false },
    }),
  });
  await setup.start;
  const browser = await links(page);
  const detail = await openPersonalSheet(page);
  const rows = detail.locator('[data-step=checking] [data-part=check-log-row]');

  for (let i = 0; i < 2; i++) {
    await rows.nth(i).locator('[data-part=check-log-trigger]').click();
    await expect(rows.nth(i)).toContainText('Ce contrôle ne vient pas de GitHub Actions');
    await expect(rows.nth(i)).not.toContainText('autre contrôle du même nom');
    await expect(rows.nth(i)).not.toContainText('Plusieurs contrôles portent ce nom');
    await rows.nth(i).getByRole('link', { name: 'Ouvrir sur ci.example.com' }).click();
  }
  expect(browser.opened).toEqual(['https://ci.example.com/1', 'https://ci.example.com/2']);
});

test('N6 · Cut during reading reports offline sentence once Fleet returns', { tag: '@flow' }, async ({ page }) => {
  let drop: (() => void) | undefined;
  const setup = withPersonalChecks(page, {
    onCheck: () =>
      new Promise((_, reject) => {
        drop = () => reject('offline');
      }),
  });
  const rig = await setup.start;
  const detail = await openPersonalSheet(page);
  await detail.locator('[data-part=check-log-trigger]').first().click();
  const panel = detail.locator('[data-part=check-log-panel]');
  await expect(panel).toHaveAttribute('data-state', 'loading');

  rig.options.failure = 'offline';
  await poll(page);
  drop!();
  await expect(panel).toContainText('Fleet ne répond plus : impossible de lire le journal.');

  rig.options.failure = '';
  await poll(page);
  await expect(panel).toContainText('Le journal n’a pas pu être lu pendant la coupure.');
  await expect(panel.getByRole('button', { name: 'Réessayer' })).toBeEnabled();
});

test('Version changed on an order sheet offers the newer version that already arrived', { tag: '@flow' }, async ({ page }) => {
  const v1 = checking({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [...passed('build'), { name: 'tests', state: 'failed' }],
    },
  });
  const rig = await read(page, v1, {
    adjust(board) {
      board.desktop.checkLog = true;
    },
    prepare(chat) {
      const prev = chat.handle;
      chat.handle = (q) => {
        if (q.personal?.check !== undefined) return { version: 1, state: 'changed' } as ReturnType<typeof prev>;
        return prev(q);
      };
    },
  });
  rig.chat.factory.orders = [second(v1)];
  await poll(page);
  await expect(sheet(page).getByRole('button', { name: 'Version 2 est là' })).toBeVisible();

  const checks = part(page, 'Contrôles');
  await checks.getByRole('button', { name: /tests/ }).click();
  const panel = checks.locator('[data-part=check-log-panel]');
  await expect(panel).toContainText('La version a changé sur GitHub');
  await panel.getByRole('button', { name: 'Lire la version 2' }).click();
  await expect(sheet(page)).toContainText('Version 2');
  await expect(checks.locator('[data-part=check-log-panel]')).toHaveCount(0);
});

test('Older daemon without desktop.checkLog keeps exact current rows on a PR sheet', { tag: '@flow' }, async ({ page }) => {
  const setup = withPersonalChecks(page, { checkLog: false });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  await expect(checks.locator('[data-part=check-log-trigger]')).toHaveCount(0);
  await expect(checks.getByRole('link', { name: /Ouvrir le contrôle tests/ })).toBeVisible();
  expect(setup.checkCalls()).toHaveLength(0);
});

test('Older daemon without desktop.checkLog keeps exact current rows on an order sheet', { tag: '@flow' }, async ({ page }) => {
  const orderFail = ready({
    pr: {
      number: 241,
      url: 'https://github.com/atelier/portail/pull/241',
      weakened: [],
      head: headA,
      checks: [{ name: 'tests', state: 'failed' }],
      optional: { failed: ['visual'], more: 0, running: false, whole: true },
    },
  });
  await read(page, orderFail, {
    adjust(board) {
      board.desktop.checkLog = false;
    },
  });
  const orderChecks = part(page, 'Contrôles');
  await expect(orderChecks).toContainText('tests');
  await expect(orderChecks).toContainText('visual');
  await expect(orderChecks.locator('[data-part=check-log-trigger]')).toHaveCount(0);
});

test('Untrusted log text stays plain text nodes only and long lines scroll inside their box without widening the page at 1440 px', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const longLine = 'ERROR_TOKEN ' + 'x'.repeat(320) + ' END_TOKEN';
  const setup = withPersonalChecks(page, {
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({
        name: q.check,
        lines: [
          '<img src=x onerror="window.__xss=1"><script>window.__xss=2</script>',
          'See https://evil.example.test/phish and [click](https://evil.example.test)',
          'bidi \u202E reversed',
          longLine,
        ],
      }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  await checks.getByRole('button', { name: /tests/ }).click();

  const pre = checks.locator('[data-part=check-log-code]');
  await expect(pre).toBeVisible();
  const inspection = await pre.evaluate((el) => {
    const code = el.querySelector('code')!;
    return {
      childCount: code.childNodes.length,
      firstNodeType: code.firstChild?.nodeType,
      text: code.textContent,
      elementsInside: code.querySelectorAll('*').length,
      xss: (window as unknown as { __xss?: number }).__xss ?? null,
      preOverflowX: el.scrollWidth > el.clientWidth,
      docOverflowX: document.documentElement.scrollWidth > document.documentElement.clientWidth,
    };
  });
  expect(inspection.childCount).toBe(1);
  expect(inspection.firstNodeType).toBe(3);
  expect(inspection.elementsInside).toBe(0);
  expect(inspection.xss).toBeNull();
  expect(inspection.text).toContain('<img src=x');
  expect(inspection.text).toContain('https://evil.example.test/phish');
  expect(inspection.text).toContain('[U+202E]');
  expect(inspection.preOverflowX).toBe(true);
  expect(inspection.docOverflowX).toBe(false);
  expect(await detail.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});

test('Keyboard navigation keeps focus on the row button, lets arrows scroll the log, selects text, and respects reduced motion', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const longLine = 'START ' + 'segment-'.repeat(45) + 'FINISH';
  const setup = withPersonalChecks(page, {
    onCheck: (q) => ({
      version: 1,
      state: 'ok',
      at: new Date().toISOString(),
      head: q.head,
      base: baseSha,
      log: sampleLog({ name: q.check, lines: [longLine, 'second line'] }),
    }),
  });
  await setup.start;
  const detail = await openPersonalSheet(page);
  const checks = detail.locator('[data-step=checking]');
  const trigger = checks.getByRole('button', { name: /^tests/ });

  await trigger.focus();
  await expect(trigger).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(trigger).toHaveAttribute('aria-expanded', 'true');
  const pre = checks.locator('[data-part=check-log-code]');
  await expect(pre).toBeVisible();
  await expect(trigger).toBeFocused();
  const reducedTransition = await trigger.locator('.check-log-chevron').evaluate((el) => getComputedStyle(el).transitionDuration);
  expect(reducedTransition).toBe('0s');

  await page.keyboard.press('Tab');
  await expect(pre).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect.poll(() => pre.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
  await expect(detail).toBeVisible();

  const selected = await pre.evaluate((el) => {
    const code = el.querySelector('code')!;
    const range = document.createRange();
    range.selectNodeContents(code);
    const sel = window.getSelection()!;
    sel.removeAllRanges();
    sel.addRange(range);
    return sel.toString();
  });
  expect(selected).toContain('FINISH');
  expect(selected).toContain('second line');

  await page.keyboard.press('Escape');
  await expect(trigger).toHaveAttribute('aria-expanded', 'false');
  await expect(trigger).toBeFocused();
  await expect(detail).toBeVisible();

  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const normalTransition = await trigger.locator('.check-log-chevron').evaluate((el) => getComputedStyle(el).transitionDuration);
  expect(normalTransition).toBe('0.18s');
});

test.describe('Phone at 390 px', () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  test('Long log scrolls under a finger without widening the phone page and bar swipe still turns pages', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const longLine = 'ERR ' + 'long-stack-frame-'.repeat(28) + 'END';
    const orderFail = ready({
      pr: {
        number: 241,
        url: 'https://github.com/atelier/portail/pull/241',
        weakened: [],
        head: headA,
        checks: [...passed('build'), { name: 'tests', state: 'failed' }],
        optional: { failed: ['visual'], more: 0, running: false, whole: true },
      },
    });
    await read(page, orderFail, {
      adjust(board) {
        board.desktop.checkLog = true;
      },
      prepare(chat) {
        const prev = chat.handle;
        chat.handle = (q) => {
          if (q.personal?.check !== undefined) {
            return {
              version: 1,
              state: 'ok',
              at: new Date().toISOString(),
              head: q.personal.head,
              base: baseSha,
              log: sampleLog({ name: q.personal.check, lines: [longLine, 'at test.ts:42'], truncated: true }),
            } as ReturnType<typeof prev>;
          }
          return prev(q);
        };
      },
    });

    const checks = part(page, 'Contrôles');
    const trigger = checks.getByRole('button', { name: /^tests/ });
    await trigger.scrollIntoViewIfNeeded();
    await trigger.tap();
    const pre = checks.locator('[data-part=check-log-code]');
    await expect(pre).toBeVisible();
    await expect(checks).toContainText('Extrait coupé');

    expect(await unfit(page)).toEqual([]);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
    expect(await pre.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);

    const box = (await pre.boundingBox())!;
    const hand = await finger(page);
    await hand.down({ x: box.x + box.width - 24, y: box.y + box.height / 2 });
    await hand.by(0, 8, -160);
    await hand.up();
    await expect.poll(() => pre.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);

    const bar = page.locator('[data-part=thumb]');
    const barBox = (await bar.boundingBox())!;
    await hand.down({ x: barBox.x + 60, y: barBox.y + barBox.height / 2 });
    await hand.by(0, 8, 220);
    await hand.up();
    await expect(page.locator('[data-part=thumb] [aria-current=page]')).toContainText('Aujourd’hui');
  });
});

for (const scheme of ['light', 'dark'] as const) {
  test(`Both themes hold layout and readability across 1440, 1024, 390 and 844x390 (${scheme})`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const dir = process.env.CHECK_LOG_PICTURES;
    const orderFail = ready({
      pr: {
        number: 241,
        url: 'https://github.com/atelier/portail/pull/241',
        weakened: [],
        head: headA,
        checks: [...passed('build', 'types'), { name: 'tests', state: 'failed' }],
        optional: { failed: ['visual'], more: 0, running: false, whole: true },
      },
    });
    await read(page, orderFail, {
      adjust(board) {
        board.desktop.checkLog = true;
      },
      prepare(chat) {
        const prev = chat.handle;
        chat.handle = (q) => {
          if (q.personal?.check === 'tests') {
            return {
              version: 1,
              state: 'ok',
              at: new Date().toISOString(),
              head: q.personal.head,
              base: baseSha,
              log: sampleLog({
                name: 'tests',
                step: 'Run unit tests',
                truncated: true,
                lines: [
                  'FAIL src/auth/afterLogin.test.ts > preserves fragment after login',
                  'AssertionError: expected "/app" to equal "/app#section-42" (redirected without keeping hash fragment from original request URL)',
                  '  at src/auth/afterLogin.test.ts:42:17',
                  '##[error]Process completed with exit code 1.',
                ],
              }),
            } as ReturnType<typeof prev>;
          }
          if (q.personal?.check === 'visual') {
            return {
              version: 1,
              state: 'ok',
              at: new Date().toISOString(),
              head: q.personal.head,
              base: baseSha,
              log: {
                name: 'visual',
                status: 'FAILURE',
                url: 'https://ci.example.test/runs/9',
                actions: false,
                step: null,
                failedSteps: [],
                lines: [],
                truncated: false,
              },
            } as ReturnType<typeof prev>;
          }
          return prev(q);
        };
      },
    });

    const checks = part(page, 'Contrôles');
    await checks.getByRole('button', { name: /^tests/ }).click();
    await checks.getByRole('button', { name: /^visual/ }).click();
    await expect(checks).toContainText('Étape en échec : Run unit tests');
    await expect(checks).toContainText('Ce contrôle ne vient pas de GitHub Actions');

    for (const [label, width, height] of [
      ['1440', 1440, 900],
      ['1024', 1024, 768],
      ['390', 390, 844],
      ['844x390', 844, 390],
    ] as const) {
      await page.setViewportSize({ width, height });
      await step(page, 'Contrôles').click();
      await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
      await expect.poll(() => sheet(page).evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      if (dir) await page.screenshot({ path: `${dir}/order-${scheme}-${label}.png` });
    }
  });

  test(`Personal PR sheet holds layout in ${scheme} theme at 1440 and 390 px`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const dir = process.env.CHECK_LOG_PICTURES;
    const setup = withPersonalChecks(page, {
      onCheck: (q) => ({
        version: 1,
        state: 'ok',
        at: new Date().toISOString(),
        head: q.head,
        base: baseSha,
        log: sampleLog({ name: q.check, truncated: true }),
      }),
    });
    await setup.start;
    const detail = await openPersonalSheet(page);
    const checks = detail.locator('[data-step=checking]');
    await checks.getByRole('button', { name: /^tests/ }).click();
    await expect(checks).toContainText('Étape en échec : Run unit tests');

    for (const [label, width, height] of [
      ['1440', 1440, 900],
      ['390', 390, 844],
    ] as const) {
      await page.setViewportSize({ width, height });
      await detail.getByRole('navigation', { name: 'Dans ce travail' }).getByRole('button', { name: /Contrôles/ }).click();
      await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
      await expect.poll(() => detail.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      if (dir) await page.screenshot({ path: `${dir}/personal-${scheme}-${label}.png` });
    }
  });
}
