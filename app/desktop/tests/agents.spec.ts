import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { afterWorkspaceResize, headline, journal, open, request, seedMessages, source, tool, unmarked } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
const palette = (page: Page) => page.getByRole('dialog', { name: 'Rechercher' });
const searchBox = (page: Page) => page.getByRole('searchbox', { name: 'Rechercher une destination' });
/** The list of agents, in the third column. */
const overview = (page: Page) => page.getByRole('complementary', { name: 'Agents' });
/** The page of an agent. Each one is called Iris: its project says which. */
const pane = (page: Page) => page.getByRole('complementary', { name: /Iris/ });
const title = (page: Page) => pane(page).getByRole('heading', { level: 2 });

/** What the page of an agent keeps behind a click with columns. */
async function details(page: Page) {
  await pane(page).getByRole('button', { name: 'Détails' }).click();
  return page.getByRole('dialog', { name: 'État et liens' });
}

/** Opens an agent from the whole list, then its discussion: with columns, opening is reading. */
async function discuss(page: Page, name: RegExp) {
  await tool(page, 'Tous les sujets');
  await page.getByRole('dialog', { name: 'Activités observées' }).getByRole('button', { name }).click();
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Enter');
}

function sevenAgentsBoard(b: Reading, variant: 'same' | 'wait' | 'global' | 'declared' = 'same') {
  for (const k of Object.keys(b.needsYou) as (keyof Reading['needsYou'])[]) {
    b.needsYou[k] = { items: [], more: 0 };
  }
  const d = b.desktop;
  const baseMission = d.missions[0];
  const baseMember = baseMission.members[0];
  d.others = [];
  d.agents = ['Maud', 'Oscar', 'Atlas', 'Nora', 'Basile'].map((name, i) => ({
    name,
    project: 'Projet ' + (i + 1),
    state: 'running',
    fact: 'ran 1m ago · running',
  }));
  d.missions = ['App', 'Docs'].map((label, i) => {
    const project = variant === 'same' ? 'Portail' : label;
    const waiting = (variant === 'wait' || variant === 'declared') && i === 1;
    const blocked = variant === 'wait' && i === 1;
    const n = 81 + i;
    return {
      ...baseMission,
      id: 'thread:t' + i,
      name: 'Suivi ' + label,
      decisions: [],
      success: {
        source: 'ci' as const,
        reference: 'family-ci-' + i,
        revision: 'fffffff000000' + i,
        label: 'Succès famille',
        completed: now - 30000,
        observed: now - 20000,
      },
      members: [
        {
          ...baseMember,
          id: 't' + i,
          slug: 'suivi-' + label.toLowerCase(),
          project,
          session: 's' + i,
          generation: String(i + 1).repeat(64),
          stage: blocked ? 'needs' : 'progress',
          state: blocked ? 'blocked' : 'working',
          pane: { agent: 'Iris', state: blocked ? 'blocked' : 'working', harness: 'Codex' },
          fact: blocked ? 'le chief décide' : 'Working',
          base: blocked ? 'le chief décide' : 'Working',
          note: null,
          work: {
            phase: waiting ? ('waiting' as const) : ('tests' as const),
            nextStep: waiting ? 'Attendre la validation' : 'Contrôler ' + label,
            observed: now - 120000 * (i + 1),
            dependencies: waiting
              ? [
                  {
                    kind: 'external' as const,
                    target: 'Équipe Docs',
                    reason: 'Validation des traductions',
                    since: now - 240000,
                    failed: false,
                  },
                ]
              : [],
            correction: null,
          },
          success:
            i === 0
              ? {
                  source: 'check' as const,
                  reference: 'unit-app',
                  revision: 'abc1234deadbeef',
                  label: 'Tests unitaires',
                  completed: now - 300000,
                  observed: now - 240000,
                }
              : null,
          pr: { number: n, state: 'OPEN', url: `https://github.com/atelier/${label.toLowerCase()}/pull/${n}` },
        },
      ],
    };
  });
  if (variant === 'global') {
    d.agents.push({ name: 'Iris', project: null, state: 'running', fact: 'ran 4m ago · running · one-shot' });
  }
}

test('G6 · finds Iris at 900px and 2560px, lists the seven beside the conversation and opens verified local detail', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, (b) => sevenAgentsBoard(b, 'wait'), true, true, { now, eligible: false });
  const calls = journal(rig.chat);

  // Compact 900px: right panel hidden, Iris found via Ctrl+K search.
  await expect(overview(page)).toBeHidden();
  await page.keyboard.press('Control+k');
  await expect(searchBox(page)).toBeFocused();
  await searchBox(page).fill('Iris');
  const irisOptions = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ });
  await expect(irisOptions).toHaveCount(2);

  // Open waiting/blocked Iris (Docs, no member success -> must NOT borrow family success!).
  await irisOptions.filter({ hasText: 'Docs' }).click();
  const detail = page.getByRole('complementary', { name: /Iris/ });
  await expect(detail).toBeVisible();
  await expect(detail).toContainText('Docs');
  await expect(detail).toContainText('Bloqué');
  await expect(detail).toContainText('Attend Équipe Docs');
  await expect(detail).toContainText('Validation des traductions');
  await expect(detail).toContainText('Aucune réussite vérifiée');
  await expect(detail).not.toContainText('Succès famille');
  await detail.getByRole('tab', { name: 'État et liens' }).click();
  await expect(detail.getByRole('link', { name: '#82' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(detail).toHaveCount(0);

  // Open App Iris -> shows its own verified thread result + revision.
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris App');
  await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first().click();
  await expect(detail).toBeVisible();
  await expect(detail).toContainText('Tests unitaires');
  await expect(detail).toContainText('abc1234');
  await expect(detail).toContainText('Contrôle');
  await detail.getByRole('tab', { name: 'État et liens' }).click();
  await expect(detail.getByRole('link', { name: '#81' })).toBeVisible();
  await page.keyboard.press('Escape');

  // Compact access to full observed list from palette footer without typing a name.
  await page.keyboard.press('Control+k');
  await palette(page).getByRole('button', { name: /Activités observées/ }).click();
  const listDialog = page.getByRole('dialog', { name: 'Activités observées' });
  await expect(listDialog).toBeVisible();
  await expect(listDialog.getByRole('listitem')).toHaveCount(7);
  await page.keyboard.press('Escape');

  // Wide 2560px: the third column lists all 7, a direct click opens one in the second, and nothing else moves.
  await page.setViewportSize({ width: 2560, height: 1440 });
  await expect(title(page)).toHaveText('Iris · Docs');
  const transcript = page.locator('[data-part=transcript]');
  const beforeBox = await transcript.boundingBox();
  await expect(overview(page).getByRole('listitem')).toHaveCount(7);
  await overview(page).getByRole('button', { name: /Iris · App/ }).click();
  await expect(title(page)).toHaveText('Iris · App');
  await expect(overview(page).getByRole('listitem')).toHaveCount(7);
  expect(await transcript.boundingBox()).toEqual(beforeBox);
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Iris · Docs');
  expect(await transcript.boundingBox()).toEqual(beforeBox);

  expect(rig.chat.state.dispatches).toBe(0);
  expect(rig.chat.queue.calls).toHaveLength(0);
  expect(rig.chat.access.calls).toHaveLength(0);
  expect(rig.chat.blockages.calls).toHaveLength(0);
  for (const c of calls) expect(c.message).toBeUndefined();
});

test('G6 · separates same-project homonyms, catalogue, desktop.others and avoids false green on degraded states', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await open(
    page,
    (b) => {
      for (const k of Object.keys(b.needsYou) as (keyof Reading['needsYou'])[]) {
        b.needsYou[k] = { items: [], more: 0 };
      }
      const base = b.desktop.missions[0];
      const row = { ...base.members[0], fact: 'Working', base: 'Working' };
      b.desktop.agents = [{ name: 'Iris', project: 'Portail', state: 'running', fact: 'ran 4m ago · running' }];
      b.desktop.others = [
        { session: 'secret-pane-id-42', name: 'Iris', state: 'blocked' },
        { session: 'secret-pane-id-99', name: '/Users/secret/work', state: 'working' },
      ];
      b.desktop.missions = [
        {
          ...base,
          id: 'm-mix',
          name: 'Portail',
          decisions: [],
          members: [
            {
              ...row,
              id: 'm1',
              slug: 'portail-api',
              project: 'Portail',
              session: 's1',
              generation: '1'.repeat(64),
              state: 'working',
              stage: 'progress',
              pane: { agent: 'Iris', state: 'unreadable', harness: 'Codex' },
              work: { phase: 'tests', nextStep: 'Tests paiement', observed: now + 60000, dependencies: [], correction: null },
              pr: { number: 81, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/81' },
            },
            {
              ...row,
              id: 'm2',
              slug: 'portail-ui',
              project: 'Portail',
              session: 's2',
              generation: '2'.repeat(64),
              state: 'working',
              stage: 'progress',
              pane: { agent: 'Iris', state: 'gone', harness: 'Codex' },
              work: null,
              pr: { number: 82, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/82' },
            },
          ],
        },
      ];
    },
    true,
    true,
    { now, eligible: false },
  );

  const aside = overview(page);
  await expect(aside.getByRole('listitem')).toHaveCount(5);

  const rowInfo = await aside.getByRole('listitem').evaluateAll((nodes) =>
    nodes.map((el) => ({
      text: el.textContent ?? '',
      green: !!el.querySelector('.bg-success'),
      links: [...el.querySelectorAll('[role=link]')].map((l) => l.textContent),
    })),
  );

  // Neither unreadable (#81) nor gone (#82) may have a green dot or "En cours".
  const row81 = rowInfo.find((r) => r.links.includes('#81'));
  const row82 = rowInfo.find((r) => r.links.includes('#82'));
  expect(row81).toBeTruthy();
  expect(row82).toBeTruthy();
  expect(row81!.green).toBe(false);
  expect(row82!.green).toBe(false);
  expect(row81!.text).not.toContain('En cours');
  expect(row82!.text).not.toContain('En cours');

  // Catalogue entry must not borrow #81 or #82.
  const catRow = rowInfo.find((r) => r.text.includes('Catalogue'));
  expect(catRow).toBeTruthy();
  expect(catRow!.links).toEqual([]);

  // Raw session ID and raw path must never appear in DOM.
  const bodyText = await page.locator('body').innerText();
  expect(bodyText).not.toContain('secret-pane-id');
  expect(bodyText).not.toContain('/Users/secret/work');

  // Opening unreadable member detail flags the future work timestamp.
  await aside.getByRole('listitem').filter({ hasText: '#81' }).getByRole('button', { name: 'Iris' }).click();
  await expect(pane(page)).toContainText('Terminal illisible');
  const facts = await details(page);
  await expect(facts).toContainText('Horodatage');
  await expect(facts).toContainText('Terminal illisible');
});

test('G6 · revalidates exact detail on selection and while open, never substituting a replacement', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  let replaced = false;
  let tick = 0;
  const rig = await open(
    page,
    (b) => {
      sevenAgentsBoard(b, 'wait');
      b.at = new Date(now + 1000 * ++tick).toISOString();
      if (replaced) {
        const m = b.desktop.missions[1].members[0];
        m.pane = { agent: 'Nova', state: 'working', harness: 'Codex' };
        m.session = 's-nova';
        m.generation = '9'.repeat(64);
      }
    },
    true,
    true,
    { now, eligible: false },
  );

  // 1. Frozen palette search -> replaced on automatic poll before Enter -> must not open Nova.
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris Docs');
  const opt = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first();
  await expect(opt).toBeVisible();
  replaced = true;
  const beforePoll1 = tick;
  await expect.poll(() => tick, { timeout: 15000 }).toBeGreaterThan(beforePoll1);
  await opt.click();
  const detail = page.getByRole('complementary', { name: /Iris/ });
  await expect(detail).toBeVisible();
  await expect(detail).toContainText(/changé ou ne figure plus/i);
  await expect(detail).toContainText(/Aucune autre session n’a été substituée/i);
  await expect(page.getByRole('complementary', { name: /Nova/ })).toHaveCount(0);

  // 2. Open valid Iris Docs detail, then mutate session/generation on poll while open -> invalidates cleanly.
  await page.keyboard.press('Escape');
  replaced = false;
  await rig.refresh();
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris Docs');
  await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first().click();
  await expect(detail).toBeVisible();
  replaced = true;
  const beforePoll2 = tick;
  await expect.poll(() => tick, { timeout: 15000 }).toBeGreaterThan(beforePoll2);
  await expect(detail).toContainText(/changé ou ne figure plus/i);
  await expect(detail).not.toContainText('Nova');
  await expect(detail).not.toContainText('Validation des traductions');
});

test('G6 · restores native textarea focus, selection [3,7], draft and 1px scroll anchor on Escape, Fermer and detail round-trip', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, (b) => sevenAgentsBoard(b, 'declared'), true, true, { now, eligible: false });
  seedMessages(rig.chat, 9);
  const priorDispatches = rig.chat.state.dispatches;
  await rig.refresh();

  const input = page.getByRole('textbox', { name: 'Message à Fleet' });
  const main = page.getByRole('main');
  const draft = 'Je dois confirmer la traduction de la page.';
  // The snapshot and the private conversation finish independently.
  await expect(page.locator('[data-turn-seq="9"]')).toBeVisible();
  await afterWorkspaceResize(page);
  await input.fill(draft);

  const measure = () =>
    page.evaluate(() => {
      const turn = document.querySelector('[data-turn-seq="9"]')!;
      const inp = document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Message à Fleet"]')!;
      return {
        activeTag: document.activeElement?.tagName,
        activeLabel: document.activeElement?.getAttribute('aria-label'),
        selection: [inp.selectionStart, inp.selectionEnd],
        anchorTop: turn.getBoundingClientRect().top,
        draft: inp.value,
      };
    });

  for (const mode of ['escape', 'close-button', 'detail-roundtrip'] as const) {
    await input.focus();
    await input.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(3, 7));
    await main.evaluate((el) => (el.scrollTop = el.scrollHeight - el.clientHeight - 155));
    const before = await measure();

    await page.keyboard.press('Control+k');
    await searchBox(page).fill('Iris');
    if (mode === 'escape') {
      await page.keyboard.press('Escape');
    } else if (mode === 'close-button') {
      await palette(page).getByRole('button', { name: 'Fermer', exact: true }).click();
    } else {
      await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first().click();
      await expect(page.getByRole('complementary', { name: /Iris/ })).toBeVisible();
      await page.keyboard.press('Escape');
    }

    const after = await measure();
    expect(after.activeTag, mode).toBe('TEXTAREA');
    expect(after.activeLabel, mode).toBe('Message à Fleet');
    expect(after.selection, mode).toEqual([3, 7]);
    expect(after.draft, mode).toBe(draft);
    expect(Math.abs(after.anchorTop - before.anchorTop), mode).toBeLessThanOrEqual(1);
  }
  // Positive control: button opener restores focus to the button.
  const trigger = page.getByRole('button', { name: 'Rechercher', exact: true });
  await trigger.focus();
  await page.keyboard.press('Control+k');
  await page.keyboard.press('Escape');
  await expect(trigger).toBeFocused();
  expect(rig.chat.state.dispatches - priorDispatches).toBe(0);
});

for (const mode of ['replace', 'reorder', 'keep'] as const)
  test(`G6 · frozen palette verifications never substitute a neighbor (${mode})`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 650 });
    let phase = 0;
    let tick = 0;
    await open(
      page,
      (b) => {
        sevenAgentsBoard(b, 'wait');
        b.at = new Date(now + 1000 * ++tick).toISOString();
        const blocked =
          phase === 0
            ? ['Iris Docs', 'Basile']
            : mode === 'replace'
              ? ['Nova Docs', 'Basile']
              : mode === 'reorder'
                ? ['Basile', 'Iris Docs']
                : ['Iris Docs', 'Basile'];
        b.needsYou.blocked.items = blocked.map((name) => ({ name }));
      },
      true,
      true,
      { now, eligible: false },
    );

    await page.keyboard.press('Control+k');
    await searchBox(page).fill('Iris');
    const verifOpt = palette(page).getByRole('group', { name: 'À vérifier' }).getByRole('option', { name: /Iris Docs/ });
    await expect(verifOpt).toHaveCount(1);
    await expect(verifOpt).toContainText('Agent bloqué');

    phase = 1;
    const beforePoll = tick;
    await expect.poll(() => tick, { timeout: 15000 }).toBeGreaterThan(beforePoll);
    await verifOpt.click();

    const focusedText = await page.evaluate(() => document.activeElement?.textContent?.trim() ?? '');
    if (mode === 'replace') {
      expect(focusedText).not.toContain('Nova Docs');
      await expect(page.getByText('Vérification · Absent du dernier relevé')).toBeVisible();
      await expect(headline(page)).toContainText('Deux vérifications t’attendent.');
    } else {
      await expect(headline(page)).toBeFocused();
      await expect(request(page)).toContainText('Iris Docs, à vérifier\u00a0:');
    }
  });

test('G6 · offline, help text, 14px limits/actors and single scroller for long observed list', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await open(
    page,
    (b) => {
      for (const k of Object.keys(b.needsYou) as (keyof Reading['needsYou'])[]) {
        b.needsYou[k] = { items: [], more: 0 };
      }
      b.desktop.missions = [];
      b.desktop.others = [];
      b.desktop.agents = Array.from({ length: 32 }, (_, i) => ({
        name: i === 29 ? 'Iris' : `Agent ${i + 1}`,
        project: `Projet ${i + 1}`,
        state: 'running',
        fact: 'ran 1m ago · running',
      }));
      b.desktop.moreLive = 3;
    },
    true,
    true,
    { now, eligible: false },
  );

  // Help mentions searching agents too.
  await page.keyboard.press('?');
  await expect(page.getByRole('dialog', { name: 'Raccourcis' })).toContainText(/agent/i);
  await page.keyboard.press('Escape');

  // Offline turns overview dated with zero green dots and 14px limit text.
  rig.state.offline = true;
  await rig.refresh();
  const aside = overview(page);
  await expect(aside).toContainText('Activités · dernier relevé');
  await expect(aside.locator('.bg-success')).toHaveCount(0);
  const limitFont = await aside.locator('[data-tone=warning]').first().evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  expect(limitFont).toBeGreaterThanOrEqual(14);

  // Open full list -> single vertical scroller, searchable for Iris (#30).
  await aside.getByRole('button', { name: /Toute la liste|Activités observées/i }).click();
  const dialog = page.getByRole('dialog', { name: 'Activités observées' });
  await expect(dialog).toBeVisible();
  const scrollers = await dialog.evaluate((d) =>
    [d, ...d.querySelectorAll('*')].filter(
      (el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1,
    ).length,
  );
  expect(scrollers).toBe(1);
  await dialog.getByRole('searchbox').fill('Iris');
  await expect(dialog.getByRole('listitem')).toHaveCount(1);
  await expect(dialog.getByRole('listitem').first()).toContainText('Projet 30');
});

test('G6 · Iris in the last rows, daemon restart, target switch, githubOrgs scope, empty non-rest and legacy peer', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  let daemonPid = 4242;
  let tick = 0;
  let emptyMode = false;
  await open(
    page,
    (b) => {
      for (const k of Object.keys(b.needsYou) as (keyof Reading['needsYou'])[]) {
        b.needsYou[k] = { items: [], more: 0 };
      }
      b.at = new Date(now + 1000 * ++tick).toISOString();
      b.daemon = { pid: daemonPid, startedAt: `2026-12-15T09:00:0${daemonPid === 4242 ? '0' : '9'}Z` };
      b.desktop.githubOrgs = ['ForestAdmin'];
      b.desktop.agents = [];
      b.desktop.others = [];
      if (emptyMode) {
        b.desktop.missions = [];
        return;
      }
      const base = b.desktop.missions[0];
      const row = base.members[0];
      // Five active mission workers alphabetically before Iris, putting Iris at rows 6 and 7.
      const members = ['Alpha', 'Basile', 'Camille', 'Dorian', 'Elena', 'Iris', 'Iris'].map((agent, i) => ({
        ...row,
        id: 't' + i,
        slug: 'tache-' + i,
        project: i >= 5 ? (i === 5 ? 'App' : 'Docs') : 'Projet ' + (i + 1),
        session: 's' + i,
        generation: String(i + 1).repeat(64),
        state: 'working',
        stage: 'progress',
        pane: { agent, state: 'working', harness: 'Codex' },
        work: { phase: 'tests' as const, nextStep: 'Vérifier #' + (80 + i), observed: now - 60000, dependencies: [], correction: null },
        success: null,
        pr:
          i === 5
            ? { number: 85, state: 'OPEN', url: 'https://github.com/ForestAdmin/app/pull/85' }
            : i === 6
              ? { number: 86, state: 'OPEN', url: 'https://github.com/ExternalOrg/docs/pull/86' }
              : null,
      }));
      b.desktop.missions = [{ ...base, id: 'm-seven', name: 'Sept', decisions: [], members }];
    },
    true,
    true,
    { now, eligible: false },
  );

  // No row is folded: the last two are Iris, and the search finds both.
  const aside = overview(page);
  await expect(aside.getByRole('listitem')).toHaveCount(7);
  await expect(aside.getByRole('listitem').nth(5)).toContainText('Iris');
  await expect(aside.getByRole('listitem').nth(6)).toContainText('Iris');
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris');
  const opts = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ });
  await expect(opts).toHaveCount(2);

  // Open Iris Docs (ExternalOrg PR #86 -> githubOrgs=['ForestAdmin'] keeps link inert!).
  await opts.filter({ hasText: 'Docs' }).click();
  await expect(title(page)).toHaveText('Iris · Docs');
  const facts = await details(page);
  await expect(facts).toContainText('#86');
  await expect(facts.getByRole('link', { name: '#86' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(pane(page)).toHaveCount(0);

  // Open Iris App (ForestAdmin PR #85 -> link active), then simulate daemon restart on same DB/epoch.
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris App');
  await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first().click();
  await expect(title(page)).toHaveText('Iris · App');
  await expect((await details(page)).getByRole('link', { name: '#85' }).first()).toBeVisible();
  await page.keyboard.press('Escape');
  daemonPid = 9999;
  const beforeRestart = tick;
  await expect.poll(() => tick, { timeout: 15000 }).toBeGreaterThan(beforeRestart);
  await expect(pane(page)).toContainText(/changé ou ne figure plus/i);
  await page.keyboard.press('Escape');

  // Empty roster never claims rest.
  emptyMode = true;
  await tool(page, /^Actualiser/);
  await expect(aside).toContainText('Aucun agent en cours');
  await expect(aside).toContainText(/ne prouve pas le repos/i);
});

test('G6 · legacy read-only peer without generation discovers agents via dated section', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await open(
    page,
    (b) => {
      for (const k of Object.keys(b.needsYou) as (keyof Reading['needsYou'])[]) {
        b.needsYou[k] = { items: [], more: 0 };
      }
      b.desktop.dialogue = false;
      b.desktop.decisions = false;
      b.desktop.attention = false;
      b.desktop.access = false;
      b.desktop.blockages = false;
      b.desktop.agents = [];
      b.desktop.others = [];
      const base = b.desktop.missions[0];
      b.desktop.missions = [
        {
          ...base,
          id: 'm-legacy',
          name: 'Legacy',
          decisions: [],
          members: [{ ...base.members[0], generation: null, pane: { agent: 'Iris', state: 'working', harness: 'Codex' } }],
        },
      ];
    },
    false,
    false,
    { now, eligible: false },
  );
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris');
  const legacyOpt = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ });
  await expect(legacyOpt).toContainText('Section Activités observées');
  await legacyOpt.click();
  await expect(page.getByRole('dialog', { name: 'Activités observées' })).toBeVisible();
});

test('G6 · distinguish same-name controls, keep the card readable and carry a section search forward', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await open(page, (b) => sevenAgentsBoard(b, 'same'), true, true, { now, eligible: false });
  const card = overview(page);
  await expect(card).not.toContainText('ran 1m ago');
  for (const n of [1, 2]) {
    await expect(card.getByRole('button', { name: new RegExp('Iris.*Portail.*activité ' + n) })).toHaveCount(1);
  }
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Nora');
  await page.keyboard.press('Enter');
  const list = page.getByRole('dialog', { name: 'Activités observées' });
  await expect(list.getByRole('searchbox')).toHaveValue('Nora');
  await expect(list.getByRole('listitem')).toHaveCount(1);
  await expect(list.getByRole('listitem')).toContainText('Nora');
  await list.getByRole('searchbox').clear();
  await expect(list.getByRole('listitem')).toHaveCount(7);
});

test('I2 review · distinguish same-project activities by PR and a blocked thread from its terminal', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, b => {
    sevenAgentsBoard(b);
    Object.assign(b.desktop.missions[0].members[0], { state: 'blocked', fact: 'le chief décide', base: 'le chief décide' });
    b.desktop.missions[1].members[0].slug = 'fil-bloqué-hier';
  }, true, true, { now, eligible: false });
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris');
  const results = palette(page).getByRole('option');
  await expect(results).toHaveCount(2);
  await expect(results.first()).toContainText('#81');
  await expect(results.first()).toContainText('Fil bloqué');
  await expect(results.last()).toContainText('#82');
  await page.keyboard.press('Escape');
  // One page has no room for the activities: the menu of the bar leads to them.
  await tool(page, 'Tous les sujets');
  const list = page.getByRole('dialog', { name: 'Activités observées' });
  const blocked = list.getByRole('listitem').filter({ hasText: 'Fil bloqué' });
  await expect(blocked).toHaveCount(1);
  await blocked.getByRole('button', { name: /Iris/ }).click();
  await expect(page.getByRole('complementary')).toContainText('Terminal actif');
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
  expect(rig.chat.blockages.calls).toEqual([]);
  await page.setViewportSize({ width: 2560, height: 1440 });
  await expect(overview(page).getByRole('listitem').filter({ hasText: 'Fil bloqué' })).toHaveCount(1);
});

test('T1 · compact activities expose terminal gaps, blocks and failed ticks without counting people', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, b => {
    sevenAgentsBoard(b);
    b.desktop.missions[0].members[0].pane!.state = 'unreadable';
    b.desktop.missions[1].members[0].pane!.state = 'gone';
    b.desktop.agents[0].state = 'blocked';
    b.desktop.agents[1].state = 'error';
  }, true, true, { now, eligible: false, prepare: c => seedMessages(c, 9) });
  const labels = ['Terminal illisible', 'Terminal absent', 'Bloqué', 'Dernier passage en échec'];
  await tool(page, 'Tous les sujets');
  const list = page.getByRole('dialog', { name: 'Activités observées' });
  await expect(list.getByRole('listitem')).toHaveCount(7);
  for (const label of labels) await expect(list).toContainText(label);
  await page.keyboard.press('Escape');
  await expect(source(page)).toBeFocused();
  // Three columns have room for them, without a gesture.
  for (const width of [2200, 2560]) {
    await page.setViewportSize({ width, height: 1300 });
    await expect(overview(page).getByRole('listitem')).toHaveCount(7);
    for (const label of labels) await expect(overview(page)).toContainText(label);
  }
  expect(rig.chat.blockages.calls).toEqual([]);
});

test('Agent discussion follows only the chosen thread, pauses for reading and stops on close', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  await page.clock.install({ time: now });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    b.desktop.agentDialogue = true;
    b.desktop.agentStream = true;
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  const calls = journal(rig.chat);
  const reads = () => calls.flatMap(c => c['agent-history'] ?? []).filter(({ target }) => target?.thread === 't0');
  const event = (seq: number, thread = 't0') => ({
    thread, id: String(seq), source: 'agent' as const, text: thread + ' réponse ' + seq,
    at: now - 90000 + seq * 1000,
  });
  rig.chat.stream.push(event(1, 't1'), ...Array.from({ length: 61 }, (_, i) => event(i + 2)));
  expect(reads()).toHaveLength(0);
  await discuss(page, /Iris · App/);
  const detail = pane(page);
  const log = detail.getByRole('region', { name: 'Conversation de l’agent' });
  await expect(log).toContainText('t0 réponse 62');
  await expect(log).not.toContainText('t1 réponse');
  await expect(log.getByRole('article')).toHaveCount(60);
  expect(reads()[0].target).toEqual({ root: 'parent', thread: 't0', generation: '1'.repeat(64) });
  const gap = () => log.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight);
  await expect.poll(gap).toBeLessThanOrEqual(1);
  await page.setViewportSize({ width: 900, height: 650 });
  await expect.poll(gap).toBeLessThanOrEqual(1);
  await expect(log.getByText('t0 réponse 62')).toBeInViewport();
  rig.chat.stream.push(event(63));
  await page.clock.fastForward(2200);
  await expect(log).toContainText('t0 réponse 63');
  await expect.poll(gap).toBeLessThanOrEqual(1);
  await log.evaluate(el => { el.scrollTop = 0; });
  const resume = detail.getByRole('button', { name: 'Reprendre' });
  await detail.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(log).toContainText('t0 réponse 2');
  await expect(resume).toBeVisible();
  const count = reads().length;
  rig.chat.stream.push(event(64));
  await page.clock.fastForward(6000);
  expect(reads()).toHaveLength(count);
  await expect(log).not.toContainText('t0 réponse 64');
  await resume.click();
  await expect(log).toContainText('t0 réponse 64');
  await expect.poll(gap).toBeLessThanOrEqual(1);
  // A full page arriving during a pause must not strand the missing middle.
  await detail.getByRole('button', { name: 'Pause', exact: true }).click();
  rig.chat.stream.push(...Array.from({ length: 61 }, (_, i) => event(i + 65)));
  await resume.click();
  await expect(log).toContainText('t0 réponse 125');
  await log.getByRole('button', { name: 'Messages précédents' }).click({ timeout: 2500 });
  await expect(log).toContainText('t0 réponse 65');
  await expect(log.getByText('t0 réponse 64', { exact: true })).toHaveCount(1);
  await page.keyboard.press('Escape');
  await expect(log).toHaveCount(0);
  const finalCount = reads().length;
  await page.clock.fastForward(6000);
  expect(reads()).toHaveLength(finalCount);
  expect(calls.some(c => c['agent-message'])).toBe(false);
});

for (const [width, height] of [[1680, 910], [900, 420]])
  test(`A long message to an agent keeps its button in view and the discussion live, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1680, height: 910 });
    await page.clock.install({ time: now });
    const rig = await open(page, (b) => {
      sevenAgentsBoard(b, 'wait');
      Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
      b.desktop.missions[0].members[0].privateRoot = 'parent';
    }, true, true, { now });
    rig.chat.stream.push(...Array.from({ length: 30 }, (_, i) => ({
      thread: 't0', id: String(i), source: 'agent' as const, text: 'Réponse ' + i, at: now - 90000 + i * 1000,
    })));
    await discuss(page, /Iris · App/);
    await page.setViewportSize({ width, height });
    const detail = pane(page);
    const log = detail.getByRole('region', { name: 'Conversation de l’agent' });
    const gap = () => log.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight);
    await expect(log).toContainText('Réponse 29');
    // Safari does not put back by itself what a scroller loses.
    await page.addStyleTag({ content: '* { overflow-anchor: none }' });
    await expect.poll(gap).toBeLessThanOrEqual(1);
    const input = detail.getByRole('textbox', { name: 'Message direct à Iris' });
    await input.click();
    await page.keyboard.type('Vérifie les droits d’export.');
    // Key by key: each one measures the field again, and a new line brings the button back.
    for (const line of ['Préviens-moi', 'quand le correctif', 'est prêt.']) {
      await page.keyboard.press('Shift+Enter');
      await page.keyboard.type(line);
      await expect(detail.getByRole('button', { name: 'Envoyer à Iris' })).toBeInViewport({ ratio: 1 });
      await expect.poll(gap).toBeLessThanOrEqual(1);
    }
    await expect(detail.getByText('En direct')).toBeAttached();
    await expect(detail.getByRole('button', { name: 'Pause', exact: true })).toBeAttached();
  });

for (const [width, places] of [[1680, ['another space']], [900, ['another space', 'another tab']]] as const)
  test(`A draft that comes back while its agent is hidden has the height of its text, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 910 });
    const rig = await open(page, (b) => {
      sevenAgentsBoard(b, 'wait');
      Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
      b.desktop.missions[0].members[0].privateRoot = 'parent';
    }, true, true, { now });
    await discuss(page, /Iris · App/);
    const input = page.locator('#side-pane textarea');
    await input.fill('Vérifie les droits d’export.\nPréviens-moi\nquand le correctif\nest prêt.');
    const height = (await input.boundingBox())!.height;
    expect(height).toBeGreaterThan(90);
    const tab = (name: string) => page.getByRole('tab', { name }).click();
    const hide = { 'another space': () => page.keyboard.press('p'), 'another tab': () => tab('État et liens') };
    const show = { 'another space': () => page.keyboard.press('1'), 'another tab': () => tab('Discussion') };
    // Out of the field, whose keys are text.
    await page.keyboard.press('Escape');
    for (const place of places) {
      await hide[place]();
      await expect(input, place).toBeHidden();
      // The discussion leaves with the link, and comes back with it.
      rig.state.offline = true;
      await rig.refresh();
      await expect(input, place).toHaveCount(0);
      rig.state.offline = false;
      await rig.refresh();
      await expect(input, place).toHaveCount(1);
      await expect(input, place).toBeHidden();
      await show[place]();
      await expect(input, place).toBeVisible();
      // It is measured with the frame that draws it.
      await expect.poll(async () => (await input.boundingBox())!.height, place).toBe(height);
    }
  });

test('Agent discussion checks the private root without a pane and discards late results after replacement', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  await page.clock.install({ time: now });
  let root = 'original';
  const rig = await open(page, b => {
    sevenAgentsBoard(b);
    b.desktop.agentDialogue = true;
    b.desktop.agentStream = true;
    Object.assign(b.desktop.missions[0].members[0], { privateRoot: root, session: null, pane: null });
  }, true, true, { now });
  const held = rig.holdRequest('agent-history');
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('suivi-app');
  await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option').first().click();
  await expect.poll(held.waiting).toBe(true);
  root = 'changed';
  await page.clock.fastForward(6100);
  await expect(page.getByRole('complementary')).toContainText('Cette activité a changé');
  expect(held.calls()).toBe(1);
  held.release({ version: 1, live: true, messages: [], more: false,
    events: [{ seq: 1, at: new Date(now).toISOString(), kind: 'event', subject: '', text: 'Ancien journal' }] });
  await page.clock.fastForward(3000);
  await expect(page.getByRole('complementary')).not.toContainText('Ancien journal');
});

test('Agent discussion retries a failed read and clears private rows when access disappears', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.setViewportSize({ width: 1680, height: 910 });
  let allowed = true;
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    b.desktop.agentDialogue = allowed;
    b.desktop.agentStream = allowed;
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  const held = rig.holdRequest('agent-history');
  const calls = journal(rig.chat);
  await discuss(page, /Iris · App/);
  const detail = pane(page);
  await expect.poll(held.waiting).toBe(true);
  held.release('timeout');
  await expect(detail).toContainText('Lecture du fil privé impossible');
  await detail.getByRole('button', { name: 'Actualiser le fil' }).click();
  await expect(detail).toContainText('Aucun échange avec cet agent');
  rig.chat.stream.push({ thread: 't0', id: '1', source: 'agent', at: now, text: 'Compilation commencée' });
  await page.clock.fastForward(2500);
  await expect(detail).toContainText('Compilation commencée');
  allowed = false;
  await page.clock.fastForward(5500);
  await expect(detail).toContainText('Discussion indisponible');
  await expect(detail).not.toContainText('Compilation commencée');
  const count = calls.filter(c => c['agent-history']).length;
  await page.clock.fastForward(5500);
  expect(calls.filter(c => c['agent-history'])).toHaveLength(count);
});

test('Agent discussion refreshes older pending replies and stops revisiting settled pages', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  await page.clock.install({ time: now });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  const calls = journal(rig.chat);
  const cursors = () => calls.flatMap(c => c['agent-history'] ? [c['agent-history'].before] : []);
  for (let seq = 1; seq <= 21; seq++) {
    const sent = now - (22 - seq) * 1000;
    rig.chat.direct.push({
      mission: 'parent', thread: 't0', generation: '1'.repeat(64), operation: 'op' + seq,
      seq, sent, message: 'Consigne ' + seq, received: seq === 1 ? null : sent,
      answered: seq === 1 ? null : sent + 100, reply: seq === 1 ? null : 'Terminé',
    });
  }
  await discuss(page, /Iris · App/);
  const dialog = pane(page);
  await dialog.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(dialog).toContainText('#1 · En file');
  rig.chat.direct[0].received = now;
  await dialog.getByRole('button', { name: 'Reprendre' }).click();
  await expect(dialog).toContainText('#1 · Reçu');
  expect(cursors(), 'its last words, then its discussion').toEqual([undefined, undefined, 2, undefined, 2]);
  Object.assign(rig.chat.direct[0], { answered: now + 1000, reply: 'Réponse tardive' });
  await page.clock.fastForward(2500);
  await expect(dialog).toContainText('#1 · Répondu');
  await expect(dialog.getByRole('region', { name: 'Conversation de l’agent' }).getByText('Réponse tardive', { exact: true })).toHaveCount(1);
  const reads = cursors().length;
  await page.clock.fastForward(2500);
  await expect.poll(() => cursors().slice(reads)).toEqual([undefined]);
  expect(calls.some(c => c['agent-message'])).toBe(false);
});

test('Agent discussion interleaves peer exchanges, terminal and direct replies without activity or duplicate delivery', {tag:'@flow'}, async ({page}) => {
  await page.setViewportSize({width:1680,height:910});
  await page.clock.install({time:now});
  const rig = await open(page, b => {
    sevenAgentsBoard(b,'wait');
    Object.assign(b.desktop, {agentDialogue:true,agentSend:true,agentStream:true});
    b.desktop.missions[1].members[0].privateRoot='docs-parent';
    b.desktop.missions[0].members[0].privateRoot='parent';
  },true,true,{now});
  const calls = journal(rig.chat);
  rig.chat.activity.push({thread:'t0',seq:1,kind:'session',subject:'',text:'Activité technique',at:new Date(now).toISOString()});
  rig.chat.stream.push(
    {thread:'t0',id:'1',source:'task',at:now-5000,text:'Vérifier le formulaire'},
    {thread:'t0',id:'2',source:'outgoing',peer:'Maud',at:now-4000,text:'As-tu une capture ?'},
    {thread:'t0',id:'3',source:'incoming',peer:'Maud',at:now-3000,text:'Oui, la voici.'},
    {thread:'t0',id:'4',source:'terminal',at:now-2000,text:'Et le clavier ?'},
    {thread:'t0',id:'5',source:'agent',at:now-1000,text:'Je teste les raccourcis.'});
  await discuss(page, /Iris · App/);
  const dialog = pane(page);
  await expect(dialog).toContainText('Maud → Iris');
  await expect(dialog).toContainText('Je teste les raccourcis.');
  await expect(dialog).not.toContainText('Activité technique');
  const box=dialog.getByRole('textbox',{name:'Message direct à Iris'});
  await expect(box).toHaveJSProperty('spellcheck', false);
  await expect(box).toHaveAttribute('autocorrect', 'off');
  const send = dialog.getByRole('button', { name: 'Envoyer à Iris' });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(send).toBeInViewport({ ratio: 1 });
  await page.setViewportSize({ width: 1680, height: 910 });
  await expect(send).toBeInViewport({ ratio: 1 });
  const clearance = await dialog.locator('[data-part=agent-dialogue]').evaluate(el =>
    el.closest('[role=tabpanel]')!.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom);
  expect(clearance).toBeGreaterThanOrEqual(0);
  await box.fill('Vérifie aussi');
  await box.dispatchEvent('keydown', { key: 'Enter', keyCode: 229 });
  await expect(box).toHaveValue('Vérifie aussi');
  expect(rig.chat.direct).toHaveLength(0);
  await box.press('Shift+Enter');
  await box.pressSequentially('le focus');
  expect(rig.chat.direct).toHaveLength(0);
  const delayed = rig.holdRequest('agent-history');
  rig.chat.state.failAck=true;
  await box.press('Enter');
  await expect(dialog).toContainText('Confirmation indisponible');
  expect(rig.chat.direct).toHaveLength(1);
  expect(rig.chat.direct[0]).toMatchObject({thread:'t0',generation:'1'.repeat(64),mission:'parent',message:'Vérifie aussi\nle focus'});
  rig.chat.state.failAck=false;
  await dialog.getByRole('button',{name:'Vérifier le reçu'}).click();
  await expect(dialog).toContainText('En file');
  delayed.release('timeout');
  await expect(box).toHaveValue('');
  rig.chat.direct[0].received=now+1000;
  await page.clock.fastForward(2500);
  await expect(dialog).toContainText('Reçu');
  Object.assign(rig.chat.direct[0],{answered:now+2000,reply:'**Focus vérifié.**'});
  await page.clock.fastForward(2500);
  await expect(dialog).toContainText('Répondu');
  await expect(dialog.locator('strong').filter({hasText:'Focus vérifié.'})).toBeVisible();
  expect(calls.filter(c=>c['agent-message']?.message)).toHaveLength(1);
  expect(calls.filter(c=>c.message)).toHaveLength(0);
  await box.fill('Un brouillon');
  await page.keyboard.press('Escape');
  await expect(box).not.toBeFocused();
  await expect(box).toHaveValue('Un brouillon');
  await page.keyboard.press('Escape');
  await discuss(page, /Iris · Docs/);
  await expect(box).toHaveValue('');
  await expect(dialog).not.toContainText('Focus vérifié.');
  await page.keyboard.press('Escape');
  await discuss(page, /Iris · App/);
  await expect(box).toHaveValue('Un brouillon');
});

test('Agent discussion lays out the brief as a bubble, replies as Markdown and folds terminal steps', { tag: '@component' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  await page.clock.install({ time: now });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentStream: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  rig.chat.stream.push(
    { thread: 't0', id: '1', source: 'task', at: now - 5000, text: '## Objectif\n\nCorriger **le formulaire**.' },
    { thread: 't0', id: '2', source: 'terminal', at: now - 4000, text: 'npm test\n12 passed' },
    { thread: 't0', id: '3', source: 'terminal', at: now - 3000, text: 'git status' },
    { thread: 't0', id: '4', source: 'agent', at: now - 2000, text: 'Formulaire **corrigé**.' });
  await discuss(page, /Iris · App/);
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  const brief = log.getByRole('article').filter({ hasText: 'Objectif' });
  await expect(brief.getByRole('heading', { name: 'Objectif' })).toBeVisible();
  await expect(brief.locator('strong', { hasText: 'le formulaire' })).toBeVisible();
  const [box, area] = await Promise.all([brief.boundingBox(), log.boundingBox()]);
  expect(box!.x + box!.width).toBeGreaterThan(area!.x + area!.width - 24);
  expect(box!.x).toBeGreaterThan(area!.x + 24);
  const steps = log.getByRole('article').filter({ hasText: 'Étapes' });
  await expect(steps).toHaveCount(1);
  await expect(steps).toContainText('Étapes · 2 actions');
  await expect(steps.getByText('git status')).toBeHidden();
  await steps.getByText('Étapes · 2 actions').click();
  await expect(steps.getByText('git status')).toBeVisible();
  await expect(steps).toContainText('12 passed');
  const reply = log.getByRole('article').filter({ hasText: 'Formulaire corrigé' });
  await expect(reply.locator('strong', { hasText: 'corrigé' })).toBeVisible();
  await expect(reply).toContainText('Iris');
});

test('Agent detail opens on what happens now and folds a long brief', { tag: '@component' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  await page.clock.install({ time: now });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentStream: true });
    Object.assign(b.desktop.missions[0].members[0], {
      privateRoot: 'parent',
      activity: { tool: 'Bash', at: new Date(now - 120000).toISOString(), stalled: false },
    });
  }, true, true, { now });
  const brief = Array.from({ length: 12 }, (_, i) => `Consigne ligne ${i + 1}`).join('\n\n');
  rig.chat.stream.push(
    { thread: 't0', id: '1', source: 'task', at: now - 5000, text: brief },
    { thread: 't0', id: '2', source: 'agent', at: now - 1000, text: 'Je **relance** les tests.\n\nPuis la revue.' });
  await discuss(page, /Iris · App/);
  const detail = pane(page);
  const summary = detail.getByRole('region', { name: 'Maintenant' });
  await expect(summary).toContainText('Phase annoncée · Tests');
  await expect(summary).toContainText(/Dernier outil · Bash · \d\d:\d\d/);
  await expect(summary).toContainText('Prochaine étape · Contrôler App');
  await expect(summary).toContainText(/Dernier message · \d\d:\d\d · Je relance les tests\. Puis la revue\./);
  await expect(summary).not.toContainText('Attente ·');
  const log = detail.getByRole('region', { name: 'Conversation de l’agent' });
  await expect.poll(() => log.evaluate(el => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThanOrEqual(1);
  await expect(log.getByText('Consigne ligne 1', { exact: true })).toBeVisible();
  await expect(log.getByText('Consigne ligne 12', { exact: true })).not.toBeInViewport();
  // The fold holds whole lines: no slice of the next one shows above the button.
  const fold = await log.getByText('Consigne ligne 1', { exact: true }).evaluate((line) => {
    let box = line.parentElement!;
    while (getComputedStyle(box).overflowY !== 'hidden') box = box.parentElement!;
    return box.clientHeight / parseFloat(getComputedStyle(line).lineHeight);
  });
  expect(fold).toBe(3);
  const more = log.getByRole('button', { name: 'Voir la consigne complète' });
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await more.click();
  await expect(log.getByRole('button', { name: 'Réduire' })).toHaveAttribute('aria-expanded', 'true');
  await expect(log.getByText('Consigne ligne 12', { exact: true })).toBeVisible();
  await expect(detail.getByRole('button', { name: 'Reprendre' })).toBeVisible();
  // Empty-state cards give way to one compact line; real cards stay.
  const facts = await details(page);
  await expect(facts).toContainText('Dernière réussite vérifiée (ce fil)');
  await expect(facts).not.toContainText('Aucun lien associé');
  await expect(facts).not.toContainText('Aucune phase déclarée');
});

test('A Chief reply opens the thread it names by slug or id, and leaves code blocks and unknown names inert', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  const rig = await open(page, (b) => sevenAgentsBoard(b, 'wait'), true, true, { now, eligible: false });
  rig.chat.turns.push({
    seq: 1,
    operation: 'thread-names',
    conversation: 'global',
    previous: 0,
    message: 'Où en est App ?',
    recipient: 'chief-of-staff',
    sent: now - 60000,
    state: 'answered',
    reply: 'Le thread `suivi-app` (id `t0`) avance. `suivi-inconnu` est absent.\n\n```\nsuivi-app\n```',
    finished: now - 50000,
    profileIdentity: null,
  });
  await page.reload();

  const transcript = page.locator('[data-part=transcript]');
  await expect(transcript.getByText('suivi-inconnu')).toBeVisible();
  await expect(transcript.getByRole('link', { name: /suivi-inconnu/ })).toHaveCount(0);
  await expect(transcript.locator('pre')).toHaveText('suivi-app');
  await expect(transcript.locator('pre').getByRole('link')).toHaveCount(0);
  await expect(title(page)).toHaveText('Iris · Docs');

  for (const token of ['suivi-app', 't0']) {
    const link = transcript.getByRole('link', { name: 'Ouvrir le fil ' + token });
    await link.click();
    await expect(title(page)).toHaveText('Iris · App');
    await expect(title(page)).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(title(page)).toHaveText('Iris · Docs');
    await expect(link).toBeFocused();
  }
  expect(rig.chat.state.dispatches).toBe(0);
});

test('A thread opens in the second column, which has one width, and covers Fleet in a narrow window', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  // What older versions kept: the share that the owner had given to the pane.
  await page.addInitScript(() => localStorage.setItem('fleet:agent-pane:share', '30'));
  await page.setViewportSize({ width: 2560, height: 1440 });
  await open(page, (b) => sevenAgentsBoard(b, 'wait'), true, true, { now, eligible: false });
  const box = async (part: Locator) => (await part.boundingBox())!;
  const opener = overview(page).getByRole('button', { name: /Iris · App/ });
  const rest = await box(pane(page));
  const reading = await box(page.getByRole('main'));
  // Five parts for the conversation, six for what is read beside it, four for the list, from the bar to the bottom.
  expect(rest.x).toBeCloseTo((2560 * 5) / 15 + 1, 0);
  expect(rest.x + rest.width).toBeCloseTo((2560 * 11) / 15, 0);
  expect(rest.y + rest.height).toBeCloseTo(1440, 0);
  expect(reading.x + reading.width).toBeCloseTo(rest.x - 1, 0);
  await expect(title(page)).toHaveText('Iris · Docs');

  await opener.click();
  await expect(title(page)).toHaveText('Iris · App');
  expect(await box(pane(page))).toEqual(rest);
  expect(await box(page.getByRole('main'))).toEqual(reading);
  await expect(page.getByRole('separator')).toHaveCount(0);
  expect(await unmarked(page)).toEqual([]);
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Iris · Docs');
  await expect(opener).toBeFocused();
  expect(await box(pane(page))).toEqual(rest);
  await opener.click();
  await expect(title(page)).toBeFocused();

  await page.setViewportSize({ width: 900, height: 650 });
  await expect(page.getByRole('main')).toBeHidden();
  const narrowMain = await box(page.locator('main'));
  const narrowPane = await box(pane(page));
  expect(narrowPane.x).toBe(narrowMain.x);
  expect(narrowPane.width).toBeGreaterThanOrEqual(narrowMain.width);
  // On one page another one is opened from the page itself. It starts on its discussion.
  await pane(page).getByRole('tab', { name: 'État et liens' }).click();
  await pane(page).getByRole('button', { name: 'Activités observées' }).click();
  const list = page.getByRole('dialog', { name: 'Activités observées' });
  await list.getByRole('button', { name: /Iris · Docs/ }).click();
  await expect(list).toHaveCount(0);
  await expect(title(page)).toHaveText('Iris · Docs');
  await expect(title(page)).toBeFocused();
  await expect(pane(page).getByRole('tab', { name: 'Discussion' })).toHaveAttribute('aria-selected', 'true');
  await expect(pane(page)).toContainText('Attend Équipe Docs');
  await pane(page).getByRole('button', { name: 'Fermer' }).click();
  await expect(pane(page)).toHaveCount(0);
  await expect(page.getByRole('main')).toBeVisible();
  expect((await box(page.getByRole('main'))).width).toBe(narrowMain.width);
});

test('A pane swapped to another thread never carries the previous thread draft', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  await page.clock.install({ time: now });
  await open(page, (b) => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentSend: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
    b.desktop.missions[1].members[0].privateRoot = 'docs-parent';
  }, true, true, { now });
  const box = pane(page).getByRole('textbox', { name: /Message direct à Iris/ });
  await discuss(page, /Iris · App/);
  await box.fill('Brouillon pour App');
  await discuss(page, /Iris · Docs/);
  await expect(title(page)).toHaveText('Iris · Docs');
  await expect(box).toHaveValue('');
});
