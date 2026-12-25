import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, list, name } from './beside';
import { sessions } from './blockages';
import { personal } from './personal';
import { entries } from './queue';
import { about, faint, filled, find, menu, open, raw, request, reviewChoices, shapes, stopped, tinted, unmarked } from './rig';
import type { Member, Reading, WorkActivity } from '../src/desktop';
import type { ReturnPage } from '../src/dialogue';

// A Tuesday, 10:00 in Paris.
const now = Date.parse('2026-12-15T09:00:00Z');
const ago = (minutes: number) => new Date(now - minutes * 60_000).toISOString();
test.use({ timezoneId: 'Europe/Paris', viewport: { width: 2560, height: 1440 } });

const subjects = (page: Page) => page.getByRole('dialog', { name: 'Activités observées' });
const palette = (page: Page) => page.getByRole('dialog', { name: 'Rechercher' });
const details = (page: Page) => page.getByRole('dialog', { name: 'État et liens' });
const pulls = (page: Page) => page.locator('[data-part=personal-desk]');
/** Beside its name, in the head of its page. */
const state = (page: Page) => name(page).locator('+ p');
const row = (where: Locator, agent: string) => where.getByRole('listitem').filter({ hasText: agent });

/** A block of « Détails ». */
const block = (page: Page, title: string) =>
  details(page).locator('section').filter({ has: page.getByRole('heading', { name: title, exact: true }) });

/** What an agent announced three days ago: the daemon keeps it for as long as the session. */
const announced = (phase: WorkActivity['phase'], nextStep = ''): WorkActivity =>
  ({ phase, nextStep, correction: null, observed: now - 3 * 86_400_000, dependencies: [] });
const stalled = { tool: 'Bash', at: ago(14), stalled: true };

/** What each agent wrote about itself. No screen says it in place of the present fact. */
const note = 'CI au vert, prête à fusionner';
const signals = ` · last tool Bash 2m ago · note: ${note} (3m ago)`;
const asker = 'web/prd-1234-export-csv';

/** Threads as the daemon sends them: named by their slug, each at a fact of `board/topic.rs`. */
const threads: [slug: string, base: string, over?: Partial<Member>][] = [
  ['prd-1234-export-csv', 'Answer question', { state: 'blocked', fact: 'le chief décide' + signals }],
  [
    'portail-42-ci',
    '#42 · Checks failed',
    { stage: 'checks', pr: { number: 42, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/42' } },
  ],
  [
    // Its checks run, and nobody watches them.
    'prd-77-keep-the-filters-of-the-list-on-return',
    '#77 · Checks running',
    {
      stage: 'checks',
      fact: `#77 · Checks running · stalled 14 min · last tool Bash · note: ${note} (3m ago)`,
      activity: stalled,
      pr: { number: 77, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/77' },
    },
  ],
  ['nightly-audit', 'Working'],
  [
    'prd-90-tidy-the-menu',
    'Draft PR #90',
    { pr: { number: 90, state: 'OPEN', url: 'https://github.com/atelier/portail/pull/90' } },
  ],
];
/** The same threads, as the owner reads them. */
const said = [
  ['Export csv', 'Attend ta réponse'],
  ['Affiner les droits', 'CI en échec'],
  ['Keep the filters of the list on…', 'Sans activité depuis 14 min'],
  ['Nightly audit', 'En cours'],
  ['Tidy the menu', 'PR en brouillon'],
] as const;

function fleet(b: Reading, { late = false, older = false } = {}) {
  const [mission] = b.desktop.missions;
  Object.assign(b.desktop, { agents: [], agentDialogue: true, agentSend: true, agentStream: true });
  b.desktop.missions = threads.map(([slug, base, over], i) => ({
    ...mission,
    id: 'thread:t' + i,
    name: slug,
    decisions: [],
    members: [
      {
        ...mission.members[0],
        id: 't' + i,
        slug,
        project: 'web',
        session: 's' + i,
        privateRoot: 'parent',
        generation: String(i + 1).repeat(64),
        state: 'working',
        stage: 'progress',
        base: older ? undefined : base,
        fact: base + signals,
        note,
        pane: { agent: null, harness: 'claude', state: 'working' },
        ...over,
      },
    ],
  }));
  b.needsYou.questions.items[0].asker = asker;
  b.sources = [{ name: 'github', readAt: ago(late ? 110 : 1), stale: late }];
  Object.assign(b.prs!.groups![0].items[0], { fact: 'Checks failed: build', updatedAt: '2026-12-14T18:12:00Z' });
}

type Chat = Awaited<ReturnType<typeof open>>['chat'];

/** The app on this day. The first question is the one of `Export csv`. */
const day = (page: Page, adjust: (board: Reading) => void = fleet, prepare?: (chat: Chat) => void) =>
  open(page, adjust, true, true, {
    now,
    eligible: false,
    prepare: (chat) => {
      Object.assign(chat.decisions.item, { asker, thread: 't0' });
      prepare?.(chat);
    },
  });

/** Opens the search on these words. */
async function look(page: Page, words: string) {
  await page.keyboard.press('Control+k');
  await palette(page).getByRole('searchbox').fill(words);
}

for (const older of [false, true])
  test(`AC-5 · every screen says what an agent is at now, never its note, older daemon: ${older}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, (b) => fleet(b, { older }));
    for (const [agent, fact] of said) await expect(row(list(page), agent)).toHaveText(new RegExp('^' + agent + fact));
    await expect(list(page)).not.toContainText(note);

    await list(page).getByRole('button', { name: 'Toute la liste' }).click();
    for (const [agent, fact] of said) await expect(row(subjects(page), agent)).toHaveText(new RegExp('^' + agent + fact));
    await expect(subjects(page)).not.toContainText(note);
    await page.keyboard.press('Escape');

    // The search finds an agent by its whole name, its ticket included.
    for (const [i, [agent, fact]] of said.entries()) {
      await look(page, threads[i][0]);
      const found = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option');
      await expect(found).toHaveCount(1);
      await expect(found).toContainText(agent);
      await expect(found).toContainText(fact);
      await expect(palette(page)).not.toContainText(note);
      await page.keyboard.press('Escape');
    }

    const [[asks], ...others] = said;
    await expect(name(page)).toHaveText(asks);
    await expect(state(page), 'its question is in the first column').toHaveCount(0);
    for (const [agent, fact] of others) {
      await list(page).getByRole('button', { name: agent }).click();
      await expect(name(page)).toHaveText(agent);
      await expect(state(page)).toHaveText(fact);
      await expect(beside(page)).not.toContainText(note);
    }
  });

test('A name is short where it is read, and whole in its tooltip and in « Détails »', { tag: '@flow' }, async ({ page }) => {
  await day(page, fleet, (chat) => {
    chat.decisions.flags.context = { deadline: now + 26 * 3_600_000 };
  });
  await expect(request(page)).toContainText('Export csv te demande, avant le 16 déc., 12:00\u00a0:');
  await expect(request(page).getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-1234');
  await expect(name(page)).toHaveAttribute('title', 'Export csv · PRD-1234 · web');
  for (const [agent, whole] of [
    ['Export csv', 'Export csv · PRD-1234'],
    ['Affiner les droits', 'Affiner les droits · portail-42-ci'],
    ['Keep the filters of the list on…', 'Keep the filters of the list on return · PRD-77'],
    ['Nightly audit', 'nightly-audit'],
  ])
    await expect(list(page).getByRole('button', { name: agent })).toHaveAttribute('title', whole);

  await list(page).getByRole('button', { name: /^Keep the filters/ }).click();
  await expect(name(page)).toHaveText('Keep the filters of the list on…');
  await expect(name(page)).toHaveAttribute('title', 'Keep the filters of the list on return · PRD-77 · web');
  await expect(beside(page)).toHaveAccessibleName('Discussion · Keep the filters of the list on…');
  await beside(page).getByRole('button', { name: 'Détails' }).click();
  await expect(details(page)).toContainText('Keep the filters of the list on return · PRD-77 · web');
});

test('Two agents that would read the same have their whole names, although one alone waits', { tag: '@flow' }, async ({ page }) => {
  await day(page, (b) => {
    fleet(b);
    const mission = b.desktop.missions[3];
    mission.name = mission.members[0].slug = 'prd-7-export-csv';
  });
  await expect(request(page)).toContainText('Export csv · PRD-1234 te demande\u00a0:');
  await expect(name(page)).toHaveText('Export csv · PRD-1234');
  for (const [agent, fact] of [['Export csv · PRD-1234', 'Attend ta réponse'], ['Export csv · PRD-7', 'En cours']])
    await expect(row(list(page), agent)).toHaveText(new RegExp(`^${agent}${fact}web$`));
  await list(page).getByRole('button', { name: 'Export csv · PRD-7' }).click();
  await expect(name(page)).toHaveText('Export csv · PRD-7');
});

test('The page of an agent has its project when another one has the same whole name', { tag: '@flow' }, async ({ page }) => {
  await day(page, (b) => {
    fleet(b);
    Object.assign(b.desktop.missions[3].members[0], { slug: 'prd-90-tidy-the-menu', project: 'api' });
  });
  /** Who the owner writes to, in the discussion of this page. */
  const written = async (agent: string) => {
    await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
    await expect(beside(page).getByRole('heading', { name: 'Discussion avec ' })).toHaveText('Discussion avec ' + agent);
    await beside(page).getByRole('textbox', { name: 'Message direct à ' + agent, exact: true }).fill('Où en es-tu ?');
    await expect(beside(page).getByRole('button', { name: 'Envoyer à ' + agent, exact: true })).toBeEnabled();
  };
  await list(page).getByRole('button', { name: 'Tidy the menu · api' }).click();
  await expect(name(page)).toHaveText('Tidy the menu · PRD-90 · api');
  await written('Tidy the menu · PRD-90 · api');
  await list(page).getByRole('button', { name: 'Affiner les droits' }).click();
  await expect(name(page)).toHaveText('Affiner les droits');
  await written('Affiner les droits');
});

test('No screen lists the conversations of the missions: their names have no project', { tag: '@flow' }, async ({ page }) => {
  await day(page);
  await expect(request(page)).toBeVisible();
  await expect(page.getByText('Historique des missions')).toHaveCount(0);
});

test('Two agents that would read the same are told apart when they wait for one answer', { tag: '@flow' }, async ({ page }) => {
  await day(page, fleet, (chat) => {
    Object.assign(chat.decisions.item, { asker: 'web/prd-7-interface', thread: 't9' });
    chat.decisions.flags.context = { waiting: ['t0'], cost: 'Les deux écrans suivront.' };
  });
  await expect(request(page)).toContainText('Interface · PRD-7 te demande\u00a0:');
  await expect(request(page)).toContainText('Interface attend aussi ta réponse.');
  await expect(name(page)).toHaveText('Interface · PRD-7');
});

test('Who works is named as in the list, and whole in its tooltip', { tag: '@flow' }, async ({ page }) => {
  // Without the third column.
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, (b) => {
    fleet(b);
    b.needsYou.questions = { items: [], more: 0 };
  }, true, true, { now });
  const line = page.locator('[data-part=at-work]');
  await expect(line).toHaveText('Affiner les droits, Nightly audit et Tidy the menu travaillent.');
  for (const [agent, whole] of [['Affiner les droits', 'Affiner les droits · portail-42-ci'], ['Tidy the menu', 'Tidy the menu · PRD-90']])
    await expect(line.getByRole('button', { name: agent })).toHaveAttribute('title', whole);
});

test('Two agents of one name are two at work, each with its project', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, (b) => {
    fleet(b);
    b.needsYou.questions = { items: [], more: 0 };
    Object.assign(b.desktop.missions[3].members[0], { slug: 'prd-90-tidy-the-menu', project: 'api' });
  }, true, true, { now });
  await expect(page.locator('[data-part=at-work]')).toHaveText('Affiner les droits, Tidy the menu · api et Tidy the menu · web travaillent.');
});

test('The dot of a request stays beside the first line of a long name', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  // Longer than a line of this page in the narrowest font of a system.
  const slug = 'prd-77-keep-the-filters-of-the-list-on-return-from-another-space-or-from-another-source';
  await day(page, (b) => {
    fleet(b);
    b.desktop.missions[2].members[0].slug = slug;
    b.desktop.missions[3].members[0].slug = 'prd-78-keep-the-filters-of-the-list-on-reload';
  }, (chat) => {
    Object.assign(chat.decisions.item, { asker: 'web/' + slug, thread: 't2' });
  });
  const from = request(page).locator('[data-part=request-from]');
  const opens = from.getByRole('button', { name: 'Keep the filters of the list on return from another space or from another source · PRD-77' });
  const lines = await opens.evaluate((el) => {
    const range = document.createRange();
    range.selectNodeContents(el);
    return [...range.getClientRects()].map(({ x, top, bottom }) => ({ x, top, bottom }));
  });
  expect(lines.length).toBeGreaterThan(1);
  const dot = (await from.locator('[data-part=dot]').boundingBox())!;
  expect(dot.y).toBeGreaterThan(lines[0].top);
  expect(dot.y + dot.height).toBeLessThan(lines[0].bottom);
  expect(dot.x + dot.width).toBeLessThan(lines[0].x);
  const [name, line] = [(await opens.boundingBox())!, (await from.boundingBox())!];
  expect(name.x + name.width, 'the end of the name').toBeLessThan(line.x + line.width + 1);
});

test('The name of an agent stays when its PR is merged and leaves Mes PR', { tag: '@flow' }, async ({ page }) => {
  let merged = false;
  const { refresh } = await day(page, (b) => {
    fleet(b);
    const [member] = b.desktop.missions[1].members;
    member.pr = { ...member.pr!, title: 'feat(acces): affiner les droits' };
    if (!merged) return;
    Object.assign(member, { stage: 'progress', base: 'Finishing after merge', fact: 'Finishing after merge' });
    member.pr.state = 'MERGED';
    for (const group of b.prs!.groups!) group.items = [];
  });
  const agent = row(list(page), 'Affiner les droits');
  await expect(agent).toHaveText(/^Affiner les droitsCI en échec/);
  await agent.getByRole('button').first().click();
  merged = true;
  await refresh();
  await expect(agent).toHaveText(/^Affiner les droitsPR fusionnée, l’agent termine/);
  await expect(name(page)).toHaveText('Affiner les droits');
  await expect(state(page)).toHaveText('PR fusionnée, l’agent termine');
  await expect(page.getByText('PR 42'), 'the title of its section alone').toHaveCount(1);
});

for (const [phase, label] of [['tests', 'Tests'], ['waiting', 'En attente']] as const)
  test(`What an agent announced on a date that does not hold is in its details alone, with a warning: ${phase}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, (b) => {
      fleet(b);
      // One minute after the reading.
      b.desktop.missions[3].members[0].work = { ...announced(phase, 'La réponse de Nora'), observed: now + 60_000 };
    });
    const agent = 'Nightly audit';
    await expect(row(list(page), agent)).toHaveText(`${agent}En courswebHorodatage de l’annonce non vérifié.`);
    await list(page).getByRole('button', { name: agent }).click();
    await beside(page).getByRole('button', { name: 'Détails' }).click();
    const said = block(page, 'Déclaration de l’agent');
    for (const words of ['Phase annoncée · ' + label, 'La réponse de Nora', 'Horodatage de l’annonce non vérifié.'])
      await expect(said).toContainText(words);
    await page.keyboard.press('Escape');
    // On one page, what it does now stands above its messages.
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(beside(page).getByRole('region', { name: 'Maintenant' })).toHaveText('MaintenantEn cours');
  });

test('A silent agent says so beside its failure, although it announced that it waits', { tag: '@flow' }, async ({ page }) => {
  await day(page, (b) => {
    fleet(b);
    Object.assign(b.desktop.missions[1].members[0], { activity: stalled, work: announced('waiting') });
    // Its thread waits for the Chief, so its silence is not what its terminal says first.
    Object.assign(b.desktop.missions[3].members[0], { activity: stalled, state: 'blocked', base: 'le chief décide' });
  });
  const agent = 'Affiner les droits';
  const silence = 'Sans activité depuis 14 min';
  const more = `${silence} · Phase annoncée · En attente`;
  await expect(row(list(page), agent)).toHaveText(new RegExp(`^${agent}CI en échecweb · ${more}`));
  await look(page, agent);
  await expect(palette(page).getByRole('group', { name: 'Agents' }).getByRole('option')).toContainText('CI en échec · ' + more);
  await page.keyboard.press('Escape');

  for (const [who, said, terminal] of [
    [agent, 'CI en échec · ' + silence, silence],
    ['Nightly audit', silence, 'Fil bloqué'],
  ]) {
    await list(page).getByRole('button', { name: who }).click();
    await expect(state(page)).toHaveText(said);
    await beside(page).getByRole('button', { name: 'Détails' }).click();
    await expect(block(page, 'État du terminal')).toContainText(terminal);
    await expect(block(page, 'État du terminal')).toContainText(silence);
    await page.keyboard.press('Escape');
  }
  await list(page).getByRole('button', { name: agent }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(beside(page).getByRole('region', { name: 'Maintenant' })).toContainText(`CI en échec· ${silence}· Phase annoncée · En attente`);
});

for (const [phase, label] of [['tests', 'Tests'], ['waiting', 'En attente']] as const)
  test(`What Fleet sees comes first, and the phase that an agent announced stands beside it: ${phase}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, (b) => {
      fleet(b);
      b.desktop.missions[3].members[0].work = announced(phase, 'La réponse de Nora');
    });
    const agent = 'Nightly audit';
    const phases = `Phase annoncée · ${label}`;
    const line = row(list(page), agent);
    const once = async (where: Locator) => expect((await where.innerText()).split(label)).toHaveLength(2);
    await expect(line).toHaveText(new RegExp(`^${agent}En coursweb · ${phases}.*La réponse de Nora$`));
    await once(line);
    // Orange is for what waits for the owner.
    await expect(line.locator('[data-part=dot]')).toHaveClass(/bg-success/);

    await look(page, label);
    const found = palette(page).getByRole('group', { name: 'Agents' }).getByRole('option');
    await expect(found).toContainText(`${agent}web · En cours · ${phases}`);
    await once(found);
    await page.keyboard.press('Escape');

    await line.getByRole('button').first().click();
    await expect(state(page)).toHaveText('En cours');
    await beside(page).getByRole('button', { name: 'Détails' }).click();
    await expect(block(page, 'État du terminal')).toContainText('En cours');
    await expect(block(page, 'État du terminal')).not.toContainText(label);
    await expect(block(page, 'Déclaration de l’agent')).toContainText(phases);
    await page.keyboard.press('Escape');

    rig.state.offline = true;
    await rig.refresh();
    await expect(line).toHaveText(new RegExp(`^${agent}Actif au relevéweb · ${phases}`));
    rig.state.offline = false;
    await rig.refresh();
    await page.setViewportSize({ width: 390, height: 844 });
    const summary = beside(page).getByRole('region', { name: 'Maintenant' });
    await expect(summary).toContainText(`En cours· ${phases}`);
    await once(summary);
  });

test('A blocked agent has its name where the daemon only knows the id of its thread', { tag: '@flow' }, async ({ page }) => {
  await day(
    page,
    (b) => {
      fleet(b);
      b.needsYou.questions = { items: [], more: 0 };
      b.needsYou.blocked = { items: [{ name: 't0' }], more: 0 };
    },
    (chat) => {
      chat.blockages.enabled = true;
      chat.blockages.sessions = sessions('t0', now - 26 * 3_600_000, 'blocked');
    },
  );
  await expect(request(page)).toContainText('Export csv, à vérifier\u00a0:');
  await expect(request(page).getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-1234');
  await request(page).getByRole('button', { name: 'Voir les agents bloqués' }).click();
  const blocked = page.getByRole('dialog', { name: 'Agents bloqués' }).locator('[data-reference]');
  await expect(blocked).toContainText('Export csv');
  await expect(blocked).toContainText('Vu à 10:00');
  await expect(blocked).toContainText('Session ouverte hier, 08:00');
});

test('An alert of Fleet has the short name of its agent, in the request, in the search and in a message', { tag: '@flow' }, async ({ page }) => {
  await open(page, (b) => {
    fleet(b);
    const [first, second] = b.needsYou.questions.items;
    const text =
      'Watchdog: prd-1234-export-csv (abc) needs attention. Nothing moves. Inspect its task and current session before deciding how to continue.';
    b.needsYou.questions.items = [{ ...first, text, actionable: false, options: [], recommended: undefined }, second];
    // A sentence that ends with a cut name has the sign of its end already.
    second.asker = 'web/prd-77-keep-the-filters-of-the-list-on-return';
  }, true, true, { now });
  const title = 'Activité de l’agent à vérifier';
  await expect(request(page)).toContainText('Export csv, à vérifier\u00a0:' + title);
  await expect(request(page).locator('[data-part=request-acts]')).toContainText(/Ensuite\u00a0: Keep the filters of the list on…$/);

  await look(page, 'watchdog');
  const found = palette(page).getByRole('group', { name: 'Décisions' }).getByRole('option').first();
  await expect(found).toContainText(`${title} · Export csv`);
  await expect(found).not.toContainText('PRD-1234');
  await page.keyboard.press('Escape');

  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await expect(about(page)).toHaveText(`À propos de « ${title} »`);
});

test('An answer that is sent keeps the short name of who asked', { tag: '@flow' }, async ({ page }) => {
  const [[slug]] = threads;
  await day(page, fleet, (chat) => {
    // The receipt signs with the slug alone.
    Object.assign(chat.decisions.item, { asker: slug, thread: 't2' });
    chat.queue.enabled = true;
    chat.queue.items = entries('unknown', 1, now, 'u').map((item) => ({ ...item, subject: slug }));
  });
  await (await reviewChoices(page)).getByRole('button', { name: /^Envoyer/ }).click();
  const answered = page.locator('[data-part=answered]').filter({ hasText: 'Griser le bouton Exporter' });
  await expect(answered).toContainText('Export csv te demande\u00a0: ');
  await expect(answered).not.toContainText(slug);

  await find(page, 'Toutes les demandes');
  const queue = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await expect(queue.locator('[data-reference]')).toContainText('portail · Export csv');
  await queue.locator('[data-reference]').click();
  await expect(queue.getByRole('definition').first()).toHaveText('portail · Export csv · PRD-1234');
});

test('A decision that does not say who asks is told as the one of an agent, before and after its answer', { tag: '@flow' }, async ({ page }) => {
  const failures: string[] = [];
  page.on('pageerror', (error) => failures.push(error.message));
  await day(page, fleet, (chat) => void Object.assign(chat.decisions.item, { asker: null }));
  await expect(request(page)).toContainText('Un agent te demande');
  await expect(request(page)).not.toContainText('Export csv');
  await (await reviewChoices(page)).getByRole('button', { name: /^Envoyer/ }).click();
  await expect(page.locator('[data-part=answered]').filter({ hasText: 'Griser le bouton Exporter' })).toContainText('Un agent te demande\u00a0: ');
  expect(failures).toEqual([]);
});

test('A board that outlives its day writes its dates whole, on every line that gives one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, (b) => { fleet(b, { late: true }); personal(b); });
  rig.state.offline = true;
  const read = async (since: string, listed: string, fact: string) => {
    await rig.refresh();
    await expect(stopped(page).first()).toContainText(`Hors connexion ${since}.`);
    await expect(list(page)).toContainText(`Dernier relevé · ${listed} (hors ligne)`);
    const agent = row(list(page), 'Affiner les droits');
    await expect(agent).toContainText(fact);
    await agent.getByText('#42', { exact: true }).hover();
    await expect(page.getByRole('tooltip')).toContainText(fact);
    await page.mouse.move(0, 0);
    await expect(page.getByRole('tooltip')).toHaveCount(0);
  };
  await read('depuis 10:00', '10:00', 'CI en échec à 08:10');
  // The night goes by, and the link does not come back.
  await page.clock.setSystemTime(now + 22 * 3_600_000);
  await read('depuis hier, 10:00', '15 déc., 10:00', 'CI en échec le 15 déc., 08:10');
  await expect((await menu(page)).getByRole('menuitem', { name: /^Actualiser/ })).toContainText('relevé d’hier, 10:00');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await page.getByRole('main').focus();
  await page.keyboard.press('p');
  await expect(pulls(page).getByRole('button', { name: /Affiner les droits/ })).toContainText('14 déc., 19:12');
});

test('A sentence that ends with a day has one point', { tag: '@flow' }, async ({ page }) => {
  const at = '2026-12-03T13:05:00Z';
  await day(
    page,
    (b) => void (b.sources = [{ name: 'github', readAt: at, stale: true }]),
    (chat) => {
      chat.state.decided = {
        proposals: 0,
        items: [{ id: 'q1', at, by: 'chief', thread: null, asker: 'export-csv', question: 'On garde l’ancien format ?', answer: 'Non.', why: null }],
      };
      // More news than one reading gives, all of this day.
      chat.reads.set('feed', 1095);
      const { handle } = chat;
      chat.handle = ((q: Parameters<typeof handle>[0]) => {
        const reply = handle(q) as { page?: ReturnPage };
        for (const { facts } of reply.page?.groups ?? []) for (const fact of facts) fact.at = at;
        return reply;
      }) as unknown as typeof handle;
    },
  );
  await expect(page.getByText('GitHub ne répond plus depuis le 3 déc. L’état des PR peut dater.')).toBeVisible();
  const back = page.locator('[data-part=return]');
  await back.locator('summary').click();
  await expect(back.locator('[data-part=return-range]')).toHaveText('20 premiers faits sur 21 · jusqu’au 3 déc. Lu ne couvre que ces faits.');
  await page.getByRole('button', { name: 'une question', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Tranché pour toi' }).getByRole('listitem').locator('p').last()).toHaveText('Export csv, 3 déc.');
});

for (const late of [false, true])
  test(`What GitHub said carries its hour only when GitHub is late: ${late}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, (b) => { fleet(b, { late }); personal(b); b.desktop.proofs = true; });
    await expect(page.getByText('GitHub ne répond plus depuis 08:10. L’état des PR peut dater.')).toHaveCount(late ? 1 : 0);
    const failed = late ? 'CI en échec à 08:10' : 'CI en échec';
    await expect(row(list(page), 'Affiner les droits')).toHaveText(new RegExp(`^Affiner les droits${failed}(?! à)`));
    await expect(row(list(page), 'Nightly audit')).toHaveText(/^Nightly auditEn cours(?! à)/);
    // The card of a link says the same, for a PR of Mes PR and for one that only an agent holds.
    for (const [agent, number, fact] of [['Affiner les droits', '#42', failed], ['Tidy the menu', '#90', late ? 'Ouverte à 08:10' : 'Ouverte']]) {
      await row(list(page), agent).getByText(number, { exact: true }).hover();
      await expect(page.getByRole('tooltip')).toContainText(agent);
      await expect(page.getByRole('tooltip')).toContainText(new RegExp(fact + '(?! à)'));
      await page.mouse.move(0, 0);
      await expect(page.getByRole('tooltip')).toHaveCount(0);
    }
    await list(page).getByRole('button', { name: 'Affiner les droits' }).click();
    await expect(state(page)).toHaveText(failed);

    await page.keyboard.press('p');
    const pull = pulls(page).getByRole('button', { name: /Affiner les droits/ });
    await expect(pull).toContainText(`${failed} · build · hier, 19:12`);
    await pull.click();
    await expect(page.getByText(`${failed} · build`, { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Voir le résultat' }).click();
    const result = page.getByRole('dialog');
    await result.getByText('Tests et diff', { exact: true }).click();
    await expect(result.getByText(/^Dernier relevé de Mes PR/)).toContainText(`${failed} · build`);
  });

/** All that a screen can name: agents in and out of a thread, a ticket of Linear, two that ask, each kind of check, a late source. */
function busy(b: Reading) {
  fleet(b, { late: true });
  personal(b);
  const [, , , mission] = b.desktop.missions;
  b.desktop.missions.push({
    ...mission,
    id: 'family:linear',
    name: 'PRD-2828 Envoyer les factures',
    ticket: { identifier: 'PRD-2828', title: 'Envoyer les factures', url: null },
    members: [{ ...mission.members[0], id: 't5', slug: 'prd-2828', session: 's5', generation: '6'.repeat(64) }],
  });
  b.desktop.others = [{ name: 'prd-55-lonely-pane', session: 'zz', state: 'working' }];
  b.desktop.agents = [{ name: 'eng-7-weekly-report', project: 'web', state: 'error', fact: 'ran 1h ago · failed' }];
  const { items } = b.needsYou.questions;
  items.splice(3);
  items[1].asker = 'web/prd-77-keep-the-filters-of-the-list-on-return';
  items[2].asker = 'web/prd-9-lost-agent';
  Object.assign(b.needsYou, {
    unknown: { items: [{ agent: 'web/prd-90-tidy-the-menu', summary: 'Envoi incertain' }], more: 0 },
    proposals: { items: [{ agent: 'eng-7-weekly-report', summary: 'Fermer le ticket' }], more: 0 },
    blocked: { items: [{ name: 't3' }], more: 0 },
    trust: { items: [{ repo: 'atelier/portail', project: 'portail' }], more: 0 },
  });
}
/** The board of the other tests, where each agent has its page and the first one signs its question. */
function usual(b: Reading) {
  Object.assign(b.desktop, { agentDialogue: true, agentSend: true, agentStream: true });
  for (const [i, { members }] of b.desktop.missions.entries())
    Object.assign(members[0], { generation: String(i + 1).repeat(64), privateRoot: 'parent' });
  const [asks] = b.desktop.missions[0].members;
  [asks.project, asks.slug] = asker.split('/');
  asks.pane!.agent = null;
  b.needsYou.questions.items[0].asker = asker;
}

for (const [what, board] of [['named by the daemon', busy], ['of the other tests', usual]] as const) {
  test(`What waits has no raw word, on a board ${what}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, board);
    await expect(request(page).getByRole('radio').first()).toBeVisible();
    expect(await raw(page)).toEqual([]);
    const others = request(page).getByRole('button', { name: /autres?$/ });
    const waits = request(page).getByRole('region', { name: 'Ce qui t’attend' }).getByRole('button');
    await others.click();
    const count = await waits.count();
    expect(count).toBeGreaterThan(4);
    expect(await raw(page)).toEqual([]);
    // Each one that is put first gives its place to the one before it.
    for (let i = 0; i < count; i++) {
      const line = await waits.nth(i).innerText();
      await waits.nth(i).click();
      await expect(waits).toHaveCount(0);
      await expect(request(page).getByText(/^(Décision en attente de chargement\.|Lecture en cours…)$/), line).toHaveCount(0);
      expect.soft(await raw(page), line).toEqual([]);
      await others.click();
    }
  });

  test(`The page of an agent has no raw word, on a board ${what}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, board);
    // The others lead to the list.
    const doors = list(page).locator('li button[aria-label]:not([aria-label*="Filtrer"])');
    await expect(doors.first()).toBeVisible();
    const count = await doors.count();
    expect(count).toBeGreaterThan(3);
    for (let i = 0; i < count; i++) {
      const agent = (await doors.nth(i).getAttribute('title')) ?? (await doors.nth(i).innerText());
      await doors.nth(i).click();
      await expect(name(page)).toHaveAttribute('title', new RegExp('^' + agent));
      expect.soft(await raw(page), agent).toEqual([]);
      const whole = (await name(page).getAttribute('title'))!;
      await beside(page).getByRole('button', { name: 'Détails' }).click();
      await expect(details(page)).toContainText(whole);
      // The ticket is in the whole name, there alone.
      expect.soft(await raw(page, agent), agent).toEqual([]);
      await page.keyboard.press('Escape');
    }
  });

  test(`The lists of agents and the search have no raw word, on a board ${what}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, board);
    await expect(list(page).getByRole('listitem').first()).toBeVisible();
    expect(await raw(page)).toEqual([]);
    await list(page).getByRole('button', { name: 'Toute la liste' }).click();
    await expect(subjects(page).getByRole('listitem').first()).toBeVisible();
    expect(await raw(page)).toEqual([]);
    await page.keyboard.press('Escape');
    for (const words of ['', 'agent', 'pr', 'a']) {
      await look(page, words);
      await expect(palette(page).getByRole('option').first()).toBeVisible();
      // `words` is the assertion message; `raw(page)` checks the whole screen without stripping anything.
      expect.soft(await raw(page), words).toEqual([]);
      await page.keyboard.press('Escape');
    }
  });
}

for (const colorScheme of ['light', 'dark'] as const)
  test(`The present fact and the short names keep the shapes of the app, ${colorScheme}`, { tag: '@component' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await day(page, (b) => {
      fleet(b, { late: true });
      personal(b);
      // The longest state: it failed, it is silent, and GitHub is late.
      Object.assign(b.desktop.missions[2].members[0], { base: '#77 · Checks failed', work: announced('tests', 'Relire la page') });
    });
    const measure = async (screen: string) => {
      for (const width of [390, 1512, 2560]) {
        await page.setViewportSize({ width, height: 944 });
        const where = `${screen} · ${width} px`;
        expect.soft(await faint(page, 'texts'), where).toEqual([]);
        expect.soft(await shapes(page), where).toEqual([]);
        expect.soft(await tinted(page), where).toEqual([]);
        expect.soft((await filled(page)).length, where).toBeLessThanOrEqual(1);
        expect.soft(await unmarked(page), where).toEqual([]);
        expect.soft(
          await page.evaluate(() =>
            [document.documentElement, document.querySelector('main')!].some((el) => el.scrollWidth > el.clientWidth)),
          where,
        ).toBe(false);
      }
    };
    await measure('Fleet');
    await list(page).getByRole('button', { name: 'Toute la liste' }).click();
    await expect(subjects(page).getByRole('listitem')).toHaveCount(5);
    await measure('Activités observées');
    await subjects(page).getByRole('button', { name: /^Keep the filters/ }).click();
    await expect(state(page)).toHaveText('CI en échec à 08:10 · Sans activité depuis 14 min');
    await measure('La page de l’agent');
    // A long name and a long state are whole beside « × ».
    await page.setViewportSize({ width: 390, height: 844 });
    for (const words of [name(page), state(page)])
      expect(await words.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.setViewportSize({ width: 2560, height: 1440 });
    await page.getByRole('main').focus();
    await page.keyboard.press('p');
    await expect(pulls(page)).toContainText('CI en échec à 08:10');
    await measure('Mes PR');
  });

test('The roster updates its date labels after midnight on an unchanged snapshot', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await day(page, (b) => {
    fleet(b, { late: true });
    personal(b);
    Object.assign(b.desktop.missions[2].members[0], { base: '#77 · Checks failed' });
  });
  await list(page).getByRole('button', { name: 'Toute la liste' }).click();
  await expect(row(subjects(page), 'Keep the filters')).toContainText('CI en échec à 08:10');
  // Cross midnight with the snapshot unchanged; the next clock-only poll refreshes `day`.
  await page.clock.setSystemTime(now + 22 * 3_600_000);
  await page.clock.fastForward(5_100);
  await expect(row(subjects(page), 'Keep the filters')).toContainText('CI en échec le 15 déc., 08:10');
});
