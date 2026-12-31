import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Reading } from '../src/desktop';
import { every, subjects } from './beside';
import { afterWorkspaceResize, headline, journal, open, poll, request, seedMessages, source, tool, unmarked } from './rig';

const now = Date.parse('2026-12-15T10:00:00Z');
const palette = (page: Page) => page.getByRole('dialog', { name: 'Rechercher' });
const searchBox = (page: Page) => page.getByRole('searchbox', { name: 'Rechercher une destination' });
/** The page of an agent. Each one is called Iris: its project says which. */
const pane = (page: Page) => page.getByRole('complementary', { name: /Iris/ });
const title = (page: Page) => pane(page).getByRole('heading', { level: 2 });
/** What the page of an agent keeps above its last text. */
const fold = (page: Page) => pane(page).locator('[data-target=fold]');

/** What the page of an agent keeps behind a click. */
async function details(page: Page) {
  await pane(page).getByRole('button', { name: 'Détails' }).click();
  return page.getByRole('dialog', { name: 'État et liens' });
}

/** Opens what the search finds first. A page that covers the bar leaves the search. */
async function searches(page: Page, words: string) {
  await page.keyboard.press('Control+k');
  await searchBox(page).fill(words);
  await palette(page).getByRole('option', { name: words }).first().click();
}

/** Opens an agent from the whole list, then goes into its field: with columns, opening is reading. */
async function discuss(page: Page, name: RegExp) {
  await (await every(page)).getByRole('button', { name }).click();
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

test('G6 · finds Iris at 900px and 2560px, lists the seven on demand and opens verified local detail', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, (b) => sevenAgentsBoard(b, 'wait'), true, true, { now, eligible: false });
  const calls = journal(rig.chat);

  await expect(subjects(page)).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await expect(searchBox(page)).toBeFocused();
  await searchBox(page).fill('Iris');
  const irisOptions = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ });
  await expect(irisOptions).toHaveCount(2);

  // Open waiting/blocked Iris (Docs, no member success -> must NOT borrow family success!).
  await irisOptions.filter({ hasText: 'Docs' }).click();
  await expect(title(page)).toHaveText('Iris · Docs');
  await expect(pane(page)).toContainText('Bloqué');
  const docs = await details(page);
  await expect(docs).toContainText('Attend Équipe Docs');
  await expect(docs).toContainText('Validation des traductions');
  await expect(docs).toContainText('Aucune réussite vérifiée');
  await expect(docs).not.toContainText('Succès famille');
  await expect(docs.getByRole('link', { name: '#82' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(docs).toHaveCount(0);
  await expect(title(page)).toHaveText('Iris · Docs');
  await page.keyboard.press('Escape');
  await expect(pane(page)).toHaveCount(0);

  // Open App Iris -> shows its own verified thread result + revision.
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris App');
  await palette(page).getByRole('group', { name: 'Agents' }).getByRole('option', { name: /Iris/ }).first().click();
  await expect(title(page)).toHaveText('Iris · App');
  const app = await details(page);
  await expect(app).toContainText('Tests unitaires');
  await expect(app).toContainText('abc1234');
  await expect(app).toContainText('Contrôle');
  await expect(app.getByRole('link', { name: '#81' })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');

  await expect((await every(page)).getByRole('listitem')).toHaveCount(7);
  await page.keyboard.press('Escape');
  await expect(subjects(page)).toHaveCount(0);

  // Wide 2560px: the third column lists all 7, a direct click opens one in the second, and nothing else moves.
  await page.setViewportSize({ width: 2560, height: 1440 });
  await expect(title(page)).toHaveText('Iris · Docs');
  const transcript = page.locator('[data-part=transcript]');
  const beforeBox = await transcript.boundingBox();
  const list = await every(page);
  await expect(list.getByRole('listitem')).toHaveCount(7);
  await list.getByRole('button', { name: /Iris · App/ }).click();
  await expect(title(page)).toHaveText('Iris · App');
  await expect(list.getByRole('listitem')).toHaveCount(7);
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

  const list = await every(page);
  await expect(list.getByRole('listitem')).toHaveCount(5);

  await expect(list.getByRole('list', { name: 'Sans activité' }).getByRole('listitem')).toHaveText([
    /^Iris · Portail · activité 1 sur 2\s+terminal illisible$/,
    /^Iris · Portail · activité 2 sur 2\s+terminal absent$/,
  ]);
  await expect(list.getByRole('list', { name: 'Au travail' })).toHaveCount(0);

  // Catalogue entry must not borrow #81 or #82.
  const others = list.getByRole('list', { name: 'Autres activités' });
  await expect(others.getByRole('listitem').filter({ hasText: 'Iris' })).toHaveText(/exécution en cours · Portail$/);
  await expect(others).not.toContainText('#8');
  await expect(others.getByRole('button')).toHaveCount(0);

  // Raw session ID and raw path must never appear in DOM.
  const bodyText = await page.locator('body').innerText();
  expect(bodyText).not.toContain('secret-pane-id');
  expect(bodyText).not.toContain('/Users/secret/work');

  // Opening unreadable member detail flags the future work timestamp.
  await list.getByRole('button', { name: /activité 1 sur 2/ }).click();
  await expect(pane(page)).toContainText('Terminal illisible');
  const facts = await details(page);
  await expect(facts).toContainText('Horodatage');
  await expect(facts).toContainText('Terminal illisible');
  await expect(facts.getByRole('link', { name: '#81' })).toBeVisible();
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

test('G6 · offline, help text, 14px limits and single scroller for a long list', { tag: '@flow' }, async ({ page }) => {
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

  rig.state.offline = true;
  await rig.refresh();
  const list = await every(page);
  await expect(list).toContainText('Connexion interrompue · dernier relevé');
  await expect(list).toContainText('d’autres activités peuvent être absentes');
  await expect(list.getByRole('listitem')).toHaveCount(32);
  await expect(list.locator('.bg-success')).toHaveCount(0);
  const limitFont = await list.locator('[data-tone=warning]').first().evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  expect(limitFont).toBeGreaterThanOrEqual(14);
  const scrollers = await list.evaluate((d) =>
    [d, ...d.querySelectorAll('*')].filter(
      (el) => /auto|scroll/.test(getComputedStyle(el).overflowY) && el.scrollHeight > el.clientHeight + 1,
    ).length,
  );
  expect(scrollers).toBe(1);

  await expect(list.getByRole('searchbox')).toHaveCount(0);
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Iris');
  const found = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option');
  await expect(found).toHaveCount(1);
  await expect(found).toContainText('Projet 30');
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
  const list = await every(page);
  await expect(list.getByRole('listitem')).toHaveCount(7);
  await expect(list.getByRole('listitem').nth(5)).toContainText('Iris');
  await expect(list.getByRole('listitem').nth(6)).toContainText('Iris');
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
  await expect(list).toContainText('Aucun agent en cours');
  await expect(list).toContainText(/ne prouve pas le repos/i);
});

test('G6 · legacy read-only peer without generation discovers agents in « Tous les sujets »', { tag: '@flow' }, async ({ page }) => {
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
  await expect(legacyOpt).toContainText('Tous les sujets');
  await legacyOpt.click();
  await expect(subjects(page).getByRole('listitem').filter({ hasText: 'Iris' })).toBeVisible();
  await expect(subjects(page).getByRole('button', { name: /Iris/ })).toHaveCount(0);
});

test('G6 · distinguish same-name controls, keep the list readable, and lead to it from an activity without a page', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await open(page, (b) => sevenAgentsBoard(b, 'same'), true, true, { now, eligible: false });
  await page.keyboard.press('Control+k');
  await searchBox(page).fill('Nora');
  await expect(palette(page).getByRole('option', { name: /Nora/ })).toContainText('Tous les sujets');
  await page.keyboard.press('Enter');
  const list = subjects(page);
  await expect(list.getByRole('heading', { level: 2 })).toBeFocused();
  await expect(list.getByRole('listitem')).toHaveCount(7);
  await expect(list.getByRole('listitem').filter({ hasText: 'Nora' })).toHaveText(/exécution en cours · Projet 4$/);
  await expect(list).not.toContainText('ran 1m ago');
  for (const n of [1, 2]) {
    await expect(list.getByRole('button', { name: new RegExp('Iris.*Portail.*activité ' + n) })).toHaveCount(1);
  }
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
  const list = await every(page);
  const blocked = list.getByRole('list', { name: 'En pause' }).getByRole('button', { name: /^Iris.*activité 1.*attend une décision$/ });
  await expect(blocked).toHaveCount(1);
  await blocked.click();
  await expect(await details(page)).toContainText('Terminal actif');
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(blocked).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  expect(rig.chat.blockages.calls).toEqual([]);
});

test('T1 · the list exposes terminal gaps, blocks and failed ticks without counting people', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  const rig = await open(page, b => {
    sevenAgentsBoard(b);
    b.desktop.missions[0].members[0].pane!.state = 'unreadable';
    b.desktop.missions[1].members[0].pane!.state = 'gone';
    b.desktop.agents[0].state = 'blocked';
    b.desktop.agents[1].state = 'error';
  }, true, true, { now, eligible: false, prepare: c => seedMessages(c, 9) });
  const labels = [/terminal illisible/, /terminal absent/, /bloqué/, /dernier passage en échec/];
  const list = await every(page);
  await expect(list.getByRole('listitem')).toHaveCount(7);
  for (const label of labels) await expect(list).toContainText(label);
  for (const width of [2560, 2200, 1280]) {
    await page.setViewportSize({ width, height: 1300 });
    await expect(list.getByRole('listitem')).toHaveCount(7);
    for (const label of labels) await expect(list).toContainText(label);
  }
  await page.keyboard.press('Escape');
  await expect(list).toHaveCount(0);
  await expect(source(page)).toBeFocused();
  expect(rig.chat.blockages.calls).toEqual([]);
});

test('Agent discussion follows only the chosen thread, keeps the place of a reader and stops on close', { tag: '@flow' }, async ({ page }) => {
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
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  const said = (seq: number) => log.getByText(`t0 réponse ${seq}`, { exact: true });
  await expect(said(62)).toBeVisible();
  await expect(said(61)).toHaveCount(0);
  await expect(log).not.toContainText('t1 réponse');
  expect(reads()[0].target).toEqual({ root: 'parent', thread: 't0', generation: '1'.repeat(64) });
  await fold(page).click();
  await expect(said(3)).toBeAttached();
  await expect(said(2)).toHaveCount(0);

  await log.evaluate((el) => { el.scrollTop = 600; });
  const read = said(24);
  await expect(read).toBeInViewport();
  const top = () => read.evaluate((el) => el.getBoundingClientRect().top);
  const place = await top();
  rig.chat.stream.push(event(63));
  await page.clock.fastForward(2200);
  await expect(said(63)).toBeAttached();
  expect(await top()).toBeCloseTo(place, 0);
  await log.getByRole('button', { name: 'Messages précédents' }).evaluate((el: HTMLElement) => el.click());
  await expect(said(2)).toBeAttached();
  expect(await top()).toBeCloseTo(place, 0);

  const row = subjects(page).getByRole('button', { name: /Iris · App/ });
  await page.keyboard.press('Escape');
  await expect(row, 'the list that it was opened from').toBeFocused();
  const count = reads().length;
  /** More than a full page comes while this one is closed: its middle must still be there to read. */
  rig.chat.stream.push(...Array.from({ length: 62 }, (_, i) => event(i + 64)));
  await page.clock.fastForward(6000);
  expect(reads()).toHaveLength(count);
  await page.keyboard.press('Enter');
  await expect(said(125)).toBeAttached();
  await expect(said(65)).toHaveCount(0);
  await log.getByRole('button', { name: 'Messages précédents' }).evaluate((el: HTMLElement) => el.click());
  await expect(said(65)).toBeAttached();
  await expect(said(64)).toHaveCount(1);

  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(title(page)).toHaveText('Iris · Docs');
  const finalCount = reads().length;
  await page.clock.fastForward(6000);
  expect(reads()).toHaveLength(finalCount);
  expect(calls.some(c => c['agent-message'])).toBe(false);
});

for (const [width, height] of [[1680, 910], [900, 420]])
  test(`A long message to an agent keeps its button in view and what is read in its place, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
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
    const last = log.getByText('Réponse 29', { exact: true });
    await expect(last).toBeVisible();
    const top = () => last.evaluate((el) => el.getBoundingClientRect().top);
    // Safari does not put back by itself what a scroller loses.
    await page.addStyleTag({ content: '* { overflow-anchor: none }' });
    const input = detail.getByRole('textbox', { name: 'Message direct à Iris' });
    /** Its last words and the field fit in any window. The page scrolls once its work is unfolded. */
    for (const unfolded of [false, true]) {
      await input.fill('');
      if (unfolded) await fold(page).click();
      await last.scrollIntoViewIfNeeded();
      const place = await top();
      await input.click();
      await page.keyboard.type('Vérifie les droits d’export.');
      // Key by key: each one measures the field again, and a new line brings the button back.
      for (const line of ['Préviens-moi', 'quand le correctif', 'est prêt.']) {
        await page.keyboard.press('Shift+Enter');
        await page.keyboard.type(line);
        await expect(detail.getByRole('button', { name: 'Envoyer à Iris' })).toBeInViewport({ ratio: 1 });
        /** Nothing is pinned in a low window: a page that scrolls goes up there by the line that the button needs. */
        if (unfolded && height < 480) await expect(last).toBeInViewport({ ratio: 1 });
        else expect(await top(), 'a line typed moves nothing that is read: there is no correction to wait for').toBe(place);
      }
    }
  });

for (const width of [1680, 900])
  test(`A draft comes back with its page, at the height of its text, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 910 });
    const rig = await open(page, (b) => {
      sevenAgentsBoard(b, 'wait');
      Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
      b.desktop.missions[0].members[0].privateRoot = 'parent';
    }, true, true, { now });
    await discuss(page, /Iris · App/);
    const input = page.getByRole('textbox', { name: 'Message direct à Iris' });
    const draft = 'Vérifie les droits d’export.\nPréviens-moi\nquand le correctif\nest prêt.';
    await input.fill(draft);
    const height = (await input.boundingBox())!.height;
    expect(height).toBeGreaterThan(90);
    const places = {
      'another space': [() => page.keyboard.press('p'), () => page.keyboard.press('1')],
      'a list over it': [() => searches(page, 'Tous les sujets'), () => page.keyboard.press('Escape')],
    } as const;
    // Out of the field, whose keys are text.
    await page.keyboard.press('Escape');
    for (const [place, [hide, show]] of Object.entries(places)) {
      await hide();
      await expect(input, place).toBeHidden();
      // The discussion leaves with the link, and comes back with it.
      const lost = page.getByRole('button', { name: /^Source Fleet : .*hors connexion/, includeHidden: true });
      rig.state.offline = true;
      await poll(page);
      await expect(lost, place).toHaveCount(1);
      rig.state.offline = false;
      await poll(page);
      await expect(lost, place).toHaveCount(0);
      await expect(input, place).toBeHidden();
      await show();
      await expect(input, place).toHaveValue(draft);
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
  await expect(detail).toContainText('Aucun message de l’agent pour le moment.');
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

test('An agent without a private thread has no field, and nothing private is read for it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.setViewportSize({ width: 1680, height: 910 });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  const calls = journal(rig.chat);
  await discuss(page, /Iris · Docs/);
  await expect(pane(page)).toContainText('Discussion indisponible pour ce fil sur cet hôte.');
  await expect(pane(page).getByRole('textbox')).toHaveCount(0);
  await expect(pane(page).getByRole('button', { name: /^Écrire à l’agent/ })).toHaveCount(0);
  await page.clock.fastForward(2500);
  expect(calls.filter(c => (c['agent-history'] ?? c['agent-stream'])?.target?.thread === 't1')).toEqual([]);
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
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  await expect(log.getByRole('article')).toHaveText([/Consigne 21.*Répondu/, /Terminé/]);
  await fold(page).click();
  const first = log.getByRole('article').filter({ has: page.getByText('Consigne 1', { exact: true }) });
  await expect(first).toHaveCount(0);
  await log.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(first).toContainText('En file · l’agent finit d’abord son travail');
  /** Each round reads the newest page, then the older one that holds what is still pending. */
  const round = [undefined, 2];
  await expect.poll(cursors).toEqual([...round, ...round]);
  rig.chat.direct[0].received = now;
  await page.clock.fastForward(2500);
  await expect(first).toContainText('Remis à l’agent');
  expect(cursors()).toEqual([...round, ...round, ...round]);
  Object.assign(rig.chat.direct[0], { answered: now + 1000, reply: 'Réponse tardive' });
  await page.clock.fastForward(2500);
  await expect(first).toContainText('Répondu');
  await expect(log.getByText('Réponse tardive', { exact: true })).toHaveCount(1);
  const reads = cursors().length;
  await page.clock.fastForward(2500);
  await expect.poll(() => cursors().slice(reads)).toEqual([undefined]);
  expect(calls.some(c => c['agent-message'])).toBe(false);
});

test('A pause of Fleet ends the wait for older messages, which come once it is over', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  let paused = false;
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
    b.paused = paused;
  }, true, true, { now });
  for (let seq = 1; seq <= 21; seq++) {
    const sent = now - (22 - seq) * 1000;
    rig.chat.direct.push({
      mission: 'parent', thread: 't0', generation: '1'.repeat(64), operation: 'op' + seq,
      seq, sent, message: 'Consigne ' + seq, received: sent, answered: sent + 100, reply: 'Terminé',
    });
  }
  await discuss(page, /Iris · App/);
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  await fold(page).click();
  const lost = rig.holdRequest('agent-history');
  await log.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(log.locator('button[data-waiting]')).toHaveAccessibleName('Lecture…');
  paused = true;
  await poll(page);
  await expect(log.locator('button[data-waiting]')).toHaveCount(0);
  await expect(log.getByRole('button', { name: 'Messages précédents' })).toBeDisabled();
  lost.release('timeout');
  paused = false;
  await poll(page);
  await expect(log.getByText('Consigne 1', { exact: true })).toHaveCount(1);
});

test('A message leaves while the messages before it are read, and they come after', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1680, height: 910 });
  const rig = await open(page, b => {
    sevenAgentsBoard(b, 'wait');
    Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
    b.desktop.missions[0].members[0].privateRoot = 'parent';
  }, true, true, { now });
  for (let seq = 1; seq <= 21; seq++) {
    const sent = now - (22 - seq) * 1000;
    rig.chat.direct.push({
      mission: 'parent', thread: 't0', generation: '1'.repeat(64), operation: 'op' + seq,
      seq, sent, message: 'Consigne ' + seq, received: sent, answered: sent + 100, reply: 'Terminé',
    });
  }
  await discuss(page, /Iris · App/);
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  await fold(page).click();
  const before = rig.holdRequest('agent-history');
  await log.getByRole('button', { name: 'Messages précédents' }).click();
  await expect(log.locator('button[data-waiting]')).toHaveAccessibleName('Lecture…');
  const box = pane(page).getByRole('textbox', { name: 'Message direct à Iris' });
  await box.fill('Et la suite ?');
  await expect(pane(page).getByRole('button', { name: 'Envoyer à Iris' })).toBeEnabled();
  await box.press('Enter');
  await expect.poll(() => rig.chat.direct.map(({ message }) => message)).toContain('Et la suite ?');
  await expect(box).toHaveValue('');
  const sent = log.getByText('Et la suite ?', { exact: true });
  await expect(sent).toBeInViewport({ ratio: 1 });
  before.pass();
  await expect(log.getByText('Consigne 1', { exact: true })).toHaveCount(1);
  await expect(sent).toBeInViewport({ ratio: 1 });
  expect(rig.chat.direct).toHaveLength(22);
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
  await expect(dialog).toContainText('Je teste les raccourcis.');
  await expect(dialog).not.toContainText('Et le clavier ?');
  await fold(page).click();
  await expect(dialog).toContainText(/Iris · App → Maud.*As-tu une capture \?.*Maud → Iris · App.*Oui, la voici\..*Dans son terminal.*Et le clavier \?/s);
  await expect(dialog).not.toContainText('Activité technique');
  const box=dialog.getByRole('textbox',{name:'Message direct à Iris'});
  await expect(box).toHaveJSProperty('spellcheck', false);
  await expect(box).toHaveAttribute('autocorrect', 'off');
  const send = dialog.getByRole('button', { name: 'Envoyer à Iris' });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(send).toBeInViewport({ ratio: 1 });
  await page.setViewportSize({ width: 1680, height: 910 });
  await expect(send).toBeInViewport({ ratio: 1 });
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
  await expect(dialog).toContainText('Envoi à vérifier');
  expect(rig.chat.direct).toHaveLength(1);
  expect(rig.chat.direct[0]).toMatchObject({thread:'t0',generation:'1'.repeat(64),mission:'parent',message:'Vérifie aussi\nle focus'});
  rig.chat.state.failAck=false;
  await dialog.getByRole('button',{name:'Vérifier le reçu'}).click();
  await expect(dialog).toContainText('En file');
  delayed.release('timeout');
  await expect(box).toHaveValue('');
  rig.chat.direct[0].received=now+1000;
  await page.clock.fastForward(2500);
  await expect(dialog).toContainText('Remis à l’agent');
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

test('Agent discussion shows the last text whole as Markdown, over the fold of the brief and the terminal steps', { tag: '@component' }, async ({ page }) => {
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
  const last = log.locator('[data-target=top]');
  await expect(last).toHaveText('Formulaire corrigé.');
  await expect(last.locator('strong', { hasText: 'corrigé' })).toBeVisible();
  await expect(log.getByRole('article')).toHaveCount(0);
  await expect(fold(page)).toHaveAttribute('aria-expanded', 'false');
  await fold(page).click();
  await expect(log.getByRole('article')).toHaveCount(3);
  const brief = log.getByRole('article').first();
  await expect(brief).toContainText('Mission');
  await expect(brief.getByRole('heading', { name: 'Objectif' })).toBeVisible();
  await expect(brief.locator('strong', { hasText: 'le formulaire' })).toBeVisible();
  for (const step of ['12 passed', 'git status']) {
    await expect(log.getByRole('article').filter({ hasText: step })).toContainText('Dans son terminal');
    await expect(log.getByText(step)).toBeVisible();
  }
  const tops = await log.locator('article, [data-target=top]').evaluateAll((rows) => rows.map((row) => row.getBoundingClientRect().top));
  expect(tops).toEqual([...tops].sort((a, b) => a - b));
});

test('A long mission shows its first lines, and what its agent announced is in its details', { tag: '@component' }, async ({ page }) => {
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
  const log = pane(page).getByRole('region', { name: 'Conversation de l’agent' });
  await expect(log.locator('[data-target=top]')).toHaveText(/^Je relance les tests\.\s*Puis la revue\.$/);
  await fold(page).click();
  await expect(log.getByText('Consigne ligne 1', { exact: true })).toBeVisible();
  await expect(log.getByText('Consigne ligne 12', { exact: true })).not.toBeInViewport();
  // The fold holds whole lines: no slice of the next one shows above the button.
  const lines = await log.getByText('Consigne ligne 1', { exact: true }).evaluate((line) => {
    let box = line.parentElement!;
    while (getComputedStyle(box).overflowY !== 'hidden') box = box.parentElement!;
    return box.clientHeight / parseFloat(getComputedStyle(line).lineHeight);
  });
  expect(lines).toBe(3);
  const more = log.getByRole('button', { name: 'Voir la consigne complète' });
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await more.click();
  await expect(log.getByRole('button', { name: 'Réduire' })).toHaveAttribute('aria-expanded', 'true');
  await expect(log.getByText('Consigne ligne 12', { exact: true })).toBeVisible();
  const facts = await details(page);
  await expect(facts).toContainText('Phase annoncée · Tests');
  await expect(facts).toContainText(/Dernier outil observé · Bash \(.*\d\d:\d\d\)/);
  await expect(facts).toContainText('Prochaine étape · Contrôler App');
  // Empty-state cards give way to one compact line; real cards stay.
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
  const list = await every(page);
  const opener = list.getByRole('button', { name: /Iris · App/ });
  const rest = await box(pane(page));
  const reading = await box(page.getByRole('main'));
  // Five parts for the conversation, six for what is read beside it, four for the list, from the bar to the bottom.
  expect(rest.x).toBeCloseTo((2560 * 5) / 15, 0);
  expect(rest.x + rest.width).toBeCloseTo((2560 * 11) / 15, 0);
  expect(rest.y + rest.height).toBeCloseTo(1440, 0);
  expect(reading.x + reading.width).toBeCloseTo(rest.x, 0);
  expect((await box(list)).x).toBeCloseTo((2560 * 11) / 15, 0);
  await expect(title(page)).toHaveText('Iris · Docs');

  await opener.click();
  await expect(title(page)).toHaveText('Iris · App');
  expect(await box(pane(page))).toEqual(rest);
  expect(await box(page.getByRole('main'))).toEqual(reading);
  await expect(page.getByRole('separator', { name: /^Largeur/ })).toHaveCount(2);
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
  const back = page.getByRole('button', { name: 'Retour', exact: true });
  await back.click();
  await expect(opener).toBeFocused();
  await list.getByRole('button', { name: /Iris · Docs/ }).click();
  await expect(title(page)).toHaveText('Iris · Docs');
  await expect(title(page)).toBeFocused();
  await expect(list).toHaveCount(0);
  await back.click();
  await expect(pane(page)).toHaveCount(0);
  await back.click();
  await expect(list).toHaveCount(0);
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
