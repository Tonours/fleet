import { expect, test, type Page } from '@playwright/test';
import { evidence, order, plain, type factoryPeer } from './factory';
import { menu, open, tool } from './rig';
import type { FullOrder, Improvement } from '../src/factory';

type Factory = ReturnType<typeof factoryPeer>;
const now = Date.parse('2026-12-15T10:00:00Z');
const pull = { number: 7, url: 'https://github.com/acme/web/pull/7', weakened: [] as string[] };
const view = (page: Page) => page.getByRole('dialog', { name: 'Usine' });
const list = (page: Page) => view(page).getByRole('navigation', { name: 'Ordres' });
const steps = (page: Page) => view(page).getByRole('list', { name: 'Étapes' }).locator(':scope > li');

test.use({ timezoneId: 'Europe/Paris' });

const merge = order('connexion', 'ready', now, {
  title: 'Corriger la redirection après la connexion', who: 'owner', pr: { ...pull, weakened: ['tests/login.test.ts (deleted)'] },
  action: `merge ${pull.url} on GitHub; look first at tests/login.test.ts (deleted)`,
});
const reading = order('export', 'reviewing', now, {
  title: 'Exporter les factures en CSV', who: 'fleet', action: 'review.threat: round 1 runs', pr: { ...pull, number: 9 },
  evidence: evidence({
    'checks.local': { state: 'declared', why: 'npm test: 212 passed' },
    'review.threat': { state: 'waiting', why: 'round 1 runs' },
    'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
  }),
  reviews: [{ axis: 'logic', round: 1, findings: [{ severity: 'medium', text: 'An empty list writes no header.' }], questions: [], notReviewed: ['package-lock.json'], omitted: 0 }],
});
const over = order('menu', 'delivered', now, { title: 'Garder le menu ouvert', missingAtMerge: ['review.logic'] });

const start = (page: Page, orders: FullOrder[], projects = ['web']) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.orders = orders;
      chat.factory.projects = projects;
    },
  });

test('The factory opens on what waits for the owner and shows the line of an order', { tag: '@flow' }, async ({ page }) => {
  await start(page, [reading, merge, over]);
  await tool(page, 'Usine');
  await expect(list(page).getByRole('region')).toHaveCount(3);
  await expect(list(page).getByRole('button')).toHaveText([/Corriger la redirection/, /Exporter les factures/, /Garder le menu/]);
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
  await expect(view(page)).toContainText('Fusionne la PR sur GitHub. Regarde d’abord tests/login.test.ts (deleted).');
  await expect(steps(page)).toHaveCount(5);

  await list(page).getByRole('button', { name: /Exporter/ }).click();
  await expect(view(page)).toContainText('Fleet · Relecture de sécurité : tour 1 en cours');
  const now = steps(page).and(page.locator('[aria-current=step]'));
  await expect(now).toContainText('Relecture');
  await expect(now).toContainText('L’agent n’a pas encore archivé le plan');
  await view(page).getByText('Logique, tour 1 · 1 remarque, 1 fichier non lu').click();
  await expect(view(page)).toContainText('Non lu : package-lock.json.');
  await expect(view(page).getByText('An empty list writes no header.')).toBeVisible();

  await list(page).getByRole('button', { name: /Garder/ }).click();
  await expect(view(page)).toContainText('il manquait encore ceci : relecture de la logique');
});

test('An order that moves shows by itself, and a reading that fails keeps the last one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, state } = await start(page, [reading]);
  await tool(page, 'Usine');
  await expect(list(page).getByRole('region', { name: 'En cours' })).toBeVisible();
  chat.factory.orders = [{ ...reading, movedAt: now, phase: 'ready', who: 'owner', action: `merge ${pull.url} on GitHub`, evidence: evidence() }];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('region', { name: 'T’attend' })).toBeVisible();
  await expect(view(page)).toContainText('Fusionne la PR sur GitHub.');
  chat.factory.failure = 'timeout';
  await page.clock.runFor(21_000);
  await expect(view(page)).toContainText('Fleet ne répond pas. Dernière lecture');
  await expect(list(page).getByRole('button')).toHaveCount(1);
  chat.factory.failure = undefined;
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(view(page)).toContainText('Connexion à Fleet interrompue. Dernière lecture');
});

test('An order that moves shows at once when the daemon tells of it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.follows = true;
      chat.factory.orders = [reading];
    },
  });
  await tool(page, 'Usine');
  await expect(list(page).getByRole('region', { name: 'En cours' })).toBeVisible();
  await page.clock.runFor(300);
  await expect.poll(() => chat.factory.calls.filter((call) => 'after' in call).length).toBe(1);
  chat.factory.orders = [{ ...reading, movedAt: now, phase: 'ready', who: 'owner', action: `merge ${pull.url} on GitHub`, evidence: evidence() }];
  await expect(list(page).getByRole('region', { name: 'T’attend' })).toBeVisible();
  await page.clock.runFor(300);
  await expect.poll(() => chat.factory.calls.filter((call) => 'after' in call).length, 'it goes on following').toBe(2);
});

test('The older orders come on demand', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(2);
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(3);
  await expect(list(page).getByRole('button', { name: 'Plus anciens' })).toHaveCount(0);
});

test('An order that closes while the older ones are shown leaves no gap', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(4);
  chat.factory.orders = [order('new', 'delivered', now), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/new/, /Ordre a/, /Ordre b/, /Ordre c/, /Ordre d/]);
});

test('More orders than one page that close at once start the list again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      chat.factory.enabled = true;
      chat.factory.size = 2;
      chat.factory.orders = ['a', 'b', 'c', 'd'].map((id) => order(id, 'delivered', now));
    },
  });
  await tool(page, 'Usine');
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveCount(4);
  chat.factory.orders = [...['x', 'y', 'z'].map((id) => order(id, 'delivered', now)), ...chat.factory.orders];
  await page.clock.runFor(21_000);
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/Ordre x/, /Ordre y/]);
  await list(page).getByRole('button', { name: 'Plus anciens' }).click();
  await expect(list(page).getByRole('button', { name: /Ordre/ })).toHaveText([/Ordre x/, /Ordre y/, /Ordre z/, /Ordre a/]);
});

test('An order that is not read again says so while the list goes on', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await start(page, [merge]);
  await tool(page, 'Usine');
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
  chat.factory.lost = merge.id;
  await page.clock.runFor(41_000);
  await expect(view(page)).toContainText('Cet ordre a été lu');
  await expect(view(page).getByRole('heading', { level: 3, name: merge.title! })).toBeVisible();
});

test('Without an order the factory says how to start one', { tag: '@flow' }, async ({ page }) => {
  await start(page, []);
  await tool(page, 'Usine');
  await expect(view(page)).toContainText('fleet order start web');
});

test('A daemon without orders offers no factory', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, { now });
  await expect((await menu(page)).getByRole('menuitem', { name: 'Usine' })).toHaveCount(0);
});

const factory = (page: Page, orders: FullOrder[], more: (peer: Factory) => void = () => {}) =>
  open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, { enabled: true, acts: true, orders });
      more(chat.factory);
    },
  });
const editor = (page: Page) => view(page).getByRole('article', { name: 'Ligne de web' });
const edit = async (page: Page) => {
  await tool(page, 'Usine');
  await list(page).getByRole('region', { name: 'Lignes' }).getByRole('button', { name: 'web' }).click();
  await expect(editor(page).getByRole('list', { name: 'Étapes de la ligne' }).locator(':scope > li')).toHaveCount(5);
};

test('A project asks for more, reviewed part by part before it is saved', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, [merge]);
  await edit(page);
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
  await expect(editor(page)).toContainText('Toujours toi, sur GitHub.');
  expect(await view(page).evaluate((window) => window.scrollHeight - window.clientHeight)).toBeLessThanOrEqual(0);
  await editor(page).getByLabel('Consignes pour l’agent').fill('Utilise npm.\n\nÉcris en anglais. ');
  await editor(page).getByRole('button', { name: 'Ajouter une étape' }).click();
  await editor(page).getByLabel('Nom de l’étape 1').fill('Journal');
  await editor(page).getByLabel('Ce que demande l’étape 1').fill('ajoute une ligne à CHANGELOG.md');
  await expect(editor(page).getByRole('alert')).toContainText('minuscules, chiffres et tirets : « Journal »');
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toBeDisabled();
  await editor(page).getByLabel('Nom de l’étape 1').fill('journal');
  await editor(page).getByLabel('Relecture de sécurité à chaque changement').check();
  await editor(page).getByRole('button', { name: 'Revoir les 3 changements' }).click();
  await expect(editor(page).getByLabel('Changements')).toContainText('journal : ajoute une ligne à CHANGELOG.md');
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).getByRole('status')).toContainText('Les prochains ordres suivront cette ligne');
  expect(chat.factory.lines.web.workflow).toEqual({
    threatAlways: true, keep: [], reviewers: [], wakes: null,
    steps: [{ name: 'journal', ask: 'ajoute une ligne à CHANGELOG.md' }], guidance: ['Utilise npm.', 'Écris en anglais.'], dismissed: [],
  });
  await expect(editor(page).getByRole('button', { name: /Revoir/ })).toHaveCount(0);
});

test('A line that changed elsewhere is never written over unseen, and a draft outlives the window', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  await edit(page);
  await editor(page).getByLabel('Fichiers et dossiers réservés').fill('migrations');
  await page.keyboard.press('Escape');
  await expect(view(page)).toHaveCount(0);
  await edit(page);
  await expect(editor(page).getByLabel('Fichiers et dossiers réservés')).toHaveValue('migrations');
  chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, guidance: ['Utilise pnpm.'] } };
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).getByRole('alert')).toContainText('a changé depuis ton brouillon');
  expect(chat.factory.lines.web.revision).toBe('r9');
  // What it would undo is shown first.
  await editor(page).getByRole('button', { name: 'Revoir les 2 changements' }).click();
  await expect(editor(page).getByLabel('Changements')).toContainText('Utilise pnpm.');
  await editor(page).getByRole('button', { name: 'Repartir de la version actuelle' }).click();
  await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue('Utilise pnpm.');
  await expect(editor(page).getByLabel('Fichiers et dossiers réservés')).toHaveValue('');
});

test('The owner starts an order here, and a refusal keeps what was typed', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await factory(page, []);
  await tool(page, 'Usine');
  await list(page).getByRole('button', { name: 'Nouvel ordre' }).click();
  const form = view(page).getByRole('form', { name: 'Nouvel ordre' });
  await form.getByLabel('Demande').fill('Réparer la redirection après la connexion\n\nElle va à l’accueil.');
  await expect(form.getByLabel('Nom')).toHaveValue('reparer-la-redirection-apres');
  chat.factory.refusal = 'project web has 2 repos: pass --repo';
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(form.getByRole('alert')).toContainText('Ce projet a plusieurs dépôts');
  await expect(form.getByLabel('Demande')).toHaveValue(/^Réparer/);
  chat.factory.refusal = undefined;
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(view(page).getByRole('heading', { level: 3, name: 'Réparer la redirection après la connexion' })).toBeVisible();
  await expect(view(page)).toContainText('Son agent · Écrit le plan');
  expect(chat.factory.acted.at(-1)).toMatchObject({ act: 'start', project: 'web', slug: 'reparer-la-redirection-apres' });
});

test('An order that starts late leaves what was typed since', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page, []);
  const form = view(page).getByRole('form', { name: 'Nouvel ordre' });
  const again = async () => {
    await tool(page, 'Usine');
    await list(page).getByRole('button', { name: 'Nouvel ordre' }).click();
  };
  await again();
  await form.getByLabel('Demande').fill('Réparer la redirection');
  const held = holdRequest('order');
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await again();
  await form.getByLabel('Nom').fill('seconde-idee');
  held.release({ version: 1, order: 'reparer-la-redirection', refused: null });
  await page.keyboard.press('Escape');
  await again();
  await expect(form.getByLabel('Demande')).toHaveValue('Réparer la redirection');
  await expect(form.getByLabel('Nom')).toHaveValue('seconde-idee');
});

test('An order goes on being the owner’s to act on once its project takes no more', { tag: '@flow' }, async ({ page }) => {
  await factory(page, [reading], (peer) => { peer.projects = []; });
  await tool(page, 'Usine');
  await expect(view(page).getByRole('button', { name: 'Abandonner…' })).toBeVisible();
  await expect(view(page).getByRole('button', { name: 'Nouvel ordre' })).toHaveCount(0);
});

test('An order that stopped is started again or given up, with its reason', { tag: '@flow' }, async ({ page }) => {
  const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
  const { chat } = await factory(page, [order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why })]);
  await tool(page, 'Usine');
  await view(page).getByRole('button', { name: 'Relancer' }).click();
  await expect(view(page)).toContainText('Fleet · Relecture de la logique');
  await expect(view(page).getByRole('button', { name: 'Relancer' })).toHaveCount(0);
  await view(page).getByRole('button', { name: 'Abandonner…' }).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask.getByRole('button', { name: 'Abandonner' })).toBeDisabled();
  await ask.getByLabel('Pourquoi').fill('Plus utile');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect(view(page).getByRole('button', { name: 'Abandonner…' })).toHaveCount(0);
  expect(chat.factory.acted).toEqual([{ act: 'retry', id: 'export' }, { act: 'abandon', id: 'export', reason: 'Plus utile' }]);
});

test('What came back in the last orders is proposed, and only the owner adds it', { tag: '@flow' }, async ({ page }) => {
  const nothing = { threatAlways: false, wakes: null, step: null, guidance: null };
  const guidance = 'Before you hand a version over, run what the check `lint` runs.';
  const { chat } = await factory(page, [], (peer) => {
    peer.lessons = [
      { id: 'check:lint', kind: 'check', value: 'lint', orders: ['export', 'menu'], of: 6, add: { ...nothing, guidance } },
      { id: 'stall', kind: 'stall', value: null, orders: ['menu', 'panier', 'taxe'], of: 6, add: { ...nothing, wakes: 2 } },
    ];
    peer.effects = [{ id: 'threat', kind: 'threat', value: null, before: { seen: 3, of: 10 }, after: { seen: 1, of: 4 } }];
  });
  await tool(page, 'Usine');
  await expect(list(page).getByRole('button', { name: /web/ })).toContainText('2 propositions');
  await list(page).getByRole('button', { name: /web/ }).click();
  const proposed = editor(page).getByRole('region', { name: 'Propositions' }).getByRole('listitem');
  await expect(proposed).toHaveCount(2);
  await expect(proposed.first()).toContainText('2 des 6 derniers ordres : export, menu');
  // Another window changed the line: that is said, and nothing is left stuck.
  chat.factory.lines.web = { revision: 'r7', workflow: { ...plain, keep: ['db'] } };
  await proposed.last().getByRole('button', { name: 'Écarter' }).click();
  await expect(editor(page).getByRole('alert')).toContainText('Cette ligne a changé entre-temps');
  await expect(proposed.last().getByRole('button', { name: 'Écarter' })).toBeEnabled();
  await proposed.first().getByRole('button', { name: 'Ajouter à la ligne' }).click();
  await expect(proposed).toHaveCount(1);
  await expect(editor(page).getByLabel('Consignes pour l’agent')).toHaveValue(guidance);
  expect(chat.factory.lines.web.revision).toBe('r7');
  // Putting one aside sends no part of the draft, and keeps it.
  await proposed.getByRole('button', { name: 'Écarter' }).click();
  await expect(proposed).toHaveCount(0);
  await expect(editor(page).getByRole('status')).toContainText('Proposition écartée');
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], dismissed: ['stall'] });
  await editor(page).getByRole('button', { name: 'Revoir le changement' }).click();
  await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
  await expect(editor(page).getByRole('status')).toContainText('Enregistré');
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], guidance: [guidance], dismissed: ['stall'] });
  await editor(page).getByText('Ce que tes ajouts ont changé').click();
  await expect(editor(page)).toContainText('avant, 3 sur 10 ordres ; depuis, 1 sur 4 ordres');
  // What another window put aside meanwhile stays aside.
  await editor(page).getByLabel('Consignes pour l’agent').fill('Utilise npm.');
  chat.factory.lines.web = { ...chat.factory.lines.web, revision: 'elsewhere', workflow: { ...plain, dismissed: ['stall', 'tests'] } };
  for (let i = 0; i < 2; i++) {
    await editor(page).getByRole('button', { name: /^Revoir/ }).click();
    await editor(page).getByRole('button', { name: 'Enregistrer' }).click();
    await expect(editor(page).getByRole('button', { name: 'Enregistrer' })).toHaveCount(0);
  }
  expect(chat.factory.lines.web.workflow).toEqual({ ...plain, keep: ['db'], guidance: ['Utilise npm.'], dismissed: ['stall', 'tests'] });
});

test('What the traces show is proposed with its proof, and starts only when the owner says so', { tag: '@flow' }, async ({ page }) => {
  const found = (id: string, target: string, title: string): Improvement => ({
    id, target, title, cause: 'Chaque agent cherche la commande des tests.', request: 'Écris la commande dans le README.',
    proof: 'Le prochain ordre la lance du premier coup.', evidence: [{ order: 'export', quote: 'npm test: missing script' }], state: 'open', work: null,
  });
  const { chat } = await factory(page, [over], (peer) => {
    // No project takes orders any more: the ones that closed can still be read.
    peer.projects = [];
    peer.study = { every: 10, unread: 3, last: null, improvements: [] };
  });
  await tool(page, 'Usine');
  const entry = list(page).getByRole('button', { name: /Analyse des traces/ });
  await expect(entry).toContainText('3 sur 10 ordres pour la prochaine');
  await entry.click();
  const study = view(page).getByRole('article', { name: 'Analyse des traces' });
  await expect(study).toContainText('Aucune analyse pour l’instant.');
  await study.getByRole('button', { name: 'Analyser maintenant' }).click();
  await expect(study).toContainText('Analyse de 3 ordres en cours');
  await expect(study.getByRole('button', { name: 'Analyser maintenant' })).toHaveCount(0);

  chat.factory.study = {
    every: 10, unread: 0,
    last: { status: 'complete', orders: 3, startedAt: now, endedAt: now, reason: null, model: 'gpt-x', partial: 1 },
    improvements: [found('i1-1', 'web', 'Dire comment lancer les tests'), found('i1-2', 'etabli', 'Raccourcir la consigne')],
  };
  await page.keyboard.press('Escape');
  await tool(page, 'Usine');
  await expect(entry).toContainText('2 propositions');
  await entry.click();
  await expect(study).toContainText('Traces incomplètes pour 1 ordre');
  const proposed = study.getByRole('region', { name: 'Propositions' }).locator(':scope > ul > li');
  await proposed.first().getByText('Ce que montrent les traces · 1 extrait').click();
  await expect(proposed.first()).toContainText('« npm test: missing script »');
  await proposed.first().getByText('Ce que recevra l’agent').click();
  await expect(proposed.first().getByText('Écris la commande dans le README.')).toBeVisible();

  chat.factory.refusal = 'order study refused: no project holds etabli any more';
  await proposed.last().getByRole('button', { name: 'Lancer sur etabli' }).click();
  await expect(study.getByRole('alert')).toContainText('Fleet n’a plus de projet pour etabli.');
  chat.factory.refusal = undefined;
  await proposed.last().getByRole('button', { name: 'Écarter' }).click();
  await expect(proposed).toHaveCount(1);
  await proposed.first().getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(proposed).toHaveCount(0);
  expect(chat.factory.acted.map((one) => one.act)).toEqual(['study', 'improve', 'dismiss', 'improve']);
  await study.getByText('Dire comment lancer les tests · lancée sur web').click();
  await study.getByRole('button', { name: 'Voir l’ordre' }).click();
  await expect(view(page).getByRole('heading', { level: 3, name: 'Ordre fait-i1-1' })).toBeVisible();
});
