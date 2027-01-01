import { expect, test, type Locator, type Page } from '@playwright/test';
import type { FullOrder } from '../src/factory';
import { beside, cause, day as onDay, guests, news, now, place, portal, rule, says } from './beside';
import { evidence, only, said } from './factory';
import { act, agent, checking, contested, lineOf, links, mending, merged, other, part, passed, planning, pr, read, ready, rereading, reviewing, second, sheet, starting, step, steps, stepsAre, title, up, works, worker } from './sheet';
import { enlarge, goBack, pocket, small, unfit } from './phone';
import { changed } from './pull';
import { awake, caretAt, choose, filled, find, here, places, poll, request, scrolls, source, today, visit } from './rig';

test.use({ timezoneId: 'Europe/Paris' });

const stuck = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry redirection`';
/** The step whose part is read. */
const current = (page: Page) => steps(page).and(page.locator('[aria-current]'));
const field = (page: Page) => agent(page).getByRole('textbox');
/** Which version it shows, beside its title. */
const version = (page: Page) => sheet(page).locator('[data-part=name] p');
/** Says that another one came, and leads to it. */
const next = (page: Page, name = 'Version 2 est là') => version(page).getByRole('button', { name });
const top = (page: Page) => sheet(page).evaluate((el) => el.scrollTop);
/** The place of a work in hand, along the top. */
const inHand = (page: Page, name: string) => places(page).locator('[data-tab]').filter({ hasText: name });
/** Where each of these starts in the window, from the first one down. */
const tops = (page: Page, parts: string[]) =>
  sheet(page).evaluate((el, parts) => parts.map((part) => Math.round(el.querySelector(part)!.getBoundingClientRect().top)), parts);

test('A sheet says what its order is worth, who works on it, and the one act that is left', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready());
  await expect(title(page)).toHaveText('Corriger la redirection après la connexion');
  await expect(title(page)).toBeFocused();
  await stepsAre(page).toEqual(['Résultat, montré', 'Changement, 3 à lire, fait', 'Contrôles, fait', 'Relecture, 2 remarques, fait', 'Fusion, à toi']);
  await expect(part(page, 'Résultat').getByRole('listitem')).toHaveText([
    'Résultat attendu : On revient à la page demandée.montré, tests/login.spec.ts, ligne 18', 'À ne pas changer : L’accueil reste la page de qui se connecte sans rien demander.montré',
  ]);
  for (const words of ['afterLogin.ts', 'more login', 'login.spec.ts', 'more test']) await expect(part(page, 'Changement')).toContainText(words);
  await expect(part(page, 'Contrôles').getByRole('listitem')).toHaveText(['buildréussi', 'typesréussi', 'testsréussi', 'Branche à jouracquis']);
  await expect(part(page, 'Relecture')).toContainText('par un autre modèle');
  await expect(part(page, 'Relecture').getByRole('region', { name: 'Logique' }).getByRole('listitem')).toHaveText([/^MoyenLa fin de l’adresse/, /^MineurUne adresse sans page/]);

  await expect(agent(page)).toContainText('Claude');
  await expect(agent(page)).toContainText(/A fini, 1 h 20 en tout\s*il y a 20 min/);
  await expect(agent(page).getByRole('region', { name: 'Ce que dit Claude' })).toContainText('Les trois corrections sont faites.');
  const act = agent(page).getByRole('region', { name: 'Prêt à fusionner' });
  await expect(act.locator('[data-part=points] > *'), 'what is proved, then what is not').toHaveText([
    'Contrôles exigés, 3 sur 3', 'Relecture : rien de bloquant', '2 remarques à lire', '3 fichiers à lire',
  ]);
  await expect(act.getByRole('link')).toHaveAccessibleName('Fusionner #241 sur GitHub');
});

/** What the plan of an order goes through. */
const plan = (page: Page) => part(page, 'Plan').getByRole('list', { name: 'Étapes du plan' }).getByRole('listitem');
const writes = 'Lire le code concerné et écrire le plan';
test('Before a version, a sheet says who starts it and since when, then what its agent does, and asks for nothing', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.clock.install({ time: now });
  let there = false;
  const { chat } = await read(page, starting(), {
    adjust: (board) => void (there || Object.assign(board.desktop.missions[0].members[0], { pane: null, session: null })),
  });
  const later = ['Code, à venir', 'Contrôles, à venir', 'Relecture, à venir', 'Fusion, à venir'];
  await stepsAre(page).toEqual(['Plan, étape 1 sur 2, en cours', ...later]);
  await expect(version(page)).toHaveText('Lancéà 08:45');
  await expect(plan(page)).toHaveText([/^Fleet lance son agent\d+ s$/, writes]);
  await expect(agent(page)).toContainText(/Fleet lance son agent\s*\d+ s/);
  for (const name of ['Code', 'Contrôles', 'Relecture']) await expect(part(page, name).getByRole('listitem')).toHaveCount(0);
  await expect(agent(page).getByRole('region', { name: 'La suite' })).toContainText('Tu n’as rien à faire.');

  const slow = part(page, 'Plan').getByText('Plus long que d’habitude. Fleet essaie encore tout seul, tu n’as rien à faire.');
  await expect(slow).toHaveCount(0);
  await page.clock.runFor(31_000);
  await expect(slow).toBeVisible();
  await expect(plan(page).first()).toHaveText(/^Fleet lance son agent3\d s$/);

  there = true;
  chat.factory.orders = [planning({ movedAt: now + 1 })];
  await stepsAre(page).toEqual(['Plan, étape 2 sur 2, en cours', ...later]);
  await poll(page);
  await expect(plan(page)).toHaveText(['Claude lancé', writes]);
  await expect(plan(page).first().locator('svg > :not(circle)').first(), 'drawn in its place').toHaveCSS('animation-name', 'draw');
  await expect(plan(page).last().locator('[data-part=turning]')).toHaveCount(1);
  await expect(slow).toHaveCount(0);
  await expect(version(page)).toHaveText('Lancépas encore de version');
  await expect(agent(page)).toContainText('Écrit le plan');
});

test('A plan that waits for its owner says where it stopped', { tag: '@flow' }, async ({ page }) => {
  const paused = starting({ who: 'owner', action: 'Fleet is paused: `fleet resume` starts its agent' });
  const { chat } = await read(page, paused);
  const stops = async (step: number, state: string, at: number, words: string[]) => {
    await expect(steps(page).filter({ hasText: /^Plan/ })).toHaveAccessibleName(`Plan, étape ${step} sur 2, ${state}`);
    await expect(plan(page)).toHaveText(words);
    /** What holds it says so first, over the plan. */
    const marks = state === 'à toi' ? 1 : 0;
    await expect(plan(page).nth(at).locator('.text-attention')).toHaveCount(marks);
    await expect(part(page, 'Plan').locator('.text-attention'), 'and nowhere else').toHaveCount(marks);
  };
  await stops(1, 'arrêté ici', 0, ['Lancer Claude', writes]);
  chat.factory.orders = [{ ...paused, movedAt: now + 1, thread: 'failed', action: 'its thread failed: `fleet thread resolve t0`, `fleet order abandon redirection --reason <text>`, then start it again' }];
  await expect(sheet(page)).toContainText('Son agent s’est arrêté sur un échec');
  await stops(1, 'arrêté ici', 0, ['Lancer Claude', writes]);
  chat.factory.orders = [{ ...paused, movedAt: now + 2, thread: 'blocked', action: 'answer its question: `fleet context --question q1`' }];
  await stops(2, 'à toi', 1, ['Claude lancé', writes]);
});

test('What another agent read, or what waits for its owner, stands in two columns, and a first version in one', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const { chat } = await read(page, checking());
  /** What others say of the change is at its right. */
  const beside = () =>
    sheet(page).evaluate((el) => {
      const [change, checks] = ['building', 'checking'].map((step) => el.querySelector(`[data-part=order-part][data-step=${step}]`)!.getBoundingClientRect());
      return checks.left >= change.right;
    });
  await expect(part(page, 'Contrôles')).toContainText('en cours');
  expect(await beside(), 'its first checks').toBe(false);
  const first = checking();
  const cases: Record<string, Partial<FullOrder>> = {
    'read by another agent': reviewing(),
    'checked again after a review': { tally: { ...first.tally, logic: 1 } },
    'sent back by its checks': { who: 'agent', action: 'checks.required: tests failed', evidence: evidence({ 'checks.required': { state: 'missing', why: 'tests failed' }, 'review.logic': { state: 'missing' } }) },
    'to be settled': contested(),
    'to be freed': { who: 'owner', action: stuck, hold: stuck },
    'to be merged': ready(),
    'merged': merged(),
  };
  let moves = 0;
  const show = (one: FullOrder) => (chat.factory.orders = [{ ...one, movedAt: Date.now() + moves++ }]);
  for (const [when, own] of Object.entries(cases)) {
    show({ ...first, ...own });
    await expect.poll(beside, when).toBe(true);
    show(first);
    await expect.poll(beside, 'its first checks again').toBe(false);
  }
  show({ ...starting(), who: 'owner', phase: 'planning', action: 'answer its agent', hold: stuck });
  await expect(sheet(page)).toContainText('Son plan n’arrive pas');
  await expect.poll(beside, 'nothing of it is written').toBe(false);
});

test('While Fleet reads a PR again, nothing that it had given is told as sure', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, rereading());
  await stepsAre(page).toEqual(['Résultat, à relire par Fleet', 'Changement, 3 à lire, à relire par Fleet', 'Contrôles, à relire par Fleet', 'Relecture, 2 remarques, à relire par Fleet', 'Fusion, en cours']);
  await expect(part(page, 'Résultat')).toContainText('tes attentes, que Fleet relit avec la PR');
  await expect(part(page, 'Résultat').getByRole('listitem')).toHaveText([/ à relire$|demandée\.à relire$/, /à relire$/]);
  await expect(part(page, 'Contrôles')).toContainText('Fleet relit la PR, et ses contrôles avec elle.');
  await expect(part(page, 'Contrôles').getByRole('listitem')).toHaveText(['buildà relire', 'typesà relire', 'testsà relire', 'Branche à jourà relire']);
  for (const name of ['Résultat', 'Changement', 'Contrôles', 'Relecture']) await expect(part(page, name).getByRole('list').locator('[data-tone=success]'), name).toHaveCount(name === 'Relecture' ? 1 : 0);
  await expect(steps(page).locator('[data-tone=success]')).toHaveCount(0);
  await expect(steps(page).locator('[data-tone=muted]'), 'what is left to read too').toHaveCount(4);
  chat.factory.orders = [ready({ movedAt: Date.now() })];
  await stepsAre(page).toEqual(['Résultat, montré', 'Changement, 3 à lire, fait', 'Contrôles, fait', 'Relecture, 2 remarques, fait', 'Fusion, à toi']);
});

test('What was expected says who looked at it: amber once a review left it aside, and no more where none answered', { tag: '@flow' }, async ({ page }) => {
  const one = contested();
  const { chat } = await read(page, { ...one, tally: { ...one.tally, logic: 0, threat: 0 } });
  const result = part(page, 'Résultat');
  await expect(steps(page).first()).toHaveAccessibleName('Résultat, non vérifié');
  await expect(result.getByRole('listitem').last().locator('svg')).toHaveAttribute('data-tone', 'warning');
  chat.factory.orders = [merged()];
  await expect(steps(page).first()).toHaveAccessibleName('Résultat, sans réponse');
  await expect(result).toContainText('tes attentes, sans réponse de la relecture');
  await expect(result.locator('[data-tone=warning]')).toHaveCount(0);
});

test('The files on a sheet are those of its own PR, with their commit when it is not the one that was checked', { tag: '@flow' }, async ({ page }) => {
  const checks = passed('build', 'types', 'tests');
  const { chat, pull } = await read(page, ready({ pr: { ...pr, checks, head: '2'.repeat(40) } }));
  const change = part(page, 'Changement');
  await expect(change).toContainText('afterLogin.ts');
  await expect(change).toContainText('Ces fichiers sont ceux de 11111111. Les contrôles et la relecture portent sur 22222222.');
  chat.factory.orders = [checking({ movedAt: Date.now() - 1, who: 'agent', phase: 'building', action: 'checks.required: tests failed', pr: { ...pr, checks, head: '2'.repeat(40) } })];
  await expect(step(page, 'Changement')).toHaveAccessibleName('Changement, 3 à lire, en cours');
  await expect(change.getByText('Ces fichiers sont ceux'), 'its agent is writing others').toHaveCount(0);
  chat.factory.orders = [ready({ movedAt: Date.now(), pr: { ...pr, checks, head: '2'.repeat(40) } })];
  await expect(change.getByText('Ces fichiers sont ceux')).toBeVisible();
  /** They catch up with it: no other version came. */
  pull.head = '2'.repeat(40);
  await poll(page);
  await expect(change.getByText('Ces fichiers sont ceux')).toHaveCount(0);
  await expect(change).toContainText('afterLogin.ts');
  chat.factory.orders = [ready({ movedAt: Date.now() + 1, pr: { ...pr, checks, head: '2'.repeat(40), number: 242, url: pr.url.replace('241', '242') } })];
  await expect(change.getByRole('link', { name: 'Lire les fichiers de la PR 242 sur GitHub' })).toBeVisible();
  await expect(change).not.toContainText('afterLogin.ts');
  pull.head = '3'.repeat(40);
  await poll(page);
  await expect(version(page).getByRole('button'), 'a commit of the other PR changes nothing here').toHaveCount(0);
});

test('A change is read file by file under its own title, and its step says what is left', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull, github } = await read(page, ready());
  const change = part(page, 'Changement');
  const own = step(page, 'Changement');
  await expect(change).toContainText('Changement3 fichiers à lire+6 −3');
  await expect(change.getByRole('heading'), 'what the sheet says of its PR is not said again').toHaveText(['Changement']);
  await expect(change).not.toContainText(/PR 241|en échec|GitHub|contrôles? |rouge|verts?/);
  await expect(change).not.toContainText(/attendre la page/i);
  await expect(own.locator('[data-tone]')).toHaveAttribute('data-tone', 'read');
  for (const [words, left] of [['3 fichiers, 2 à lire', '2 à lire'], ['3 fichiers, 1 à lire', '1 à lire'], ['3 fichiers, tous lus', 'tout lu']]) {
    await page.keyboard.press('l');
    await expect(change).toContainText(words);
    await expect(own).toHaveAccessibleName(`Changement, ${left}, fait`);
  }
  await expect(own.locator('[data-tone]')).toHaveAttribute('data-tone', 'success');
  await change.getByText('routes.ts').click();
  await change.getByRole('button', { name: 'Remettre à lire, src/routes.ts' }).click();
  await expect(own).toHaveText('Changement, 1 à lire');
  /** A version that is being mended is not done, whatever is left to read of it. */
  chat.factory.orders = [checking({ movedAt: Date.now(), who: 'agent', phase: 'building', action: 'checks.required: tests failed' })];
  await expect(own).toHaveAccessibleName('Changement, 1 à lire, en cours');
  await expect(own.locator('[data-part=turning]')).toHaveCount(1);
  /** Another commit has other files: until they are here, nothing is counted. */
  let answers = () => {};
  const held = new Promise<void>((done) => (answers = done));
  github.answer = () => held;
  pull.head = '2'.repeat(40);
  await poll(page);
  await next(page, 'Un nouveau commit est là').click();
  await expect(change).toContainText('Lecture en cours…');
  await expect(own).toHaveText('Changement');
  answers();
  await expect(own, 'the files that it left as they were stay read').toHaveText('Changement, 1 à lire');
});

test('Files that could not be read say so in their place, and are asked for again there', { tag: '@flow' }, async ({ page }) => {
  const { github } = await works(page, [reviewing()]);
  github.answer = (part) => (part === 'files 1' ? 'timeout' : undefined);
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  const change = part(page, 'Changement');
  await expect(change).toContainText('ChangementLa lecture de cette PR a échoué.');
  await expect(step(page, 'Changement')).toHaveText('Changement');
  github.answer = undefined;
  await change.getByRole('button', { name: 'Réessayer' }).press('Enter');
  await expect(change).toContainText('3 fichiers à lire');
  await expect(title(page), 'the button that asked again has left').toBeFocused();
});

for (const key of ['Enter', 'Space'])
  test(`On a sheet too, ${key} marks nothing out of view: it brings its button back`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 600 });
    await read(page, ready());
    const change = part(page, 'Changement');
    const mark = change.getByRole('button', { name: 'Marquer lu, src/routes.ts' });
    await mark.focus();
    await expect(mark).toBeInViewport({ ratio: 1 });
    await scrolls(sheet(page), 0);
    await expect(mark).not.toBeInViewport();
    await page.keyboard.press(key);
    await expect(mark).toBeInViewport({ ratio: 1 });
    await expect(change).toContainText('3 fichiers à lire');
    await page.keyboard.press(key);
    await expect(change).toContainText('3 fichiers, 2 à lire');
  });

for (const late of [false, true])
  test(late ? 'While GitHub is not read, a link leads to the files of a PR' : 'Where Fleet reads no file of a PR, a link leads to them', { tag: '@flow' }, async ({ page }) => {
    await works(page, [ready()], {
      adjust(board) {
        board.desktop.personalDetail = late;
        board.sources[0].stale = late;
      },
    });
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').click();
    await expect(part(page, 'Changement').getByRole('link', { name: 'Lire les fichiers de la PR 241 sur GitHub' })).toBeVisible();
    await expect(step(page, 'Changement')).toHaveText('Changement');
  });

test('What a tool alone made is neither to read nor read', { tag: '@flow' }, async ({ page }) => {
  const { pull } = await works(page, [ready()]);
  pull.files = [changed('package-lock.json')];
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  await expect(part(page, 'Changement')).toContainText('package-lock.json');
  await expect(step(page, 'Changement')).toHaveText('Changement');
});

test('In one column L does nothing under the talk', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  await read(page, ready());
  const change = part(page, 'Changement');
  await expect(change).toContainText('3 fichiers à lire');
  await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
  await expect(change).toBeHidden();
  await page.keyboard.press('l');
  await agent(page).getByRole('button', { name: 'Fermer l’échange' }).click();
  await expect(change).toBeVisible();
  await expect(change.locator('pre')).toHaveCount(0);
  await page.keyboard.press('l');
  await expect(change.locator('pre')).toBeFocused();
});

test('The round of a review is told of the version that it read, and of no other', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull } = await read(page, ready());
  const logic = part(page, 'Relecture').getByRole('list', { name: 'Relectures' }).getByRole('listitem').first();
  await expect(logic).toHaveText('Logiquetour 1, rien de bloquant');
  chat.factory.lost = 'redirection';
  pull.head = '2'.repeat(40);
  chat.factory.orders = [ready({ movedAt: Date.now(), pr: { ...pr, checks: passed('build', 'types', 'tests'), head: '2'.repeat(40) } })];
  await next(page, 'Un nouveau commit est là').click();
  await expect(logic).toHaveText('Logiqueacquis');
  await poll(page);
  /** Nor when it was given since that reading. */
  const before = reviewing({ movedAt: Date.now() + 1, reviews: ready().reviews });
  chat.factory.lost = undefined;
  pull.head = pr.head;
  chat.factory.orders = [before];
  await next(page, 'Un nouveau commit est là').click();
  await expect(part(page, 'Relecture').getByRole('region', { name: 'Logique' })).toContainText('La fin de l’adresse');
  await expect(logic).toHaveText('Logiquetour 1, en cours');
  chat.factory.lost = 'redirection';
  chat.factory.orders = [ready({ movedAt: Date.now() + 2 })];
  await expect(logic).toHaveText('Logiqueacquis');
});

test('The hour of a version is its own: a newer one that could not be read has none', { tag: '@flow' }, async ({ page }) => {
  const facts: FullOrder['facts'] = [{ kind: 'submit', by: 'agent', at: now - 40 * 60_000 }];
  const { chat } = await read(page, checking({ facts }));
  await expect(version(page)).toHaveText('Version 1arrivée à 08:05');
  chat.factory.lost = 'redirection';
  chat.factory.orders = [second(checking({ facts }))];
  await next(page).click();
  await expect(version(page)).toHaveText('Version 2');
  chat.factory.lost = undefined;
  chat.factory.orders = [{ ...second(checking({ facts: [...facts, { kind: 'submit', by: 'agent', at: now }] })), movedAt: now + 2 }];
  await expect(version(page)).toHaveText('Version 2arrivée à 08:45');
});

for (const [width, height] of [[1440, 700], [390, 844]])
  test(`Another version moves nothing of the one that is read until it is asked for, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { chat, pull } = await read(page, mending());
    const change = part(page, 'Changement');
    await expect(change).toContainText('afterLogin.ts');
    await expect(agent(page)).toContainText('Corrige');
    await scrolls(sheet(page), 160);
    const shows = async () => ({
      page: await sheet(page).locator('.order-body').innerText(),
      steps: await steps(page).evaluateAll((all) => all.map((one) => one.ariaLabel)),
      at: await top(page),
    });
    const before = await shows();
    const own = () => chat.factory.calls.filter((q) => 'order' in q).length;
    const reads = own();
    pull.head = '2'.repeat(40);
    pull.files = [changed('src/auth/returnTo.ts', {}, 'return')];
    chat.factory.orders = [second(checking())];
    await expect(next(page)).toBeVisible();
    await expect.poll(own).toBeGreaterThan(reads);
    await poll(page);
    await expect(agent(page), 'who works on it goes on').toContainText('Attend les contrôles');
    await expect(sheet(page).locator('[role=status].sr-only')).toContainText('Version 2 est là');
    await expect.poll(shows).toEqual(before);

    await next(page).click();
    await expect(title(page)).toBeFocused();
    await expect.poll(() => top(page)).toBe(0);
    await expect(next(page)).toHaveCount(0);
    await expect(version(page)).toHaveText(/^Version 2/);
    await stepsAre(page).toEqual(['Résultat, à venir', 'Changement, 1 à lire, fait', 'Contrôles, en cours', 'Relecture, à venir', 'Fusion, à venir']);
    await expect(change).toContainText('returnTo.ts');
    await expect(change).not.toContainText('afterLogin.ts');
  });

test('The other work on its files is told as of now, also beside a version that is kept', { tag: '@flow' }, async ({ page }) => {
  const other = (number: number, title: string, file: string) => ({ kind: 'pr' as const, number, url: `https://github.com/atelier/portail/pull/${number}`, title, files: [file] });
  const { chat, pull } = await read(page, ready({ overlaps: [other(8, 'Refaire la connexion', 'src/auth/afterLogin.ts')] }));
  const change = part(page, 'Changement');
  const others = change.getByRole('region', { name: 'Travaux voisins' }).getByRole('listitem');
  await expect(others).toHaveText(['Refaire la connexion · PR #8 : src/auth/afterLogin.ts']);
  await expect(change).toContainText('login.spec.ts');

  pull.head = '2'.repeat(40);
  pull.files = [changed('src/auth/returnTo.ts', {}, 'return')];
  const came = second(ready({ overlaps: [other(9, 'Trier les routes', 'src/routes.ts')] }));
  chat.factory.orders = [came];
  await expect(next(page)).toBeVisible();
  await expect(others).toHaveText(['Trier les routes · PR #9 : src/routes.ts']);
  await poll(page);
  await expect(version(page)).toContainText('Version 1');
  await expect(change).toContainText('login.spec.ts');
  await expect(change).not.toContainText('returnTo.ts');
  await expect(act(page).getByRole('button', { name: 'Lire la version 2' })).toBeVisible();

  chat.factory.orders = [{ ...came, overlaps: [] }];
  await expect(others).toHaveCount(0);
  await expect(version(page)).toContainText('Version 1');

  await next(page).click();
  await expect(version(page)).toHaveText(/^Version 2/);
  await expect(change).toContainText('returnTo.ts');
});

for (const [how, one, then, reads, says] of [
  ['merges a version', ready(), second(ready()), 'Lire la version 2', 'Version 2 est là'],
  ['settles an objection to a version', contested(), second(contested()), 'Lire la version 2', 'Version 2 est là'],
  ['merges a commit', ready(), { ...second(ready()), tally: ready().tally }, 'Lire le nouveau commit', 'Un nouveau commit est là'],
] as const)
  test(`Nobody ${how} that their page did not show: its act leads there first`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { chat, holdRequest } = await read(page, one);
    const opens = holdRequest('open_web_link');
    const decide = act(page).getByRole('link', { name: 'Fusionner #241' }).or(act(page).getByRole('button', { name: 'Aller à l’objection' }));
    await expect(decide).toBeVisible();
    chat.factory.orders = [then];
    const first = act(page).getByRole('button', { name: reads });
    await expect(first).toBeVisible();
    await expect(next(page, says)).toBeVisible();
    await expect(decide).toHaveCount(0);
    /** The act has taken the place of another one. The owner reads what came before pressing it. */
    await page.clock.fastForward(1000);
    if (how === 'merges a commit') {
      await first.click();
      await expect(decide).toBeVisible();
      /** A busy window can deliver the second click after the guard against an unexpected new act has expired. */
      await page.clock.fastForward(1000);
      await decide.dispatchEvent('click', { detail: 2 });
    } else await first.dblclick();
    await expect(decide).toBeVisible();
    await expect(version(page).getByRole('button')).toHaveCount(0);
    /** The second press of a double one was not for it, the next one is. */
    await expect.poll(() => opens.calls() + chat.factory.acted.length).toBe(0);
    await decide.press('Enter');
    if (how === 'settles an objection to a version') {
      await expect(sheet(page).locator('[data-part=objection]')).toBeFocused();
      await page.keyboard.press('Enter');
      await expect.poll(() => opens.calls() + chat.factory.acted.length).toBe(0);
    } else {
      await expect.poll(() => opens.calls() + chat.factory.acted.length).toBe(1);
    }
  });

test('Files that Fleet has not checked yet are not merged, and are not read twice once it has', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull } = await read(page, ready());
  const merge = act(page).getByRole('link', { name: 'Fusionner #241' });
  await expect(merge).toBeVisible();
  pull.head = '2'.repeat(40);
  pull.files = [changed('src/auth/returnTo.ts', {}, 'return')];
  await poll(page);
  await next(page, 'Un nouveau commit est là').click();
  await expect(part(page, 'Changement')).toContainText('returnTo.ts');
  await expect(act(page)).toContainText('Fleet n’a pas encore contrôlé ce commit.');
  await expect(merge).toHaveCount(0);

  chat.factory.orders = [second(ready())];
  await expect(merge).toBeVisible();
  await expect(version(page)).toHaveText(/^Version 2/);
  await expect(version(page).getByRole('button')).toHaveCount(0);
});

test('Files that moved again while Fleet caught up with the ones before are read before the merge', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull } = await read(page, ready());
  const merge = act(page).getByRole('link', { name: 'Fusionner #241' });
  pull.head = '2'.repeat(40);
  await poll(page);
  await next(page, 'Un nouveau commit est là').click();
  await expect(act(page)).toContainText('Fleet n’a pas encore contrôlé ce commit.');
  pull.head = '3'.repeat(40);
  await poll(page);
  await expect(next(page, 'Un nouveau commit est là')).toBeVisible();
  chat.factory.orders = [second(ready())];
  await expect(agent(page)).toContainText('Prêt à fusionner');
  await expect(next(page)).toBeVisible();
  await expect(merge).toHaveCount(0);
  await next(page).click();
  await expect(act(page)).toContainText('Fleet n’a pas encore contrôlé ce commit.');
  await expect(merge).toHaveCount(0);
});

test('Files that came while the sheet was away are not merged before Fleet has checked them', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull } = await read(page, ready());
  await up(page);
  pull.head = '2'.repeat(40);
  pull.files = [changed('src/auth/returnTo.ts', {}, 'return')];
  await poll(page);
  await lineOf(page, 'redirection').click();
  await expect(part(page, 'Changement')).toContainText('returnTo.ts');
  await expect(act(page)).toContainText('Fleet n’a pas encore contrôlé ce commit.');
  const merge = act(page).getByRole('link', { name: 'Fusionner #241' });
  await expect(merge).toHaveCount(0);
  chat.factory.orders = [second(ready())];
  await expect(merge).toBeVisible();
});

test('A merge that waits for its commit still does once the files are out of reach', { tag: '@flow' }, async ({ page }) => {
  let gone = false;
  const { pull } = await read(page, ready(), { adjust: (board) => { if (gone) for (const group of board.prs?.groups ?? []) group.items = []; } });
  pull.head = '2'.repeat(40);
  await poll(page);
  await next(page, 'Un nouveau commit est là').click();
  const waits = act(page).getByText('Fleet n’a pas encore contrôlé ce commit.');
  await expect(waits).toBeVisible();
  gone = true;
  await poll(page);
  await expect(part(page, 'Changement')).not.toContainText('afterLogin.ts');
  await expect(waits).toBeVisible();
});

for (const [what, same] of [['commit', false], ['version of the same commit', true]] as const)
  test(`A review of the ${what} before is not shown under the next one`, { tag: '@flow' }, async ({ page }) => {
    const { chat } = await read(page, contested());
    const found = sheet(page).getByText('Une adresse d’un autre site est suivie après la connexion.');
    await expect(found).toBeVisible();
    chat.factory.lost = 'redirection';
    const later = second(contested({ reviews: [] }));
    chat.factory.orders = [same ? { ...later, pr: contested().pr } : later];
    await next(page).click();
    await expect(version(page)).toHaveText(/^Version 2/);
    await expect(found).toHaveCount(0);
    await expect(part(page, 'Relecture')).toBeVisible();
  });

test('A later version leaves the warning where it was read', { tag: '@flow' }, async ({ page }) => {
  const caution = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less.';
  const { chat } = await read(page, ready({ caution }));
  await expect(act(page)).toContainText('main n’exige aucun contrôle');
  const checks = part(page, 'Contrôles');
  const warning = checks.getByText('Preuve plus faible');
  await expect(warning).toBeVisible();
  const words = (await checks.textContent())!;
  chat.factory.orders = [second(ready({ caution }))];
  await expect(next(page)).toBeVisible();
  await expect(checks).toHaveText(words);
});

test('A late reply cannot erase the files of the version still being read', { tag: '@flow' }, async ({ page }) => {
  const { chat, pull, github } = await read(page, checking());
  const files = part(page, 'Changement');
  await expect(files).toContainText('afterLogin.ts');
  let answer = () => {};
  const held = new Promise<void>((done) => (answer = done));
  let asked = false;
  github.answer = () => {
    asked = true;
    return held;
  };
  pull.updatedAt = new Date(now + 1000).toISOString();
  await poll(page);
  await expect.poll(() => asked).toBe(true);
  pull.head = '2'.repeat(40);
  chat.factory.orders = [second(checking())];
  await expect(next(page)).toBeVisible();
  answer();
  await poll(page);
  await expect(files).toContainText('afterLogin.ts');
});

test('A disconnected start no longer counts or promises another try', { tag: '@flow' }, async ({ page }) => {
  const { state } = await read(page, starting({ movedAt: now - 60_000, createdAt: now - 60_000 }));
  await expect(part(page, 'Plan')).toContainText('Fleet essaie encore');
  state.offline = true;
  await poll(page);
  await expect(agent(page)).toContainText('Ce que tu lis date de');
  await expect(part(page, 'Plan')).not.toContainText(/Fleet lance|Fleet essaie encore|\d+ s/);
});

test('The first version shows by itself, and who comes back to a sheet has the last one', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, planning());
  await expect(version(page)).toHaveText('Lancépas encore de version');
  chat.factory.orders = [checking({ movedAt: now + 1 })];
  await expect(version(page)).toHaveText(/^Version 1/);
  await expect(version(page).getByRole('button')).toHaveCount(0);
  await visit(page, 'Aujourd’hui');
  await expect(sheet(page)).toHaveCount(0);
  chat.factory.orders = [{ ...second(ready()), movedAt: now + 2 }];
  await expect(inHand(page, 'Corriger')).toContainText('Prêt à fusionner');
  await inHand(page, 'Corriger').click();
  await expect(version(page)).toHaveText(/^Version 2/);
  await expect(version(page).getByRole('button')).toHaveCount(0);
  await expect(act(page).getByRole('link', { name: 'Fusionner #241' })).toBeVisible();
});

test('An agent that goes on once its order is ready is not said to be done', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready(), { subjects: [{ ...worker, activity: { tool: 'Bash', at: new Date().toISOString(), stalled: false } }] });
  await expect(agent(page)).toContainText('Travaille encore');
  await expect(agent(page)).toContainText('Bash');
  await expect(agent(page)).not.toContainText(/A fini|20 min/);
});

test('An order that is over says so where its act was, with what its merge did not wait for', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready());
  /** It is as far as its place along the top says. */
  const rings = () => Promise.all([act(page), here(page)].map((one) => one.locator('[data-part=ring]').innerHTML()));
  const asItsPlace = () => expect.poll(async () => new Set(await rings()).size).toBe(1);
  await asItsPlace();
  chat.factory.orders = [merged()];
  const end = agent(page).getByRole('region', { name: 'Fusionné' });
  await expect(end.getByRole('heading', { name: 'Fusionné' })).toBeVisible();
  await asItsPlace();
  await expect(end).toContainText('Fleet s’arrête là et ne déploie rien.');
  await expect(end).toContainText('Fusionné alors qu’il manquait encore ceci : relecture de la logique.');
  await expect(sheet(page).locator('header').first()).toContainText(/fusionné à \d\d:\d\d/);
  await (await other(page, 'Temps et jetons')).waitFor();
  await expect(page.getByRole('menuitem'), 'nothing is left to stop').toHaveText(['Temps et jetons', 'Voir son travail', 'En parler à Fleet']);
  await page.keyboard.press('Escape');
  chat.factory.orders = [{ ...merged(), phase: 'abandoned' }];
  await expect(agent(page).getByRole('region', { name: 'Abandonné' }).getByRole('heading', { name: 'Abandonné' })).toBeVisible();
  await asItsPlace();
  await expect(sheet(page).locator('header').first()).toContainText(/abandonné à \d\d:\d\d/);
  await expect(steps(page).first(), 'nothing is told of what it was to show').toHaveAccessibleName('Résultat, sans réponse');
});

const unchecked = 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less.';

test('What a merge goes without is named in its foot, the gravest first, and each name leads to its place', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready({
    action: `merge ${pr.url} on GitHub; includes 2 Chief-approved waivers`, caution: unchecked,
    pr: { ...pr, checks: passed('build'), weakened: ['tests/login.test.ts (deleted)'], optional: { failed: ['visuel'], more: 0, running: false, whole: true } },
    expectations: [
      { name: 'mustNotChange', text: 'Les mots de passe.', state: 'unchecked', place: null }, { name: 'expected', text: 'On revient à la page demandée.', state: 'contradicted', place: 'src/routes.ts:4' },
    ],
  }));
  const names = [
    ['Contredit par la relecture : On revient à la page demandée', 'Résultat'], ['La PR supprime un fichier de tests : tests/login.test.ts', 'Changement'],
    ['Le Chief a levé 2 objections graves', 'Relecture'], ['main n’exige aucun contrôle', 'Contrôles'], ['Non vérifié : Les mots de passe', 'Résultat'],
    ['Contrôle facultatif en échec : visuel', 'Contrôles'], ['2 remarques à lire', 'Relecture'], ['3 fichiers à lire', 'Changement'],
  ];
  await expect(act(page).getByRole('button')).toHaveText(names.map(([says]) => says));
  await expect(act(page).locator('[data-part=points] > p'), 'what is proved says no more than it is').toHaveText(['1 contrôle a tourné et passe', 'Relecture : rien d’autre de bloquant']);
  await expect(act(page).getByRole('heading')).toHaveText('Prêt, à regarder');
  await expect(here(page)).toContainText('Prêt, à regarder');
  await expect(part(page, 'Relecture')).toContainText('Le Chief a levé 2 objections graves à ta place, en répondant à son agent.');
  for (const [says, to] of names) {
    await act(page).getByRole('button', { name: `${says}, dans ${to}`, exact: true }).click();
    await expect(part(page, to).getByRole('heading', { level: 2 }), says).toBeFocused();
  }
});

test('Once each file is read, the foot says so, and nothing of the files of another version', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready({ remarks: 0 }));
  const files = act(page).locator('[data-part=points] > *').last();
  for (const left of ['3 fichiers à lire', '2 fichiers à lire', '1 fichier à lire']) {
    await expect(files).toHaveText(left);
    await page.keyboard.press('l');
  }
  await expect(files).toHaveText('Plus aucun fichier à lire');
  chat.factory.orders = [ready({ remarks: 0, movedAt: Date.now(), pr: { ...pr, checks: passed('build', 'types', 'tests'), head: '2'.repeat(40) } })];
  await expect(files).toHaveText('Relecture : rien de bloquant');
  await expect(act(page).getByRole('button')).toHaveText(['Les fichiers affichés sont ceux d’une autre version', 'Lire le nouveau commit']);
});

test('What is known of a merge says the hour that it is of, once nothing newer is read', { tag: '@flow' }, async ({ page }) => {
  const { chat, state } = await read(page, ready());
  const says = act(page).getByRole('heading');
  const merge = act(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' });
  const stands = async (old: boolean, when: string) => {
    await expect(says, when).toHaveText(old ? 'Prêt, d’après l’état de 08:45' : 'Prêt à fusionner');
    await expect(act(page).locator('[data-part=ring]'), when).toHaveAttribute('data-tone', old ? 'muted' : 'attention');
    await expect(merge, `${when}, its act opens GitHub alone`).toBeEnabled();
    await expect(sheet(page).getByText('Il ne manque que ta fusion.'), `${when}, for who hears it`).toHaveText(old ? / à lire\. État de 08:45$/ : / à lire$/);
  };
  await stands(false, 'at first');
  state.offline = true;
  await poll(page);
  await stands(true, 'without a connection');
  state.offline = false;
  await poll(page);
  await stands(false, 'back');
  chat.factory.failure = 'timeout';
  chat.factory.orders = [ready({ movedAt: now + 1 })];
  await expect(sheet(page)).toContainText('Fleet ne répond pas');
  await stands(true, 'while Fleet gives no order');
});

test('An order that nothing gives any more is opened, and no longer merged', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready());
  const opens = async (when: string) => {
    await expect(act(page).getByRole('heading'), when).toHaveText(/^Prêt, d’après l’état de \d\d:\d\d$/);
    await expect(act(page).getByRole('link'), when).toHaveAccessibleName('Ouvrir #241 sur GitHub');
  };
  const failed = sheet(page).getByText('L’ordre redirection n’a pas pu être lu');
  chat.factory.slow = 'redirection';
  chat.factory.orders = [];
  await opens('while it is read by itself');
  await expect(failed).toHaveCount(0);
  chat.factory.lost = 'redirection';
  chat.factory.slow = undefined;
  await expect(failed).toBeVisible();
  await opens('once it cannot be');
});

test('The act that opens a PR says then that it waits for GitHub, and opens it again', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await read(page, ready());
  const browser = await links(page);
  const merge = act(page).getByRole('link');
  await merge.click();
  await page.clock.runFor(300);
  await expect(merge).toHaveAccessibleName('Attend GitHub… Ouvrir à nouveau la PR #241');
  await expect(merge.locator('[data-part=turning]')).toBeVisible();
  await merge.press('Enter');
  await expect.poll(() => browser.opened).toEqual([pr.url, pr.url]);
  await page.clock.runFor(61_000);
  await expect(merge, 'its owner left it as it was').toHaveAccessibleName('Fusionner #241 sur GitHub');

  browser.refuses = true;
  await merge.click();
  await expect(act(page).getByRole('status')).toHaveText(`Ouverture impossible · ${pr.url}`);
  await page.clock.runFor(300);
  await expect(merge, 'nothing is on its way').toHaveAccessibleName('Fusionner #241 sur GitHub');
  await expect.poll(() => browser.opened).toHaveLength(2);
});

const tri = contested({ id: 'tri', title: 'Garder le tri', threadId: 't9' });
/** The app on an order that can be merged, while another work waits. */
async function followed(page: Page) {
  const rig = await works(page, [ready(), tri]);
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  await expect(act(page).getByRole('link')).toBeVisible();
  return rig;
}
const onward = (page: Page) => act(page).getByRole('button', { name: 'Suivant : Garder le tri' });

test('From an order that is merged one goes on to the next work that waits, and it leaves the hand', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await followed(page);
  await act(page).getByRole('link').focus();
  chat.factory.orders = [merged(), tri];
  await expect(onward(page), 'where the act was').toBeFocused();
  await expect(act(page).getByRole('button')).toHaveText(['Fermer l’onglet', 'Suivant : Garder le tri']);
  await expect(act(page)).toContainText('Fleet s’arrête là et ne déploie rien.');
  await page.keyboard.press('Enter');
  await expect(title(page)).toHaveText('Garder le tri');
  await expect(title(page)).toBeFocused();
  await expect(here(page)).toContainText('Garder le tri');
  await expect(inHand(page, 'Corriger la redirection')).toHaveCount(0);
});

test('A press meant for one next work cannot open another', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await followed(page);
  await page.clock.pauseAt(now + 60_000);
  chat.factory.orders = [merged(), tri];
  await expect(onward(page)).toBeVisible();
  await page.clock.runFor(300);
  const other = contested({ id: 'notes', threadId: 't10', title: 'Garder les notes' });
  chat.factory.orders = [merged(), other];
  const next = act(page).getByRole('button', { name: 'Suivant : Garder les notes' });
  await next.click();
  await expect(title(page)).toHaveText('Corriger la redirection après la connexion');
  await next.press('Enter');
  await expect(title(page)).toHaveText('Garder les notes');
});

test('Opening an older reading never starts the wait for a merge', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await read(page, ready());
  const browser = await links(page);
  chat.factory.slow = 'redirection';
  chat.factory.orders = [];
  await act(page).getByRole('link', { name: 'Ouvrir #241 sur GitHub' }).press('Enter');
  await expect.poll(() => browser.opened).toEqual([pr.url]);
  await page.clock.runFor(300);
  chat.factory.slow = undefined;
  chat.factory.orders = [ready({ movedAt: now + 1 })];
  await expect(act(page).getByRole('heading')).toHaveText('Prêt à fusionner');
  await expect(act(page).getByRole('link')).toHaveAccessibleName('Fusionner #241 sur GitHub');
});

test('A long next title stays inside the margin of a small desk', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  const { chat } = await followed(page);
  const title = 'Garder le tri quand on revient à la liste après avoir lu un ordre';
  chat.factory.orders = [merged(), { ...tri, title }];
  const next = act(page).getByRole('button', { name: `Suivant : ${title}` });
  await expect(next).toBeInViewport({ ratio: 1 });
  await expect.poll(() => next.evaluate((el) => el.getBoundingClientRect().right <= el.parentElement!.getBoundingClientRect().right + 1)).toBe(true);
  const close = act(page).getByRole('button', { name: 'Fermer l’onglet' });
  await expect.poll(() => close.evaluate((el) => {
    const text = document.createRange();
    text.selectNodeContents(el);
    return text.getClientRects().length;
  })).toBe(1);
});

test('A press that was meant for the merge does nothing of what takes its place, and a key does', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat } = await followed(page);
  await page.clock.pauseAt(now + 60_000);
  chat.factory.orders = [merged(), tri];
  await expect(onward(page)).toBeVisible();
  for (const [when, falls] of [['at once', true], ['a moment later', false]] as const) {
    await onward(page).click();
    await expect(title(page), when).toHaveText(falls ? 'Corriger la redirection après la connexion' : 'Garder le tri');
    if (falls) await page.clock.runFor(300);
  }
});

test('The tab of a merged order closes from its foot, and where nothing waits it leads nowhere else', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready(), { adjust: ({ prs }) => void Object.assign(prs!, { groups: [], requests: [] }) });
  await act(page).getByRole('link').focus();
  chat.factory.orders = [merged({ missingAtMerge: [], evidence: evidence() })];
  await expect(act(page).getByRole('heading')).toHaveText('Fusionné');
  await expect(act(page), 'the focus of the act that left').toBeFocused();
  await expect(act(page)).not.toContainText('il manquait encore');
  await expect(act(page).getByRole('button')).toHaveText(['Fermer l’onglet']);
  await act(page).getByRole('button', { name: 'Fermer l’onglet' }).press('Enter');
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
  await expect(inHand(page, 'Corriger la redirection')).toHaveCount(0);
});

test('A merge that did not wait for its checks says so from its line alone', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready());
  chat.factory.lost = 'redirection';
  chat.factory.orders = [merged({ evidence: evidence({ 'checks.required': { state: 'missing', why: 'tests failed' }, 'review.logic': { state: 'missing' } }) })];
  await expect(act(page)).toContainText('Fusionné alors qu’il manquait encore ceci : contrôles de GitHub, relecture de la logique.');
  await stepsAre(page).toEqual([expect.stringMatching(/^Résultat/), expect.stringMatching(/^Changement/), 'Contrôles, arrêté ici', 'Relecture, arrêté ici', 'Fusion, fait']);
});

test('A merge that left no record of what it did not wait for accuses nothing', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready());
  chat.factory.orders = [merged({ missingAtMerge: null })];
  await expect(act(page).getByRole('heading')).toHaveText('Fusionné');
  await expect(act(page)).not.toContainText('il manquait encore');
});

/** What moves in the foot and in its place among the works, each at its start: a test reads it there. */
async function closing(page: Page) {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.addInitScript(() => {
    const { animate } = Element.prototype;
    Element.prototype.animate = function (...how) {
      const move = animate.apply(this, how);
      if (this.closest('[data-part=act], [data-part=ring]')) move.pause();
      return move;
    };
  });
  return () =>
    page.evaluate(() =>
      document.getAnimations().flatMap(({ effect }) => {
        const { target } = effect as KeyframeEffect;
        const where = target!.closest('[data-part=act]') ? 'foot' : target!.closest('[data-part=ring]') && 'place';
        return where && effect!.getComputedTiming().endTime !== Infinity ? [`${where}: ${target!.localName}`] : [];
      }).sort(),
    );
}
const closed = (page: Page) => act(page).getByRole('img', { name: 'Étape 5 sur 5, faite : fusion' });
const ringOf = (where: string) => [`${where}: circle`, `${where}: circle`, `${where}: path`];

test('An order that is merged closes its ring over its new title, where its owner sees it', { tag: '@flow' }, async ({ page }) => {
  const moves = await closing(page);
  const { chat } = await followed(page);
  chat.factory.orders = [merged(), tri];
  await expect(closed(page)).toBeVisible();
  await expect.poll(moves).toEqual([...ringOf('foot').slice(0, 2), 'foot: h2', 'foot: path', ...ringOf('place')]);
});

test('With less motion a merge is there at once', { tag: '@flow' }, async ({ page }) => {
  const moves = await closing(page);
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const { chat } = await followed(page);
  chat.factory.orders = [merged(), tri];
  await expect(closed(page)).toBeVisible();
  await expect.poll(moves).toEqual([]);
});

test('An order that was merged behind another page is found so', { tag: '@flow' }, async ({ page }) => {
  const moves = await closing(page);
  const { chat } = await followed(page);
  await today(page).click();
  chat.factory.orders = [merged(), tri];
  await expect(inHand(page, 'Corriger la redirection')).toContainText('Fusionné');
  await inHand(page, 'Corriger la redirection').click();
  await expect(closed(page)).toBeVisible();
  await expect.poll(moves).toEqual([]);
});

test('A daemon that takes no act is asked for none', { tag: '@flow' }, async ({ page }) => {
  await read(page, contested(), { prepare: ({ factory }) => void (factory.acts = false) });
  await expect(act(page)).toContainText('Prêt, sauf une objection');
  const card = sheet(page).locator('[data-part=objection]');
  await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
  await expect(card.getByRole('button', { name: 'Faire vérifier', exact: true })).toBeDisabled();
  await (await other(page, 'Temps et jetons')).waitFor();
  await expect(page.getByRole('menuitem')).toHaveText(['Temps et jetons', 'Voir son travail', 'En parler à Fleet']);
});

test('An act that did not leave says why, over what it stands on', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, contested({ caution: 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less.' }));
  chat.factory.refusal = 'order redirection moved';
  const card = sheet(page).locator('[data-part=objection]');
  await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
  await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
  await card.getByRole('button', { name: 'Faire vérifier', exact: true }).press('Enter');
  await expect(card).toContainText('order redirection moved');
  await expect(act(page)).not.toContainText('order redirection moved');
  await expect(act(page)).toContainText('main n’exige aucun contrôle');
  await expect(card.getByRole('button', { name: 'Faire vérifier', exact: true })).toBeFocused();
});

test('The question that puts an order aside leaves once another one did it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, ready());
  await (await other(page, 'Suspendre…')).click();
  await expect(page.getByRole('alertdialog')).toBeVisible();
  chat.factory.orders = [ready({ movedAt: Date.now(), who: 'nobody', suspended: 'Plus tard.', action: 'suspended, `fleet order resume redirection` takes it up again: Plus tard.', acts: ['resume'] })];
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(act(page).getByRole('button', { name: 'Reprendre' })).toBeVisible();
});

test('What held an order is offered to its owner only while it is theirs to lift, and one that is put aside is taken up again', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await read(page, contested());
  await expect(act(page).getByRole('button', { name: 'Aller à l’objection' })).toBeVisible();
  await expect(sheet(page).locator('[data-part=objection]')).toBeVisible();
  chat.factory.orders = [contested({ movedAt: Date.now(), who: 'fleet', action: 'reads the PR again after its start', stale: true })];
  await expect(agent(page)).toContainText('Relit la PR');
  await expect(act(page).getByRole('button')).toHaveCount(0);
  await expect(sheet(page).locator('[data-part=objection]')).toHaveCount(0);

  const broken = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry redirection`';
  chat.factory.orders = [reviewing({ movedAt: Date.now() + 1, who: 'owner', hold: broken, action: broken })];
  await expect(sheet(page).getByRole('button', { name: 'Relancer la relecture' })).toBeVisible();
  chat.factory.orders = [reviewing({ movedAt: Date.now() + 2, who: 'nobody', hold: broken, suspended: 'Plus tard.', action: 'suspended, `fleet order resume redirection` takes it up again: Plus tard.', acts: ['resume'] })];
  await expect(act(page).getByRole('button')).toHaveText(['Reprendre']);
});

test('An act that waits shows over the talk where its page is small, then leaves the focus to it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  const { chat, holdRequest } = await read(page, ready());
  await agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' }).click();
  await expect(act(page)).toBeHidden();
  await (await other(page, 'Suspendre…')).click();
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Plus tard.');
  const held = holdRequest('order');
  await ask.getByRole('button', { name: 'Suspendre' }).click();
  await ask.getByRole('button', { name: 'Fermer' }).click();
  const waits = act(page).getByRole('button', { name: 'Suspension…' });
  await expect(waits).toBeInViewport({ ratio: 1 });
  await expect(waits).toBeFocused();
  held.pass();
  await expect.poll(() => chat.factory.acted.length).toBe(1);
  await expect(act(page)).toBeHidden();
  await expect(agent(page).getByRole('region', { name: 'Échange avec Claude' })).toBeFocused();
});

test('What takes the place of an act that is done leaves the focus on it', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await read(page, contested());
  const card = sheet(page).locator('[data-part=objection]');
  await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
  await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
  const held = holdRequest('order');
  await card.getByRole('button', { name: 'Faire vérifier', exact: true }).press('Enter');
  await expect(card.getByRole('button', { name: 'Demande…' })).toBeFocused();
  held.pass();
  await expect(act(page).getByRole('button')).toHaveCount(0);
  await expect(act(page)).toBeFocused();
});

test('An act that comes while one writes leaves the field to them', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { chat } = await read(page, checking());
  await field(page).focus();
  chat.factory.orders = [ready({ movedAt: now + 1 })];
  await expect(step(page, 'Fusion')).toHaveAccessibleName('Fusion, à toi');
  await expect(act(page).getByRole('link', { name: 'Fusionner #241' })).toBeVisible();
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toBeInViewport();
});

test('Where nobody can write to an agent, its act stands alone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await read(page, ready(), { adjust: (board) => void (board.desktop.agentDialogue = undefined) });
  await expect(act(page).getByRole('link', { name: 'Fusionner #241' })).toBeVisible();
  await expect(act(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' })).toHaveCount(0);
});

test('An agent that ends while its owner writes to it leaves the focus to its words, and keeps the message', { tag: '@flow' }, async ({ page }) => {
  const { subjects } = await read(page, reviewing());
  await field(page).fill('Garde aussi le tri');
  await expect(field(page)).toBeFocused();
  Object.assign(subjects[0], { state: 'resolved', pane: null });
  await poll(page);
  await expect(agent(page)).toContainText('Cet agent a fini.');
  await expect(field(page)).toHaveCount(0);
  await expect(agent(page).getByRole('region', { name: /^Ce que dit / })).toBeFocused();
});

test('A step leads to its part under the steps, and the part that is read names its step', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await read(page, checking({ pr: { ...pr, checks: [...passed('build', 'types', 'lint', 'docs', 'unit'), { name: 'tests', state: 'running' }] } }));
  await stepsAre(page).toEqual(['Résultat, à venir', 'Changement, 3 à lire, fait', 'Contrôles, en cours', 'Relecture, à venir', 'Fusion, à venir']);
  await expect(current(page)).toHaveText(/^Résultat/);
  await step(page, 'Contrôles').click();
  await expect(part(page, 'Contrôles').getByRole('heading', { level: 2 })).toBeFocused();
  await expect(current(page)).toHaveText(/^Contrôles/);
  await expect.poll(async () => {
    const [row, name] = await Promise.all([sheet(page).locator('.order-steps').boundingBox(), part(page, 'Contrôles').boundingBox()]);
    return Math.round(name!.y - row!.y - row!.height);
  }, 'just under them').toBe(0);
  const there = await top(page);
  await scrolls(sheet(page), 0);
  await expect(current(page)).toHaveText(/^Résultat/);
  await scrolls(sheet(page), there);
  await expect(current(page), 'by hand too').toHaveText(/^Contrôles/);
  /** The page ends before this one can go under them. */
  await page.setViewportSize({ width: 1280, height: 760 });
  await step(page, 'Relecture').click();
  await expect(current(page)).toHaveText(/^Relecture/);
  await expect(part(page, 'Relecture')).toBeInViewport({ ratio: 1 });
  await scrolls(sheet(page), 0);
  await expect(current(page)).toHaveText(/^Résultat/);
  await steps(page).last().click();
  await expect(agent(page).getByRole('region', { name: 'La suite' })).toBeFocused();
  await expect(current(page)).toHaveText(/^Fusion/);
});

/** The control that has the focus on the sheet, and what of the page hides some of it. Nothing once the focus is out. */
const reached = (page: Page) =>
  sheet(page).evaluate((box) => {
    const el = document.activeElement!;
    if (!box.contains(el) || el === box) return null;
    const { left, right, top, bottom } = el.getBoundingClientRect();
    const view = box.getBoundingClientRect();
    const over = [...box.querySelectorAll('.order-steps, .order-who, .order-foot')].filter((one) => {
      const at = one.getBoundingClientRect();
      return getComputedStyle(one).position === 'sticky' && !one.contains(el) && at.left < right - 1 && at.right > left + 1 && at.top < bottom - 1 && at.bottom > top + 1;
    });
    const name = el.getAttribute('aria-label') ?? el.textContent!.trim().slice(0, 40);
    return { name, hidden: [...over.map((one) => one.className), ...(top < view.top - 1 || bottom > view.bottom + 1 ? ['edge'] : [])] };
  });
for (const [width, height] of [[1440, 900], [1024, 700], [390, 844], [844, 390]])
  test(`What Tab reaches on a sheet shows whole, both ways, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await read(page, ready());
    await expect(part(page, 'Changement')).toContainText('routes.ts');
    for (const key of ['Tab', 'Shift+Tab']) {
      const names: string[] = [];
      for (let i = 0; i < 60; i++) {
        await page.keyboard.press(key);
        const one = await reached(page);
        if (!one) break;
        names.push(one.name);
        await expect.poll(async () => (await reached(page))?.hidden, `${key} to ${one.name}`).toEqual([]);
      }
      expect(names, key).toEqual(expect.arrayContaining(['Résultat, montré', 'Fusion, à toi', ...(key === 'Tab' ? [] : ['Usine', 'Autres actions'])]));
      expect(names.length, key).toBeGreaterThan(11);
    }
  });

test('What stays in place takes the focus without moving the page', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await read(page, ready());
  await expect(part(page, 'Changement')).toContainText('routes.ts');
  await scrolls(sheet(page), 300);
  for (const one of [steps(page).first(), steps(page).last(), agent(page).getByRole('button', { name: 'Échange', exact: true }), field(page), agent(page).getByRole('link', { name: 'Fusionner #241' })]) {
    await one.focus();
    await expect(one).toBeFocused();
    await page.evaluate(() => new Promise(requestAnimationFrame));
    expect(await top(page), await one.evaluate((el) => el.ariaLabel ?? el.textContent!)).toBe(300);
  }
});

test('Writing to the agent of an order moves nothing of its sheet, and one button is filled at a time', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 600 });
  await read(page, ready());
  await expect(part(page, 'Changement')).toContainText('routes.ts');
  const merge = agent(page).getByRole('link', { name: 'Fusionner #241' });
  const send = agent(page).getByRole('button', { name: 'Envoyer à Claude' });
  const ink = await merge.evaluate((el) => getComputedStyle(el).backgroundColor);
  await expect(send).not.toHaveCSS('background-color', ink);
  await scrolls(sheet(page), 120);
  await expect.poll(() => top(page), 'before focus').toBe(120);
  await field(page).focus();
  await expect(field(page)).toBeFocused();
  expect(await top(page), 'at the focus').toBe(120);
  for (const line of ['Garde aussi le tri dans l’adresse,', 'sinon un lien partagé', 'ne montre pas le même ordre.']) {
    await page.keyboard.type(line);
    await page.keyboard.press('Shift+Enter');
  }
  await expect(send).toHaveCSS('background-color', ink);
  await expect(merge).not.toHaveCSS('background-color', ink);
  expect(await top(page), 'after a few lines').toBe(120);
  await field(page).fill('');
  await expect(merge).toHaveCSS('background-color', ink);
});

test('The whole talk opens in the place of the last words, beside the sheet, and shows the message that leaves', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, ready());
  const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
  const open = agent(page).getByRole('button', { name: 'Échange', exact: true });
  await open.click();
  await expect(talk).toContainText('Les trois corrections sont faites.');
  await expect(part(page, 'Résultat')).toBeInViewport();
  await page.keyboard.press('Escape');
  await expect(talk).toHaveCount(0);
  await expect(title(page), 'the sheet stays').toBeVisible();

  await field(page).fill('Garde aussi le tri dans l’adresse.');
  await field(page).press('Enter');
  await expect(talk).toContainText('Garde aussi le tri dans l’adresse.');
  await expect(field(page)).toHaveValue('');
  says(rig, worker.id, 'C’est fait, le tri est gardé lui aussi.');
  await poll(page);
  await expect(talk).toContainText('C’est fait, le tri est gardé lui aussi.');
  await agent(page).getByRole('button', { name: 'Fermer l’échange' }).click();
  await expect(agent(page).getByRole('region', { name: 'Ce que dit Claude' })).toContainText('C’est fait, le tri est gardé lui aussi.');
});

for (const [width, height] of [[1280, 700], [800, 700]])
  test(`A long talk opens on its last words, at ${width} × ${height}, and each new one shows`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await works(page, [ready()]);
    const words = (n: number) => `Réponse ${n}. ` + 'Le filtre reste dans l’adresse de la page, et un lien partagé montre la même liste. '.repeat(4);
    const say = (n: number) => says(rig, worker.id, words(n), now + n);
    for (let n = 1; n < 12; n++) say(n);
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').click();
    await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    const last = (n: number) => talk.getByText(`Réponse ${n}.`);
    await expect(last(11)).toBeInViewport();
    await expect(last(1)).not.toBeInViewport();
    if (width > 900) expect(await top(page), 'the sheet stays beside it').toBe(0);
    say(12);
    await poll(page);
    await expect(last(12)).toBeInViewport();
  });

test('Escape leaves the message, then the whole talk, then the sheet', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready());
  const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
  await agent(page).getByRole('button', { name: 'Échange', exact: true }).click();
  await field(page).fill('Garde le tri');
  await page.keyboard.press('Escape');
  await expect(title(page)).toBeFocused();
  await expect(talk).toBeVisible();
  await expect(field(page)).toHaveValue('Garde le tri');
  await page.keyboard.press('Escape');
  await expect(talk).toHaveCount(0);
  await expect(title(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toHaveCount(0);
});

test('What leads to a part of a sheet takes the talk from over it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 800, height: 900 });
  await read(page, ready(), { prepare: (chat) => void chat.turns.push(said('Lis `redirection:reviewing`.', now)) });
  const write = agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' });
  await write.click();
  await expect(field(page), 'ready to be written in').toBeFocused();
  await expect(part(page, 'Relecture')).toBeHidden();
  await visit(page, 'Aujourd’hui');
  await page.locator('[data-part=open-exchange]').click();
  await page.getByRole('link', { name: 'Ouvrir l’ordre Corriger la redirection après la connexion, Relecture' }).click();
  await expect(part(page, 'Relecture').getByRole('heading', { level: 2 })).toBeFocused();

  /** Beside it, the talk covers the act alone. */
  await page.setViewportSize({ width: 844, height: 390 });
  await write.click();
  await expect(act(page)).toBeHidden();
  await steps(page).last().click();
  await expect(act(page)).toBeFocused();
  await expect(act(page)).toBeInViewport({ ratio: 1 });
});

/** Which lines of the list slid to another place since the window opened. */
async function slides(page: Page) {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.addInitScript(() => {
    const slid: string[] = [];
    Object.assign(window, { slid });
    const { animate } = Element.prototype;
    Element.prototype.animate = function (...how) {
      if (this instanceof HTMLElement && this.dataset.order) slid.push(this.dataset.order);
      return animate.apply(this, how);
    };
  });
  return () => page.evaluate(() => (window as unknown as { slid: string[] }).slid);
}

test('A line that changes place slides there, and the ones that stay do not, in a list that was drawn before it showed', { tag: '@flow' }, async ({ page }) => {
  const slid = await slides(page);
  const [first, second, last] = ['un', 'deux', 'trois'].map((id) => reviewing({ id, title: `Travail ${id}`, threadId: undefined, pr: null }));
  const { chat } = await works(page, [first, second, last]);
  await visit(page, 'Usine');
  const lines = page.getByRole('list', { name: 'Ordres' }).locator('[data-order]');
  await expect(lines).toHaveCount(3);
  chat.factory.orders = [first, { ...second, ...contested({ expectations: undefined }), id: 'deux', title: 'Travail deux' }, last];
  await poll(page);
  await expect(lines.first()).toContainText('Travail deux');
  expect(await slid()).toEqual(['deux', 'un']);
});

test('Leaving a sheet leads back to its line, where the list was', { tag: '@flow' }, async ({ page }) => {
  const slid = await slides(page);
  const others = Array.from({ length: 24 }, (_, i) => reviewing({ id: `autre-${i}`, title: `Autre travail ${i}`, threadId: undefined, pr: null }));
  await works(page, [...others, checking()]);
  await visit(page, 'Usine');
  const line = lineOf(page, 'redirection');
  const place = () => line.evaluate((el) => Math.round(el.getBoundingClientRect().top));
  await line.scrollIntoViewIfNeeded();
  const before = await place();
  for (const leave of [() => page.keyboard.press('Escape'), () => sheet(page).getByRole('button', { name: 'Usine' }).click()]) {
    await line.click();
    await expect(title(page)).toBeFocused();
    await expect(line).toBeHidden();
    await leave();
    await expect(sheet(page)).toHaveCount(0);
    await expect(line).toBeFocused();
    await expect.poll(place).toBe(before);
  }
  expect(await slid(), 'no line moved').toEqual([]);
});

test('The way back to the list is there for who came from it, and the others go back to their day', { tag: '@flow' }, async ({ page }) => {
  await works(page, [ready()]);
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  const list = sheet(page).getByRole('button', { name: 'Usine' });
  await expect(list).toBeVisible();
  await visit(page, 'Aujourd’hui');
  await inHand(page, 'Corriger la redirection').click();
  await expect(title(page)).toBeFocused();
  await expect(list).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(sheet(page)).toHaveCount(0);
  await expect(today(page)).toHaveAttribute('aria-current', 'page');
});

for (const [width, height] of [[1440, 640], [800, 640]])
  test(`A sheet comes back as its owner left it, at ${width} × ${height}: its lines, its files, its talk and half a sentence with its caret`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const checks = passed(...Array.from({ length: 18 }, (_, i) => `Test ${i + 1}`));
    const rig = await works(page, [ready({ pr: { ...pr, checks } }), reviewing({ id: 'menu', title: 'Garder le menu', threadId: undefined, pr: null })]);
    for (let n = 1; n < 12; n++) says(rig, worker.id, `Réponse ${n}. ` + 'Un lien partagé montre la même liste. '.repeat(8), now + n);
    for (const id of ['menu', 'redirection']) {
      await visit(page, 'Usine');
      await lineOf(page, id).click();
    }
    const mine = sheet(page).getByRole('article', { name: 'Corriger la redirection' });
    const leaves = { 'another work': () => inHand(page, 'Garder le menu').click(), 'the day': () => today(page).click(), 'the list': () => visit(page, 'Usine') };
    /** What is read is in its place from the first frame, before anything else can put it there. */
    const keeps = async (read: Locator, own: (to: string) => Promise<void>) => {
      const one = await read.elementHandle();
      const place = await one!.evaluate((el) => Math.round(el.getBoundingClientRect().top));
      for (const [to, leave] of Object.entries(leaves)) {
        await leave();
        await expect(mine, to).toHaveCount(0);
        const again = await inHand(page, 'Corriger la redirection').evaluate(async (tab: HTMLElement, one) => {
          tab.click();
          await new Promise(requestAnimationFrame);
          return Math.round(one!.getBoundingClientRect().top);
        }, one);
        expect(again, to).toBe(place);
        await own(to);
      }
    };

    const file = mine.locator('[data-row="src/routes.ts"]');
    const folded = () => file.locator('details').evaluate((el: HTMLDetailsElement) => !el.open);
    await file.locator('summary').click();
    const before = await folded();
    const files = () => rig.calls.filter(({ personal }) => personal?.files).length;
    const read = files();
    await scrolls(sheet(page), 280);
    await keeps(file, async (to) => expect.poll(folded, to).toBe(before));

    await agent(page).getByRole('button', { name: /[Éé]change/ }).first().click();
    const said = agent(page).getByRole('region', { name: 'Échange avec Claude' }).getByText('Réponse 5.');
    await field(page).fill('Garde aussi le tri');
    await caretAt(field(page), 5);
    await said.scrollIntoViewIfNeeded();
    await keeps(said, async (to) => {
      await expect(said, to).toBeInViewport();
      await expect(field(page), to).toBeFocused();
      await expect(field(page), to).toHaveValue('Garde aussi le tri');
      await expect.poll(() => field(page).evaluate((el: HTMLTextAreaElement) => el.selectionStart), to).toBe(5);
    });
    expect(files(), 'they were not read again').toBe(read);
  });

test('What one wrote to an agent from its own page meanwhile is on its sheet, which writes nothing over it', { tag: '@flow' }, async ({ page }) => {
  await read(page, ready());
  await field(page).fill('Garde le tri');
  await up(page);
  await find(page, 'Iris');
  const own = beside(page).getByRole('textbox', { name: 'Message direct à Iris' });
  await expect(own).toHaveValue('Garde le tri');
  await own.fill('Garde aussi le filtre');
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  await expect(field(page)).toHaveValue('Garde aussi le filtre');
  await caretAt(field(page), 5);
  await today(page).click();
  await inHand(page, 'Corriger la redirection').click();
  await expect(field(page)).toHaveValue('Garde aussi le filtre');
  expect(await field(page).evaluate((el: HTMLTextAreaElement) => el.selectionStart), 'what did not change keeps its caret').toBe(5);
});

for (const reducedMotion of ['no-preference', 'reduce'] as const)
  test(`A check that is given and a review that objects are drawn in their place${reducedMotion === 'reduce' ? ', at once with less motion' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    const { chat } = await read(page, checking());
    const drawn = reducedMotion === 'reduce' ? 'none' : 'draw';
    const stroke = (name: string, words: string) => part(page, name).getByRole('listitem').filter({ hasText: words }).locator('svg > :not(circle)').first();
    const whole = (line: Locator) =>
      expect.poll(() => line.evaluate((el: SVGGeometryElement) => parseFloat(getComputedStyle(el).strokeDasharray) < el.getTotalLength()), 'its line is whole').toBe(false);
    await expect(stroke('Contrôles', 'build'), 'there from the start').toHaveCSS('animation-name', 'none');
    chat.factory.orders = [reviewing({ movedAt: Date.now() })];
    await expect(part(page, 'Contrôles').getByRole('listitem').filter({ hasText: 'tests' })).toContainText('réussi');
    await expect(stroke('Contrôles', 'tests')).toHaveCSS('animation-name', drawn);
    await whole(stroke('Contrôles', 'tests'));
    chat.factory.orders = [contested({ movedAt: Date.now() + 1 })];
    await expect(steps(page).nth(3)).toHaveAccessibleName('Relecture, 1 objection, à toi');
    await expect(steps(page).first()).toHaveAccessibleName('Résultat, non vérifié');
    const objects = steps(page).nth(3).locator('svg > :not(circle)').first();
    await expect(objects).toHaveCSS('animation-name', drawn);
    await whole(objects);

    chat.factory.orders = [second(checking())];
    await expect(next(page)).toHaveCSS('animation-name', reducedMotion === 'reduce' ? 'none' : 'arrive');
  });

test('A sheet stays where it is read while its order moves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 480 });
  const { reviews } = ready();
  const { chat } = await read(page, reviewing({ reviews }));
  await step(page, 'Relecture').click();
  const place = () => part(page, 'Relecture').evaluate((el) => Math.round(el.getBoundingClientRect().top));
  const before = await place();
  chat.factory.orders = [reviewing({ reviews, movedAt: Date.now(), pr: { ...pr, checks: passed('build', 'types', 'tests', 'visuel', 'licences') } })];
  await expect(part(page, 'Contrôles')).toContainText('licences');
  await expect.poll(place).toBe(before);
  await expect(current(page)).toHaveText(/^Relecture/);
  /** What it had to say leaves: the page ends sooner, and its last part comes down. */
  chat.factory.orders = [reviewing({ reviews: [], movedAt: Date.now() + 1 })];
  await expect(part(page, 'Relecture')).not.toContainText('La fin de l’adresse');
  await expect(current(page)).toHaveText(/^Relecture/);
});

test('A part that is asked for at the end of its page stays in place while another one grows', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 900 });
  const { chat } = await read(page, reviewing());
  await expect(part(page, 'Changement')).toContainText('routes.ts');
  await sheet(page).evaluate((el) => (el.scrollTop = el.scrollHeight));
  const end = await top(page);
  await step(page, 'Relecture').click();
  await expect(current(page)).toHaveText(/^Relecture/);
  expect(await top(page), 'the page does not go further').toBe(end);
  const place = () => part(page, 'Relecture').evaluate((el) => Math.round(el.getBoundingClientRect().top));
  const before = await place();
  chat.factory.orders = [reviewing({ movedAt: Date.now(), pr: { ...pr, checks: passed('build', 'types', 'tests', 'visuel', 'licences') } })];
  await expect(part(page, 'Contrôles')).toContainText('licences');
  await expect.poll(place).toBe(before);
  /** In a taller window the page ends sooner, and its last part comes down. */
  await page.setViewportSize({ width: 1200, height: 1100 });
  await expect.poll(place).toBeGreaterThan(before);
  await expect(current(page)).toHaveText(/^Relecture/);
  /** Where the whole page shows nothing holds it: it moves with what is over it. */
  await page.setViewportSize({ width: 1200, height: 2400 });
  await expect.poll(() => sheet(page).evaluate((el) => el.scrollHeight - el.clientHeight)).toBe(0);
  const here = await place();
  chat.factory.orders = [reviewing({ movedAt: Date.now() + 1 })];
  await expect.poll(place).toBeLessThan(here);
  await expect(current(page)).toHaveText(/^Relecture/);
});

test('A column shorter than the window keeps its lines together', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await read(page, reviewing({ threadId: undefined, pr: null }));
  const course = part(page, 'Parcours');
  await expect(course.getByRole('listitem').first()).toBeVisible();
  /** The most that two of its lines are apart. */
  const apart = () => course.evaluate((el) => {
    const lines = [...el.querySelectorAll('h2, h3, li')].map((one) => one.getBoundingClientRect());
    return Math.max(...lines.slice(1).map(({ top }, i) => top - lines[i].bottom));
  });
  await expect.poll(apart).toBeLessThan(32);
});

for (const width of [1440, 2400])
  test(`What the Chief tells under a sheet is not read once a message leaves from it, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await page.setViewportSize({ width, height: 1200 });
    const rig = await works(page, [checking()], { moved: news([worker]) });
    const reads = () => rig.calls.flatMap(({ read }) => (read?.space === 'feed' ? [read] : []));
    const marks = () => reads().filter(({ mark }) => mark).length;
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').click();
    /** Its owner comes back half an hour later, on this same page. */
    const before = reads().length;
    rig.state.latest = 1210;
    rig.chat.state.moved!.threads = news([worker], {}, 1210).threads;
    await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
    await page.clock.fastForward(30 * 60_000);
    await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
    await expect.poll(() => reads().length).toBeGreaterThan(before);
    await field(page).fill('Garde aussi le tri dans l’adresse.');
    await field(page).press('Enter');
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    await expect(talk).toContainText('Garde aussi le tri dans l’adresse.');
    await expect(talk).not.toContainText('Envoi');
    expect(marks()).toBe(0);
    await visit(page, 'Aujourd’hui');
    const chief = page.getByRole('textbox', { name: 'Message au Chief' });
    await chief.fill('Où en est la recherche ?');
    await chief.press('Enter');
    await expect.poll(marks).toBe(1);
  });

test('A title that a key leads to has a line over its page, and none under the hand', { tag: '@flow' }, async ({ page }) => {
  await works(page, [ready()]);
  await visit(page, 'Usine');
  const line = () => sheet(page).evaluate((el) => getComputedStyle(el, '::before').content !== 'none');
  await lineOf(page, 'redirection').click();
  await expect(title(page)).toBeFocused();
  expect(await line()).toBe(false);
  await up(page);
  await lineOf(page, 'redirection').press('Enter');
  await expect(title(page)).toBeFocused();
  await expect.poll(line).toBe(true);
  /** On a Mac a press leaves the focus where it was. */
  await title(page).dispatchEvent('pointerdown');
  await expect.poll(line).toBe(false);
  await expect(title(page)).toBeFocused();
});

for (const [link, read] of [['o7k2m9x4qa', 'Résultat'], ['o7k2m9x4qa:reviewing', 'Relecture']])
  test(`An order that is read late leaves the focus to who went elsewhere meanwhile, from ${link}`, { tag: '@flow' }, async ({ page }) => {
    let answer = () => {};
    const held = new Promise<void>((done) => (answer = done));
    await works(page, [checking(), merged({ id: 'recent' }), merged({ id: 'o7k2m9x4qa', title: 'Ranger les factures' })], {
      prepare(chat) {
        chat.turns.push(said(`Voir \`${link}\`.`, now));
        const { handle } = chat.factory;
        Object.assign(chat.factory, { size: 1, async handle(q: Parameters<typeof handle>[0]) {
          if ('order' in q) await held;
          return handle(q);
        } });
      },
    });
    await visit(page, 'Aujourd’hui');
    await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' }).click();
    await expect(page.getByText('Lecture de l’ordre…')).toBeVisible();
    await source(page).press('Enter');
    const menu = page.getByRole('menu');
    await expect(menu.getByRole('menuitem').first()).toBeFocused();
    answer();
    const shown = page.locator('[data-part=sheet]:visible');
    await expect(shown.locator('h1')).toHaveText('Ranger les factures');
    await expect(shown.locator('.order-steps [aria-current]'), 'and shows what it names').toContainText(read);
    await expect(menu.getByRole('menuitem').first()).toBeFocused();
  });

test('Without a connection a sheet says of when it is, and nothing turns on it', { tag: '@flow' }, async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const { state } = await read(page, checking());
  await expect(sheet(page).locator('[data-part=turning]').first()).toHaveCSS('animation-name', 'turn');
  state.offline = true;
  await poll(page);
  await expect(agent(page)).toContainText(/Ce que tu lis date de \d\d:\d\d\. Son agent continue peut-être\./);
  await expect(agent(page), 'nothing of what comes').not.toContainText('Tu n’as rien à faire.');
  for (const one of await sheet(page).locator('[data-part=turning]').all()) await expect(one).toHaveCSS('animation-name', 'none');
  await expect(title(page)).toBeVisible();
  await steps(page).last().click();
  await expect(agent(page).getByRole('region', { name: 'Ce que dit Claude' }), 'where the hour is told').toBeFocused();
});

test.describe('on a phone', () => {
  test.use({ isMobile: true, hasTouch: true, viewport: { width: 390, height: 844 } });

  test('Back from a review opened after a merge leaves the merged order closed', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await read(page, ready(), { adjust: ({ prs }) => void (prs!.groups = []) });
    chat.factory.orders = [merged()];
    await act(page).getByRole('button', { name: 'Suivant : Corriger les exemples' }).press('Enter');
    await expect(here(page)).toContainText('Corriger les exemples');
    await expect(inHand(page, 'Corriger la redirection')).toHaveCount(0);
    await goBack(page);
    await expect(today(page)).toHaveAttribute('aria-current', 'page');
  });

  test('A missing order says what one can do of it, all in view, however the phone is held', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await works(page, [checking(), merged({ id: 'recent' }), merged({ id: 'o7k2m9x4qa', title: 'Ranger les factures' })], {
      prepare(chat) {
        chat.turns.push(said('Voir `o7k2m9x4qa`.', now));
        Object.assign(chat.factory, { size: 1, lost: 'o7k2m9x4qa' });
      },
    });
    await visit(page, 'Aujourd’hui');
    await page.locator('[data-part=open-exchange]').tap();
    await page.getByRole('link', { name: 'Ouvrir l’ordre o7k2m9x4qa' }).tap();
    const ways = sheet(page).getByRole('button');
    for (const [width, height] of [[390, 844], [360, 640], [844, 390]]) {
      await page.setViewportSize({ width, height });
      await expect(ways).toHaveText(['Lire à nouveau', 'Fermer l’onglet', 'Chercher dans les travaux finis']);
      for (const one of await ways.all()) await expect(one, `${width} × ${height}`).toBeInViewport({ ratio: 1 });
    }
  });

  test('A sheet is one column: its agent under its title, its steps that slide, its act under the thumb', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const order = ['h1', '.order-who', '.order-steps', '.order-notes', '[data-step=result]', '.order-foot'];
    await expect.poll(() => tops(page, order)).toEqual((await tops(page, order)).sort((a, b) => a - b));
    await expect.poll(() => sheet(page).locator('.order-foot').evaluate((el) => Math.round(document.querySelector('header:has(#bar)')!.getBoundingClientRect().top - el.getBoundingClientRect().bottom)), 'on the works in hand').toBe(0);
    await expect(part(page, 'Changement').getByText('more login'), 'its files are folded').toBeHidden();

    const last = steps(page).last();
    const row = sheet(page).getByRole('navigation', { name: 'Dans ce travail' });
    await expect(last).not.toBeInViewport();
    await expect(row, 'it fades where it goes on').toHaveAttribute('data-more');
    await step(page, 'Contrôles').tap();
    await expect(part(page, 'Contrôles').getByRole('heading', { level: 2 })).toBeInViewport();
    await step(page, 'Relecture').tap();
    await expect(current(page)).toHaveText(/^Relecture/);
    await expect(last, 'the next one comes in view').toBeInViewport();
    await row.evaluate((el) => (el.scrollLeft = el.scrollWidth));
    await expect(row).not.toHaveAttribute('data-more');
    await last.tap();
    await expect(agent(page).getByText('Contrôles exigés, 3 sur 3')).toBeInViewport({ ratio: 1 });
  });

  test('Folded, its act still says what is not plain, over its button, and opens on the rest', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    await pocket(page);
    const { chat } = await read(page, ready());
    const line = (name: RegExp) => agent(page).getByRole('button', { name });
    const plain = agent(page).getByText('Contrôles exigés, 3 sur 3');
    const checks = passed('build', 'types', 'tests');
    let moves = 0;
    const show = (one: FullOrder) => (chat.factory.orders = [{ ...one, movedAt: Date.now() + moves++ }]);
    /** Its first words are whole, and over what the owner does. */
    const seen = async (words: string, does: Locator) => {
      const said = agent(page).getByText(words);
      await expect(said).toBeInViewport({ ratio: 1 });
      await expect.poll(async () => {
        const one = await said.boundingBox();
        const button = await does.boundingBox();
        return one && button && one.y + one.height <= button.y && one.height <= 40;
      }, words).toBe(true);
    };
    const merge = agent(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' });
    await expect(line(/^Prêt à fusionner/)).toHaveText('Prêt à fusionner. 2 remarques à lire, 3 fichiers à lire');
    await seen('2 remarques à lire, 3 fichiers à lire', merge);
    await expect(plain).toHaveCount(0);

    show(ready({ pr: { ...pr, checks, weakened: ['tests/login.test.ts (deleted)'], optional: { failed: ['compare', 'visual'], more: 0, running: false, whole: true } } }));
    await expect(line(/^Prêt, à regarder/)).toHaveAttribute('aria-expanded', 'false');
    await seen('Un fichier de tests supprimé, compare et visual en échec, 2 remarques à lire, 3 fichiers à lire', merge);
    await expect(plain).toHaveCount(0);
    await line(/^Prêt, à regarder/).tap();
    await expect(plain).toBeInViewport({ ratio: 1 });
    const first = act(page).getByRole('button', { name: 'La PR supprime un fichier de tests : tests/login.test.ts, dans Changement' });
    await first.tap();
    await expect(part(page, 'Changement').getByRole('heading', { level: 2 })).toBeFocused();
    await expect(line(/^Prêt, à regarder/), 'it uncovers what it leads to').toHaveAttribute('aria-expanded', 'false');
    await line(/^Prêt, à regarder/).tap();

    show(contested({ caution: 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less.' }));
    await expect(line(/^Une objection/)).toHaveAttribute('aria-expanded', 'true');
    await page.clock.runFor(300);
    await line(/^Une objection/).tap();
    await expect(line(/^Une objection/)).toHaveAttribute('aria-expanded', 'false');
    const jump = agent(page).getByRole('button', { name: 'Aller à l’objection' });
    await seen('Une objection. Aucun contrôle exigé, une attente non vérifiée', jump);
    await expect(agent(page).getByText('Fais vérifier sa réponse')).toHaveCount(0);

    show(reviewing({ who: 'owner', hold: stuck, action: stuck }));
    await expect(sheet(page)).toContainText(/Fleet a réveillé .* trois fois.*rien de nouveau/);
    await expect(sheet(page).getByRole('button', { name: 'Relancer' })).toBeVisible();

    show(merged());
    await expect(line(/^Fusionné/)).toBeInViewport({ ratio: 1 });
    const lacked = agent(page).getByText('Fusionné alors qu’il manquait encore ceci : relecture de la logique.');
    await expect(lacked).toBeInViewport({ ratio: 1 });
    await expect(agent(page).getByText('Fleet s’arrête là')).toHaveCount(0);
    /** Where each line of its words starts, past its sign. */
    await expect.poll(() => lacked.evaluate((el) => {
      const words = document.createRange();
      words.setStartAfter(el.querySelector('svg')!);
      words.setEndAfter(el.lastChild!);
      const lines = new Map<number, number>();
      for (const { top, left } of words.getClientRects()) lines.set(Math.round(top), Math.min(left, lines.get(Math.round(top)) ?? Infinity));
      const starts = [...lines.values()];
      return starts.length === 2 && Math.abs(starts[0] - starts[1]) < 1;
    }), 'its two lines start under one another').toBe(true);
  });

  test('A merge closes the ring of its tab over the thumb, and its way on is whole however the phone is held', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const moves = await closing(page);
    const { chat } = await works(page, [ready(), tri]);
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').click();
    await expect(act(page).getByRole('link')).toBeVisible();
    chat.factory.orders = [merged({ missingAtMerge: [], evidence: evidence() }), tri];
    await expect(onward(page)).toBeVisible();
    await expect.poll(moves).toEqual(['foot: h2', ...ringOf('place')]);
    await expect(act(page).getByRole('button')).toHaveText(['Fusionné', 'Fermer l’onglet', 'Suivant : Garder le tri']);
    for (const [width, height] of [[390, 844], [844, 390]]) {
      await page.setViewportSize({ width, height });
      for (const one of await act(page).getByRole('button').all()) await expect(one, `${width} × ${height}`).toBeInViewport({ ratio: 1 });
    }
    /** What has just taken the place of the act before it hears no finger for 300 ms. */
    await page.waitForTimeout(300);
    await onward(page).tap();
    await expect(title(page)).toHaveText('Garder le tri');
  });

  test('Held sideways, the act that merges is on one line, and still says that it leads to GitHub', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 844, height: 390 });
    await pocket(page);
    await read(page, ready());
    const merge = act(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' });
    await expect(merge).toBeInViewport({ ratio: 1 });
    await expect.poll(() => merge.evaluate((el) => {
      const text = document.createRange();
      text.setStart(el.querySelector('span')!, 0);
      text.setEndBefore(el.querySelector('[data-part=where]')!);
      return new Set([...text.getClientRects()].map(({ top }) => Math.round(top))).size;
    })).toBe(1);
    await expect.poll(() => merge.locator('[data-part=where]').evaluate((el) => el.getBoundingClientRect().width), 'it is heard, for want of room').toBeLessThanOrEqual(1);
  });

  test('However large its text, the act of an open foot stays whole under its words', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await pocket(page);
    const failed = { failed: ['compare', 'visual'], more: 0, running: true, whole: true };
    await read(page, ready({
      caution: 'main requires no check on GitHub, so every one that reports on the PR counts instead. This proves less.',
      pr: { ...pr, checks: passed('build', 'types', 'tests'), weakened: ['tests/login.test.ts (deleted)'], optional: failed },
    }));
    await enlarge(page, 2);
    const axis = part(page, 'Relecture').locator('[data-part=name]').first();
    const lines = () =>
      axis.evaluate((el) => {
        const words = document.createRange();
        words.selectNodeContents(el);
        return words.getClientRects().length;
      });
    await expect(axis).toHaveText('Logique');
    expect(await lines(), 'a name of Fleet is not cut').toBe(1);
    const line = agent(page).getByRole('button', { name: /^Prêt, à regarder/ });
    await line.tap();
    await expect(line).toHaveAttribute('aria-expanded', 'true');
    for (const one of [line, agent(page).getByRole('link', { name: 'Fusionner #241' })]) await expect(one).toBeInViewport({ ratio: 1 });
    const last = act(page).getByRole('button', { name: /fichiers à lire, dans Changement$/ });
    await last.scrollIntoViewIfNeeded();
    await expect(last, 'its words go on under the finger').toBeInViewport({ ratio: 1 });
    expect(await last.evaluate((el) => el.scrollHeight - el.clientHeight), 'each on its own lines').toBeLessThan(2);
  });

  test('What the Chief led to goes back to him at once', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await works(page, [ready()], { prepare: (chat) => void chat.turns.push(said('`redirection` attend ta fusion.', now)) });
    await visit(page, 'Aujourd’hui');
    await page.locator('[data-part=open-exchange]').tap();
    const link = page.getByRole('link', { name: 'Ouvrir l’ordre Corriger la redirection après la connexion' });
    await link.tap();
    await expect(title(page)).toBeFocused();
    await goBack(page);
    await expect(link).toBeVisible();
    await expect(sheet(page)).toBeHidden();
  });

  test('A page comes back where it was read once its talk closes, however it closes', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    const write = agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' });
    await expect(part(page, 'Changement')).toContainText('routes.ts');
    await scrolls(sheet(page), 420);
    const place = await top(page);
    expect(place).toBeGreaterThan(300);
    for (const close of [() => goBack(page), () => agent(page).getByRole('button', { name: 'Fermer l’échange' }).tap(), () => page.keyboard.press('Escape')]) {
      await write.press('Enter');
      await expect(talk).toBeInViewport();
      await close();
      await expect(talk).toHaveCount(0);
      await expect.poll(() => top(page)).toBe(place);
    }
  });

  test('Reading a new version uncovers the sheet even after an act failed over the talk', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const { chat } = await read(page, contested());
    chat.factory.refusal = 'order redirection moved';
    const card = sheet(page).locator('[data-part=objection]');
    await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Faire vérifier', exact: true }).press('Enter');
    await expect(card).toContainText('order redirection moved');
    await agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' }).tap();
    await expect(act(page)).toContainText('order redirection moved');
    await expect(title(page)).toBeHidden();
    chat.factory.orders = [second(contested())];
    await act(page).getByRole('button', { name: 'Lire la version 2' }).press('Enter');
    await expect(title(page)).toBeFocused();
    await expect(version(page)).toHaveText(/^Version 2/);
  });

  test('Back closes the talk after returning through the tab from the day', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    await agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' }).tap();
    await expect(talk).toBeVisible();
    await visit(page, 'Aujourd’hui');
    await inHand(page, 'Corriger').tap();
    await expect(talk).toBeVisible();
    await goBack(page);
    await expect(talk).toHaveCount(0);
    await expect(title(page)).toBeVisible();
  });

  test('Back closes the talk of a sheet that one came back to before the sheet', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    await agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' }).tap();
    await expect(talk).toBeVisible();
    await visit(page, 'Usine');
    await lineOf(page, 'redirection').tap();
    await expect(talk).toBeVisible();
    await goBack(page);
    await expect(talk).toHaveCount(0);
    await expect(title(page)).toBeVisible();
    await goBack(page);
    await expect(sheet(page)).toHaveCount(0);
  });

  test('Escape in the field of a talk closes it, and the title of the page has the focus', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const talk = agent(page).getByRole('region', { name: 'Échange avec Claude' });
    const write = agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' });
    for (const close of [() => page.keyboard.press('Escape'), () => goBack(page)]) {
      await write.tap();
      await field(page).focus();
      await close();
      await expect(talk).toHaveCount(0);
      await expect(title(page)).toBeFocused();
      await expect(title(page)).toBeVisible();
    }
    await page.keyboard.press('Escape');
    await expect(sheet(page), 'then the sheet').toHaveCount(0);
  });

  test('Its act is one line that opens, its message has the page, and the back button closes them one by one', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, ready());
    const line = agent(page).getByRole('button', { name: 'Prêt à fusionner' });
    const why = agent(page).getByText('Contrôles exigés, 3 sur 3');
    await expect(line).toHaveAttribute('aria-expanded', 'false');
    await expect(why).toHaveCount(0);
    await expect(field(page)).toBeHidden();
    await line.tap();
    await expect(why).toBeVisible();
    await line.tap();
    await expect(why).toHaveCount(0);

    await agent(page).getByRole('button', { name: 'Écrire à son agent, et lire tout l’échange' }).tap();
    await expect(agent(page).getByRole('region', { name: 'Échange avec Claude' })).toBeVisible();
    await expect(agent(page)).toContainText('Corriger la redirection après la connexion');
    for (const hidden of [title(page), part(page, 'Résultat'), agent(page).getByRole('link', { name: 'Fusionner #241' })]) await expect(hidden).toBeHidden();
    await field(page).tap();
    await field(page).fill('Garde aussi le tri');
    await goBack(page);
    await expect(title(page)).toBeVisible();
    await expect(agent(page).getByRole('link', { name: 'Fusionner #241' })).toBeVisible();
    await expect(field(page), 'what is begun stays in sight').toHaveValue('Garde aussi le tri');
    await goBack(page);
    await expect(sheet(page)).toHaveCount(0);
    await expect(lineOf(page, 'redirection')).toBeVisible();
  });
});

test.describe('Settling an objection on its sheet', () => {
  const slip = (page: Page) => sheet(page).locator('[data-part=objection]');

  test('Aller à l’objection closes the talk, focuses the card, switches variant by visibility, and a second Enter sends nothing', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const jump = act(page).getByRole('button', { name: 'Aller à l’objection' });
    await expect(slip(page)).toBeVisible();
    await expect(slip(page).locator('[data-choice][aria-expanded=true]'), 'no way chosen in advance').toHaveCount(0);

    // Opening the talk hides the card: the foot button becomes filled and closes the talk on press.
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(slip(page)).toHaveCount(0);
    await expect(jump, 'filled while the card is out of sight').toHaveAttribute('data-variant', 'default');

    await jump.press('Enter');
    await expect(slip(page)).toBeVisible();
    await expect(slip(page)).toBeFocused();
    await expect(jump, 'outline once the card and its choices are in sight').toHaveAttribute('data-variant', 'outline');
    await page.keyboard.press('Enter');
    await expect.poll(() => rig.chat.factory.acted.length + rig.calls.filter((call) => call['agent-message']?.message).length).toBe(0);
  });

  test('Setting aside an objection stays on this device, unlocks merge consistently, and is forgotten on a new version, round or running review', { tag: '@flow' }, async ({ page }) => {
    const missingPieces = contested({
      evidence: evidence({
        'review.logic': only('logic'),
        'base.current': { state: 'missing', why: 'main moved: merge it into the branch' },
        'plan.archived': { state: 'missing', why: 'the plan is not archived with `fleet order archive <path>`' },
      }),
    });
    const { chat } = await read(page, missingPieces);
    const card = slip(page);
    await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Une objection');

    // First press shows the consequence and changes nothing yet.
    await card.getByRole('button', { name: /Écarter l’objection et pouvoir fusionner/ }).click();
    await expect(card).toContainText('sur cet appareil seulement');
    await expect(card).toContainText('brouillon');
    await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);

    // Second press sets it aside locally without calling the daemon.
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Écarter l’objection', exact: true }).click();
    expect(chat.factory.acted, 'no daemon command for setting aside').toEqual([]);
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Objection tranchée');
    await expect(card).toContainText('Écartée ici');
    await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Objection écartée');
    await expect(act(page)).not.toContainText(/Prêt|Il ne manque que ta fusion|pas encore/);
    await expect(act(page)).toContainText('Fleet ne sort pas cette PR du brouillon tant que l’objection tient. La fusion se fait sur GitHub.');
    await expect(act(page)).toContainText('Objection écartée ici');
    await expect(act(page)).toContainText('Branche non mise à jour');
    await expect(act(page)).toContainText('Plan non archivé');
    await expect(act(page)).not.toContainText('rien de bloquant');
    const merge = act(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' });
    await expect(merge).toBeFocused();

    // Day, tab and list all reflect the same state.
    await expect(inHand(page, 'Corriger la redirection')).toContainText('Objection écartée');
    await visit(page, 'Aujourd’hui');
    await expect(page.locator('[data-part=day]')).toContainText('Objection écartée ici');
    await inHand(page, 'Corriger la redirection').click();

    // Revenir dessus restores the three choices and focuses the first way.
    await card.getByRole('button', { name: 'Revenir dessus' }).click();
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Une objection à trancher');
    await expect(card.locator('[data-choice=fix]')).toBeFocused();
    await expect(act(page).getByRole('button', { name: 'Aller à l’objection' })).toBeVisible();

    // Set aside again, then a running review forgets it even if the same round comes back.
    await card.getByRole('button', { name: /Écarter l’objection et pouvoir fusionner/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Écarter l’objection', exact: true }).click();
    await expect(merge).toBeVisible();
    chat.factory.orders = [
      contested({
        movedAt: now + 2,
        who: 'fleet',
        hold: null,
        action: 'review.logic: round 3 runs',
        evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 3 runs' } }),
      }),
    ];
    await expect(card).toHaveCount(0);
    chat.factory.orders = [missingPieces];
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Une objection à trancher');
    await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);

    // Set aside again, then a new version forgets it and requires reading the new version first.
    await card.getByRole('button', { name: /Écarter l’objection et pouvoir fusionner/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Écarter l’objection', exact: true }).click();
    await expect(merge).toBeVisible();
    chat.factory.orders = [second(missingPieces)];
    await expect(act(page).getByRole('button', { name: 'Lire la version 2' })).toBeVisible();
    await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
    await act(page).getByRole('button', { name: 'Lire la version 2' }).press('Enter');
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Une objection à trancher');
  });

  test('A contradicted expectation says Contraire à ta demande and Accepter cet écart', { tag: '@flow' }, async ({ page }) => {
    const off = contested({
      expectations: [
        { name: 'expected', text: 'Le total suit les lignes.', state: 'contradicted', place: 'total.ts:22' },
        { name: 'mustNotChange', text: 'Le montant hors taxes.', state: 'shown', place: 'tests/total.spec.ts:9' },
      ],
    });
    await read(page, off);
    const card = slip(page);
    await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Contraire à ta demande');
    await expect(card).toContainText('Contraire à ta demande : Le total suit les lignes.');
    await card.getByRole('button', { name: /Accepter cet écart et pouvoir fusionner/ }).click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Accepter cet écart', exact: true }).click();
    await expect(card).toContainText('Écart accepté ici');
    await expect(act(page).getByRole('heading', { level: 2 })).toHaveText('Écart accepté');
    await expect(act(page)).toContainText('Écart accepté ici');
  });

  test('Faire corriger keeps its draft, retries with the same operation on failure, and shows the receipt for Claude and Codex', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const card = slip(page);
    await card.getByRole('button', { name: /Faire corriger dans une autre version/ }).click();
    const box = card.getByRole('textbox', { name: 'Précision pour la correction' });
    await box.fill('Ajoute un test de redirection externe.');

    // Switching tabs keeps the open panel and draft; collapsing shows the draft indicator.
    await visit(page, 'Aujourd’hui');
    await inHand(page, 'Corriger la redirection').click();
    await expect(box).toHaveValue('Ajoute un test de redirection externe.');
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Annuler' }).click();
    const fix = card.locator('[data-choice=fix]');
    await expect(fix).toHaveAttribute('aria-expanded', 'false');
    await expect(fix).toContainText('brouillon');
    await fix.click();
    await expect(box).toHaveValue('Ajoute un test de redirection externe.');
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');

    // A failed send keeps the words and reuses the same operation on retry.
    const handle = rig.chat.handle;
    const ops: string[] = [];
    let failOnce = true;
    rig.chat.handle = (q) => {
      if (q['agent-message']?.message) {
        ops.push(q['agent-message'].operation);
        if (failOnce) {
          failOnce = false;
          return 'offline' as never;
        }
      }
      return handle(q);
    };
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card).toContainText('hors connexion');
    await expect(box).toHaveValue('Ajoute un test de redirection externe.');

    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Objection tranchée');
    await expect(card).toContainText('Claude la corrige');
    await expect(card).toContainText('Reçu par Fleet. Claude le prend tout de suite.');
    await expect(card.getByRole('button', { name: 'Revenir dessus' })).toBeFocused();
    await expect(act(page).getByRole('button', { name: 'Attend la correction' })).toBeDisabled();

    expect(ops).toHaveLength(2);
    expect(ops[0]).toBe(ops[1]);
    const sent = rig.calls.flatMap((call) => (call['agent-message']?.message ? [call['agent-message']] : []));
    expect(sent).toHaveLength(1);
    expect(sent[0].message).toContain('Ajoute un test de redirection externe.');

    // Undo brings back the choices and focuses the first way.
    await card.getByRole('button', { name: 'Revenir dessus' }).click();
    await expect(card.locator('[data-choice=fix]')).toBeFocused();
  });

  test('Faire corriger tells when a working Codex agent will take the message at the end of its turn', { tag: '@flow' }, async ({ page }) => {
    const codex = { ...worker, pane: { agent: 'Iris', state: 'working', harness: 'Codex' } };
    await read(page, contested(), { subjects: [codex] });
    const card = slip(page);
    await card.getByRole('button', { name: /Faire corriger dans une autre version/ }).click();
    await expect(card).toContainText('à la fin de son tour');
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Envoyer à Codex' }).click();
    await expect(card).toContainText('Codex la corrige');
    await expect(card).toContainText('Reçu par Fleet. Codex le prendra à la fin de son tour.');
  });

  test('While checks run on a contested version, the card names the objection and the foot says merge waits for checks and decision', { tag: '@flow' }, async ({ page }) => {
    const running = contested({
      phase: 'checking',
      who: 'github',
      hold: null,
      action: 'checks.required: tests runs',
      answer: undefined,
      pr: { ...pr, checks: [...passed('build', 'types'), { name: 'tests', state: 'running' }] },
      evidence: evidence({
        'checks.required': { state: 'waiting', why: 'tests runs' },
        'review.logic': only('logic'),
      }),
    });
    await read(page, running);
    const card = slip(page);
    await expect(card.getByRole('heading', { level: 3 })).toHaveText('Une objection, du tour 2');
    await expect(card).toContainText('Une adresse d’un autre site est suivie après la connexion.');
    await expect(card).toContainText('Claude y répond dès que les contrôles sont passés. Tu tranches ensuite.');
    await expect(card.locator('[data-choice]')).toHaveCount(0);
    await expect(act(page)).toContainText('La fusion attend les contrôles et ta décision.');
  });

  test('Never offers set-aside or merge before the objection is shown or on an unchecked commit', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { chat, pull } = await read(page, contested(), {
      prepare: ({ factory }) => void (factory.lost = 'redirection'),
    });
    const card = slip(page);
    await card.getByRole('button', { name: /Écarter l’objection et pouvoir fusionner/ }).click();
    await expect(card.getByRole('button', { name: 'Écarter l’objection', exact: true })).toBeDisabled();
    await expect(card).toContainText('Attends que le détail de l’objection soit affiché');

    // Once the details arrive, set-aside works, and if files move ahead of what Fleet checked, merge is withheld.
    chat.factory.lost = undefined;
    await page.clock.runFor(21_000);
    await expect(card.getByRole('button', { name: 'Écarter l’objection', exact: true })).toBeEnabled();
    await card.getByRole('button', { name: 'Écarter l’objection', exact: true }).click();
    await expect(act(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' })).toBeVisible();

    pull.head = '3'.repeat(40);
    await poll(page);
    await expect(next(page, 'Un nouveau commit est là')).toBeVisible();
    await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
    await next(page, 'Un nouveau commit est là').click();
    await expect(act(page)).toContainText('Fleet n’a pas encore contrôlé ce commit.');
    await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
  });

  test('Grave 1 & 10 · Stale round detail or empty contested list blocks both Écarter and Faire corriger', { tag: '@flow' }, async ({ page }) => {
    const base = contested();
    const round3List = contested({ tally: { ...base.tally, logic: 3 } });
    const round2Full = contested({ tally: { ...base.tally, logic: 2 } });
    const { chat } = await read(page, round3List, {
      prepare: (c) => {
        const prev = c.handle;
        c.handle = (q) => {
          if (q.orders && 'order' in q.orders && q.orders.order === 'redirection') {
            return { version: 1, at: new Date(now).toISOString(), order: round2Full } as never;
          }
          return prev(q);
        };
      },
    });
    const card = slip(page);
    await expect(card).toContainText('Lecture de l’objection…');
    await card.locator('[data-choice=aside]').click();
    await expect(card.getByRole('button', { name: 'Écarter l’objection', exact: true })).toBeDisabled();
    await card.locator('[data-choice=fix]').click();
    await expect(card.getByRole('button', { name: 'Envoyer à Claude', exact: true })).toBeDisabled();
    // Even if full matches stamp, empty contested reviews still withhold both actions.
    const emptyReviews = { ...round3List, reviews: [] };
    const prev2 = chat.handle;
    chat.handle = (q) => {
      if (q.orders && 'order' in q.orders && q.orders.order === 'redirection') {
        return { version: 1, at: new Date(now).toISOString(), order: emptyReviews } as never;
      }
      return prev2(q);
    };
    await poll(page);
    await expect(card.getByRole('button', { name: 'Envoyer à Claude', exact: true })).toBeDisabled();
    await card.locator('[data-choice=aside]').click();
    await expect(card.getByRole('button', { name: 'Écarter l’objection', exact: true })).toBeDisabled();
  });

  test('Grave 2 · Lost reply on Faire vérifier keeps Vérifier l’envoi and never claims acceptance early', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { chat, holdRequest } = await read(page, contested());
    const card = slip(page);
    await card.locator('[data-choice=verify]').click();
    await page.clock.runFor(450);

    // While in flight, foot must NOT claim "Attend l’autre relecture".
    const held = holdRequest('order');
    await card.getByRole('button', { name: 'Faire vérifier', exact: true }).click();
    await expect(card.getByRole('button', { name: 'Demande…' })).toBeVisible();
    await expect(act(page)).not.toContainText('Attend l’autre relecture');

    // Reply is lost AND automatic receipt check fails -> wait.since becomes undefined, doubt is set.
    const prev = chat.handle;
    let receiptMode: 'fail' | 'confirmed' | 'normal' = 'fail';
    const baseOrder = contested();
    const round3 = contested({
      movedAt: now + 5000,
      who: 'fleet',
      hold: null,
      action: 'review.logic: round 3 runs',
      tally: { ...baseOrder.tally, logic: 3 },
      evidence: evidence({ 'review.logic': { state: 'waiting', why: 'round 3 runs' } }),
      facts: [...baseOrder.facts, { kind: 'retry', by: 'owner', at: now + 5000 }],
    });
    let releaseList: (() => void) | undefined;
    let holdList = false;
    chat.handle = (q) => {
      const id = q.orders && 'order' in q.orders ? q.orders.order : undefined;
      if (id === 'redirection') {
        if (receiptMode === 'fail') return 'offline' as never;
        if (receiptMode === 'confirmed') return { version: 1, at: new Date(now + 5000).toISOString(), order: round3 } as never;
      }
      if (holdList && q.orders && !id) {
        return new Promise((resolve) => {
          releaseList = () => resolve(prev(q));
        }) as never;
      }
      return prev(q);
    };
    held.release('offline');
    await page.clock.runFor(1200);
    await expect(card).not.toContainText('Un autre modèle la vérifie');
    await expect(act(page)).not.toContainText('Attend l’autre relecture');
    const check = card.getByRole('button', { name: 'Vérifier l’envoi' });
    await expect(check).toBeVisible();

    // When receipt check succeeds, Fleet confirms -> THEN shows acceptance until the refreshed list arrives.
    receiptMode = 'confirmed';
    holdList = true;
    await page.clock.runFor(400);
    await check.click();
    await expect(card).toContainText('Un autre modèle la vérifie');
    await expect(act(page).getByRole('button', { name: 'Attend l’autre relecture' })).toBeDisabled();

    // Once the list poll returns round 3 running, the objection card leaves.
    chat.factory.orders = [round3];
    holdList = false;
    receiptMode = 'normal';
    releaseList?.();
    await expect(card).toHaveCount(0);
  });

  test('Grave 3 · Double press on any of the three choices never confirms at 1440x900, 390x844 or 412x915, and held Enter sends nothing', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const card = slip(page);
    for (const size of [
      { width: 1440, height: 900 },
      { width: 390, height: 844 },
      { width: 412, height: 915 },
    ]) {
      await page.setViewportSize(size);
      // Open choice 1 first, then double-click choice 2, 3, and 1 so closing an earlier choice cannot raise confirm under the pointer.
      const fixRow = card.locator('[data-choice=fix]');
      await fixRow.scrollIntoViewIfNeeded();
      if ((await fixRow.getAttribute('aria-expanded')) !== 'true') await fixRow.click();
      for (const which of ['verify', 'aside', 'fix'] as const) {
        const row = card.locator(`[data-choice=${which}]`);
        await row.scrollIntoViewIfNeeded();
        const before = (await row.boundingBox())!;
        await page.mouse.dblclick(before.x + before.width / 2, before.y + before.height / 2);
        expect(rig.chat.factory.acted, `${size.width}x${size.height} ${which} retry`).toEqual([]);
        expect(rig.calls.filter((c) => c['agent-message']?.message), `${size.width}x${size.height} ${which} fix`).toHaveLength(0);
        await expect(act(page).getByRole('link', { name: /Fusionner/ }), `${size.width}x${size.height} ${which} aside`).toHaveCount(0);
      }

      // Held Enter (key repeat) on a choice row never confirms or sends anything.
      const asideRow = card.locator('[data-choice=aside]');
      await asideRow.focus();
      await page.keyboard.down('Enter');
      await page.evaluate(() => {
        const target = document.activeElement;
        for (let i = 0; i < 4; i++) {
          target?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true, repeat: true }));
        }
      });
      await page.keyboard.up('Enter');
      await expect(act(page).getByRole('link', { name: /Fusionner/ })).toHaveCount(0);
      expect(rig.chat.factory.acted).toEqual([]);
      // Reset open choice before next viewport.
      await page.keyboard.press('Escape');
    }
  });

  test('Grave 4 · Replacing or stopping the agent invalidates fixSent and generates a fresh operation', { tag: '@flow' }, async ({ page }) => {
    let memberState: 'working' | 'resolved' = 'working';
    let generation: string | undefined;
    const rig = await read(page, contested(), {
      adjust: (board) => void Object.assign(board.desktop.missions[0].members[0], { state: memberState, ...(generation && { generation }) }),
    });
    const card = slip(page);
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card).toContainText('Claude la corrige');
    await expect(act(page).getByRole('button', { name: 'Attend la correction' })).toBeVisible();

    // Agent stops (resolved) -> no longer says it is fixing it.
    memberState = 'resolved';
    await poll(page);
    await expect(card).not.toContainText('Claude la corrige');
    await expect(act(page).getByRole('button', { name: 'Attend la correction' })).toHaveCount(0);

    // A replacement agent (new generation) also does NOT inherit the old agent's fixSent or operation.
    memberState = 'working';
    generation = 'g-next';
    await poll(page);
    await expect(card).not.toContainText('Claude la corrige');
    await expect(act(page).getByRole('button', { name: 'Attend la correction' })).toHaveCount(0);
    // Sending to the replacement agent uses a fresh operation id.
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card).toContainText('Claude la corrige');
    const ops = rig.calls.flatMap((c) => (c['agent-message']?.message ? [c['agent-message'].operation] : []));
    expect(ops).toHaveLength(2);
    expect(ops[0]).not.toBe(ops[1]);
  });

  test('Moyens 5, 6 & 7 · Fix send survives opening Échange, shows error on return, keeps typed text and never steals focus', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const card = slip(page);
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const box = card.getByRole('textbox', { name: 'Précision pour la correction' });
    await box.fill('Note initiale.');

    // Hold the send, open Échange, fail while hidden, close Échange -> failure is visible on return.
    const heldFail = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(card).toHaveCount(0);
    heldFail.release('offline');
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(card).toContainText('hors connexion');
    await expect(box).toHaveValue('Note initiale.');

    // Now hold a second send, open and close Échange while still in flight -> still sending, no second send.
    const heldOk = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(card.getByRole('button', { name: /Envoi/ })).toBeVisible();
    heldOk.pass();
    await expect(card).toContainText('Claude la corrige');

    // Stay on the card (no unmount): moving focus to AgentField while a send is in flight must not steal focus on resolve.
    await card.getByRole('button', { name: 'Revenir dessus' }).click();
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const heldStay = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    const chatBox = agent(page).locator('.order-foot').getByRole('textbox');
    await chatBox.click();
    await chatBox.fill('Autre message en cours');
    heldStay.pass();
    await expect(card).toContainText('Claude la corrige');
    await expect(chatBox).toBeFocused();
    await expect(chatBox).toHaveValue('Autre message en cours');
  });

  test('Moyen 8 · Aller à l’objection shows the objection and its choices at 844x390, 390x430, 390x664 and 360x640', { tag: '@flow' }, async ({ page }) => {
    await read(page, contested());
    for (const [width, height] of [
      [844, 390],
      [390, 430],
      [390, 664],
      [360, 640],
    ]) {
      await page.setViewportSize({ width, height });
      await sheet(page).evaluate((el) => (el.scrollTop = 0));
      const jump = act(page).getByRole('button', { name: 'Aller à l’objection' });
      await jump.click();
      const metrics = await sheet(page).evaluate((root) => {
        const c = root.querySelector<HTMLElement>('[data-part=objection]')!;
        const choices = c.querySelector<HTMLElement>('.order-choices')!;
        const r = root.getBoundingClientRect();
        const sided = getComputedStyle(root.querySelector<HTMLElement>('.order-one')!).display === 'grid';
        const bar = root.querySelector<HTMLElement>(sided ? '.order-who' : '.order-steps');
        const topBar = Math.max(r.top, bar && getComputedStyle(bar).position === 'sticky' ? bar.getBoundingClientRect().bottom : r.top);
        const foot = root.querySelector<HTMLElement>('.order-foot')?.getBoundingClientRect().top ?? r.bottom;
        const cr = c.getBoundingClientRect();
        const ch = choices.getBoundingClientRect();
        const visibleCard = Math.min(cr.bottom, foot) - Math.max(cr.top, topBar);
        const visibleChoices = Math.min(ch.bottom, foot) - Math.max(ch.top, topBar);
        return {
          topBar,
          foot,
          crTop: cr.top,
          crBottom: cr.bottom,
          chTop: ch.top,
          chBottom: ch.bottom,
          chHeight: ch.height,
          visibleCard,
          visibleChoices,
        };
      });
      expect(metrics.visibleChoices, `${width}x${height} choices visible`).toBeGreaterThanOrEqual(metrics.chHeight - 2);
      expect(metrics.visibleCard, `${width}x${height} card visible above choices`).toBeGreaterThan(metrics.chHeight + 16);
    }
  });

  test('Moyen 10 & Légers · Full message preview before send, Escape closes choice before sheet, retry refusal announced once', { tag: '@flow' }, async ({ page }) => {
    const { chat } = await read(page, contested());
    const card = slip(page);

    // Preview full message before sending.
    await card.locator('[data-choice=fix]').click();
    await card.getByRole('textbox', { name: 'Précision pour la correction' }).fill('Note perso.');
    const preview = card.locator('details summary');
    await expect(preview).toBeVisible();
    await preview.click();
    await expect(card.locator('details')).toContainText('Une adresse d’un autre site est suivie après la connexion.');
    await expect(card.locator('details')).toContainText('Note perso.');

    // Escape closes open choice without closing the sheet, returning focus to its row button.
    await page.keyboard.press('Escape');
    await expect(card.locator('.order-choice')).toHaveCount(0);
    await expect(sheet(page)).toBeVisible();
    await expect(card.locator('[data-choice=fix]')).toBeFocused();

    // Retry refusal is announced ONCE (in the card, not duplicated in the foot while card is visible).
    chat.factory.refusal = 'order redirection moved';
    await card.locator('[data-choice=verify]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('button', { name: 'Faire vérifier', exact: true }).click();
    await expect(card).toContainText('order redirection moved');
    await expect(act(page)).not.toContainText('order redirection moved');
    await expect.poll(async () => (await sheet(page).innerText()).split('order redirection moved').length - 1).toBe(1);
  });

  test('Reg A (Échange) · Typing after a failure that returned from Échange keeps the box open and every letter typed in the middle', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const card = slip(page);
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const box = card.getByRole('textbox', { name: 'Précision pour la correction' });
    await box.fill('début fin');

    const held = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(card).toHaveCount(0);
    held.release('offline');
    await agent(page).getByRole('button', { name: 'Échange' }).click();
    await expect(card).toContainText('Pas parti');

    // Place caret in the middle and type a whole word at human speed: box stays open, caret stays in place, all letters kept.
    await box.focus();
    await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 6));
    await page.keyboard.type('milieu ', { delay: 30 });
    await expect(box).toBeVisible();
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('début milieu fin');
  });

  test('Reg A (without Échange) · Pressing Faire vérifier during a send that fails then typing keeps Faire corriger open', { tag: '@flow' }, async ({ page }) => {
    const rig = await read(page, contested());
    const card = slip(page);
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const box = card.getByRole('textbox', { name: 'Précision pour la correction' });
    await box.fill('avant après');

    const held = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    // Press Faire vérifier while the fix send is in flight.
    await card.locator('[data-choice=verify]').click();
    held.release('offline');
    await expect(card).toContainText('Pas parti');

    await box.focus();
    await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 6));
    await page.keyboard.type('abc ', { delay: 30 });
    await expect(box).toBeVisible();
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('avant abc après');
  });

  test('Reg B · An unanswered send from an earlier agent or round keeps Vérifier l’envoi in reach and never silently locks the new one', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    let generation: string | undefined;
    const rig = await read(page, contested(), {
      adjust: (board) => void (generation && Object.assign(board.desktop.missions[0].members[0], { generation })),
    });
    const card = slip(page);
    await card.locator('[data-choice=fix]').click();
    await page.clock.runFor(450);

    // Reply AND automatic receipt check are both lost for agent 1.
    const prev = rig.chat.handle;
    let blockReceipt = true;
    rig.chat.handle = (q) => {
      if (blockReceipt && q['agent-message'] && !q['agent-message'].message) return 'offline' as never;
      return prev(q);
    };
    const held = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    held.release('offline');
    await page.clock.runFor(1200);
    await expect(card.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

    // Agent is replaced -> Vérifier l’envoi for the earlier agent stays in reach AND sending to the new agent works!
    generation = 'g-next';
    await poll(page);
    await expect(card.locator('[data-part=earlier-fix]')).toBeVisible();
    await expect(card.locator('[data-part=earlier-fix]').getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

    await card.locator('[data-choice=fix]').click();
    await page.clock.runFor(450);
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card).toContainText('Claude la corrige');
    const sent = rig.calls.flatMap((c) => (c['agent-message']?.message ? [c['agent-message']] : []));
    expect(sent.some((m) => m.target.generation === 'g-next')).toBe(true);

    // Another round arrives while the earlier send is still unanswered -> earlier Vérifier l’envoi stays in reach and round 3 can send too.
    const round3 = contested({ movedAt: now + 5000, tally: { ...contested().tally, logic: 3 } });
    rig.chat.factory.orders = [round3];
    await poll(page);
    await expect(card.locator('[data-part=earlier-fix]').getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
    await card.locator('[data-choice=fix]').click();
    await page.clock.runFor(450);
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();
    await expect(card).toContainText('Claude la corrige');
    blockReceipt = false;
  });

  test('Reg C · A late answer from round 2 never closes round 3 or wipes the new note written on round 3', { tag: '@flow' }, async ({ page }) => {
    const base = contested();
    const round3 = contested({ movedAt: now + 5000, tally: { ...base.tally, logic: 3 } });
    const rig = await read(page, base);
    const card = slip(page);

    // Start a send on round 2 and hold it in flight.
    await card.locator('[data-choice=fix]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    await card.getByRole('textbox', { name: 'Précision pour la correction' }).fill('Note tour 2');
    const held = rig.holdRequest('agent-message');
    await card.getByRole('button', { name: 'Envoyer à Claude' }).click();

    // Round 3 arrives; owner opens Faire corriger and types a new note with caret in the middle.
    rig.chat.factory.orders = [round3];
    await poll(page);
    await card.locator('[data-choice=fix]').click();
    const box = card.getByRole('textbox', { name: 'Précision pour la correction' });
    await box.focus();
    await page.keyboard.type('Note tour 3', { delay: 20 });
    await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(5, 5));
    await page.keyboard.type('neuve ', { delay: 20 });
    await expect(box).toHaveValue('Note neuve tour 3');

    // Now the old round-2 send resolves -> round 3 stays open and its note stays untouched in UI and storage.
    held.pass();
    await expect(box).toBeVisible();
    await expect(box).toBeFocused();
    await expect(box).toHaveValue('Note neuve tour 3');
    const stored = await page.evaluate(() => {
      const key = Object.keys(localStorage).find((k) => k.endsWith(':objection:fix:draft'));
      return key ? localStorage.getItem(key) : null;
    });
    expect(stored).toContain('Note neuve tour 3');
  });

  test('Small · Held real Enter on confirm Écarter never opens GitHub', { tag: '@flow' }, async ({ page }) => {
    await read(page, contested());
    const browser = await links(page);
    const card = slip(page);
    await card.locator('[data-choice=aside]').click();
    await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
    const confirmBtn = card.getByRole('button', { name: 'Écarter l’objection', exact: true });
    await confirmBtn.focus();

    // Real trusted key repeat: holding Enter down confirms Écarter, focuses Fusionner, and repeated Enter must NOT open GitHub!
    await page.keyboard.down('Enter');
    await page.keyboard.down('Enter');
    await page.keyboard.down('Enter');
    await page.keyboard.up('Enter');
    await expect(act(page).getByRole('link', { name: 'Fusionner #241 sur GitHub' })).toBeFocused();
    expect(browser.opened, 'held Enter on Écarter must not trigger Fusionner').toEqual([]);
  });

  test.describe('Under a finger', () => {
    test.use(small);
    test('Small · Voir le message complet is at least 44 px tall under a finger', { tag: '@flow' }, async ({ page }) => {
      await pocket(page);
      await read(page, contested());
      const card = slip(page);
      await card.locator('[data-choice=fix]').tap();
      const summary = card.locator('details summary');
      await expect(summary).toBeVisible();
      const box = (await summary.boundingBox())!;
      expect(box.height, 'Voir le message complet height under a finger').toBeGreaterThanOrEqual(44);
    });
  });
});

test('A paused version with its detail but no file still shows the link to GitHub', { tag: '@flow' }, async ({ page }) => {
  const first = ready();
  const rig = await works(page, [first], {
    adjust(board) {
      board.desktop.personalDetail = true;
    },
  });
  let detailDone = false;
  let releaseFiles!: () => void;
  const filesHeld = new Promise<void>((resolve) => {
    releaseFiles = resolve;
  });
  const baseHandle = rig.chat.handle;
  rig.chat.handle = (q) => {
    if (q.personal && q.personal.files) {
      return filesHeld.then(() => ({ version: 1, state: 'ok', head: '1'.repeat(40), base: 'main', at: new Date(now).toISOString(), files: [] }));
    }
    if (q.personal) {
      detailDone = true;
      return {
        version: 1,
        state: 'ok',
        head: '1'.repeat(40),
        base: 'main',
        at: new Date(now).toISOString(),
        detail: { body: '', author: 'iris', branch: 'fix', baseBranch: 'main', changed: 2, comments: { partial: false, items: [] }, threads: [], partial: false, checks: [] },
      };
    }
    return baseHandle(q);
  };
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  await expect.poll(() => detailDone).toBe(true);
  // A newer version arrives before files load: this version becomes past with detail loaded and 0 files.
  rig.chat.factory.orders = [{ ...first, movedAt: now + 1, pr: { ...first.pr!, head: '2'.repeat(40) }, tally: { ...first.tally, versions: 2 } }];
  await poll(page);
  await expect(part(page, 'Changement').getByRole('link', { name: /Lire les fichiers de la PR 241 sur GitHub/ })).toBeVisible();
  releaseFiles();
});

test('A paused version that could not be read still shows the link to GitHub', { tag: '@flow' }, async ({ page }) => {
  const first = ready();
  const rig = await works(page, [first], {
    adjust(board) {
      board.desktop.personalDetail = true;
    },
  });
  const { handle } = rig.chat;
  rig.chat.handle = (q) => (q.personal ? Promise.resolve('unavailable') : handle(q));
  await visit(page, 'Usine');
  await lineOf(page, 'redirection').click();
  const change = part(page, 'Changement');
  await expect(change.getByText('La lecture de cette PR a échoué.')).toBeVisible();
  rig.chat.factory.orders = [{ ...first, movedAt: now + 1, pr: { ...first.pr!, head: '2'.repeat(40) }, tally: { ...first.tally, versions: 2 } }];
  await poll(page);
  await expect(change.getByRole('link', { name: /Lire les fichiers de la PR 241 sur GitHub/ })).toHaveCount(1);
});

test('An order sheet act row does not set data-writes when nobody writes', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await pocket(page);
  await read(page, ready());
  await expect(act(page).locator('[data-part=does]')).toBeVisible();
  await expect(page.locator('[data-writes]')).toHaveCount(0);
});

test.describe('Answering a question inside the sheet of an order', () => {
  const askingOrder = () =>
    checking({
      id: 'ci',
      title: 'Réparer la CI',
      threadId: portal.id,
      who: 'owner',
      action: `answer its question: \`fleet context --question ${cause.id}\``,
      waitsSince: now - 47 * 60_000,
    });

  test('At the desk, a question belonging to an order is answered inside its sheet', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await expect(title(page)).toHaveText('Réparer la CI');
    await expect(step(page, 'Question')).toBeVisible();
    const card = sheet(page).locator('[data-part=ask-decision]');
    await expect(card).toBeVisible();
    await expect(card.getByRole('heading', { level: 2 })).toContainText('On corrige la cause de la panne');
    await expect(act(page).getByRole('button', { name: 'Répondre', exact: true })).toHaveCount(0);
    await expect.poll(() => card.locator('[data-part=request-acts]').evaluate((el) => getComputedStyle(el).bottom)).toBe('0px');

    await awake(page);
    await title(page).focus();
    await page.keyboard.press('1');
    await expect(card.getByRole('radio').first()).toBeChecked();
    expect(await filled(page)).toEqual(['Envoyer «\u00a0Corriger la cause\u00a0»']);
    await page.keyboard.press('Enter');
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect(card).toHaveCount(0);
    await expect(sheet(page).locator('[data-part=answered]')).toContainText('Réponse remise');
    await expect(title(page)).toBeFocused();
  });

  test.describe('Sideways under a finger', () => {
    test.use(small);
    test('On a phone held sideways (844 × 390), the sheet question lays out in two columns when there is room, and one at 2× text', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 844, height: 390 });
      await pocket(page);
      const ci = askingOrder();
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [cause],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      const card = sheet(page).locator('[data-part=ask-decision]');
      const prompt = card.locator('[data-part=question-prompt]');
      const answers = card.locator('[data-part=question-answers]');
      await expect(prompt).toBeVisible();
      await expect(answers.getByRole('radio').first()).toBeVisible();
      await expect.poll(async () => {
        const [p, a] = await Promise.all([prompt.boundingBox(), answers.boundingBox()]);
        return !!p && !!a && a.x >= p.x + p.width - 1 && Math.abs(a.y - p.y) < 40;
      }).toBe(true);
      expect(await unfit(page)).toEqual([]);

      await enlarge(page, 2);
      await expect.poll(async () => {
        const [p, a] = await Promise.all([prompt.boundingBox(), answers.boundingBox()]);
        return !!p && !!a && a.y >= p.y + p.height - 1;
      }).toBe(true);
      expect(await unfit(page)).toEqual([]);

      await enlarge(page, 0.5);
      await expect.poll(async () => {
        const [p, a] = await Promise.all([prompt.boundingBox(), answers.boundingBox()]);
        return !!p && !!a && a.x >= p.x + p.width - 1 && Math.abs(a.y - p.y) < 40;
      }).toBe(true);
      await awake(page);
      await answers.getByRole('radio').first().tap();
      await awake(page);
      await card.getByRole('button', { name: /Envoyer/ }).tap();
      await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
      await expect(card).toHaveCount(0);
    });

    test('At 844 × 390, long options keep Envoyer sticky above the bar and keyboard, and .order-who has no grey band', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 844, height: 390 });
      await pocket(page);
      const longAsk = {
        ...cause,
        text: (cause.text.split('. ').slice(0, 2).join('. ') + '. ').repeat(4) + 'On corrige ?',
        options: Array.from({ length: 8 }, (_, i) => `Option ${i + 1}`),
      };
      const ci = askingOrder();
      await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [longAsk],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      const card = sheet(page).locator('[data-part=ask-decision]');
      await expect(card.locator('.choice-row').first()).toBeVisible();

      /** B2: no grey band behind agent name at 844 x 390. */
      const whoBg = await sheet(page).locator('.order-who').evaluate((el) => getComputedStyle(el).backgroundColor);
      const sheetBg = await sheet(page).evaluate((el) => getComputedStyle(el).backgroundColor);
      expect(whoBg === 'rgba(0, 0, 0, 0)' || whoBg === sheetBg).toBe(true);

      /** M3: after picking option 2 on an 8-option question, Envoyer stays sticky in the viewport above the tab bar. */
      await card.locator('.choice-row').nth(1).tap();
      const sendBtn = card.getByRole('button', { name: /Envoyer/ });
      await expect.poll(async () => {
        const box = await sendBtn.boundingBox();
        const barTop = await page.locator('header:has(#bar)').evaluate((el) => el.getBoundingClientRect().top);
        return !!box && box.y >= 0 && box.y + box.height <= barTop + 1;
      }).toBe(true);

      /** Recalling an out-of-view question on a short screen keeps tight top margin (8 px, not 24 px). */
      await sheet(page).evaluate((el) => el.scrollBy(0, 260));
      await expect(card.locator('[data-part=asked-again]')).toBeVisible();
      await card.locator('[data-part=asked-again]').tap();
      await expect.poll(async () => {
        const sTop = await sheet(page).evaluate((el) => el.getBoundingClientRect().top);
        const cTop = await card.evaluate((el) => el.getBoundingClientRect().top);
        return Math.round(cTop - sTop);
      }).toBeLessThanOrEqual(16);

      /** Keyboard open (844 x 190): field and Envoyer remain visible above the keyboard. */
      await card.locator('[data-option-other]').tap();
      await page.setViewportSize({ width: 844, height: 190 });
      const field = card.getByRole('textbox');
      await field.fill('Une réponse');
      await expect.poll(async () => {
        const f = await field.boundingBox();
        const b = await sendBtn.boundingBox();
        return !!f && !!b && f.y + f.height <= 190 && b.y + b.height <= 190;
      }).toBe(true);
    });

    test('On phones (390 × 844 and 844 × 390), sheet question fields are at least 16 px and 44 px tall', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      await pocket(page);
      const freeAsk = { ...cause, options: undefined, recommended: undefined };
      const ci = askingOrder();
      await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [freeAsk],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      const card = sheet(page).locator('[data-part=ask-decision]');
      const field = card.getByRole('textbox');
      await expect(field).toBeVisible();
      for (const [w, h] of [[390, 844], [844, 390]] as const) {
        await page.setViewportSize({ width: w, height: h });
        const metrics = await field.evaluate((el) => ({
          fontSize: parseFloat(getComputedStyle(el).fontSize),
          rowHeight: el.closest('label')!.getBoundingClientRect().height,
        }));
        expect(metrics.fontSize).toBeGreaterThanOrEqual(16);
        expect(metrics.rowHeight).toBeGreaterThanOrEqual(44);
        expect(await unfit(page)).toEqual([]);
      }
    });

    test('At 844 × 390, a question arriving above while scrolled lower shows a sticky foot act leading to it', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 844, height: 390 });
      await pocket(page);
      const asks: typeof cause[] = [];
      const ci = reviewing({ id: 'ci', title: 'Réparer la CI', threadId: portal.id });
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks,
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      await scrolls(sheet(page), 400);
      const checksTop = () => sheet(page).evaluate((el) => Math.round(el.querySelector('[data-step=checking]')!.getBoundingClientRect().top));
      const beforeY = await checksTop();

      rig.asks.push(cause);
      Object.assign(rig.chat.factory.orders[0], askingOrder());
      await poll(page);

      const jump = act(page).getByRole('button', { name: 'Aller à la question' });
      await expect(jump).toBeVisible();
      await expect.poll(async () => {
        const box = await jump.boundingBox();
        const barTop = await page.locator('header:has(#bar)').evaluate((el) => el.getBoundingClientRect().top);
        return !!box && box.y >= 0 && box.y + box.height <= barTop + 1;
      }).toBe(true);
      expect(Math.abs((await checksTop()) - beforeY)).toBeLessThanOrEqual(2);

      await page.waitForTimeout(350);
      await jump.tap();
      await expect.poll(async () => {
        const h2 = await sheet(page).locator('[data-part=ask-decision] h2').boundingBox();
        return !!h2 && h2.y >= 0 && h2.y + h2.height <= 390;
      }).toBe(true);
    });
  });

  test('Opening an order question from the day returns to the exact focus and scroll left there', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1024, height: 520 });
    const ruleOrder = checking({
      id: 'avoirs',
      title: 'Exporter les avoirs',
      threadId: rule.of,
      who: 'owner',
      action: `answer its question: \`fleet context --question ${rule.id}\``,
      waitsSince: now - 25 * 60_000,
    });
    const extra = Array.from({ length: 6 }, (_, i) =>
      ready({ id: `w${i}`, title: `Travail ${i + 1}`, threadId: `t-w${i}`, pr: { ...pr, number: 300 + i, url: `https://github.com/atelier/portail/pull/${300 + i}` } }),
    );
    const rig = await onDay(page, {
      subjects: [
        { ...portal, state: 'working' },
        { id: rule.of, agent: 'droits-des-invites', project: 'portail', slug: 'droits-des-invites', state: 'working' },
        { id: place.of, agent: 'filtres-de-recherche', project: 'portail', slug: 'filtres-de-recherche', state: 'working' },
      ],
      asks: [{ ...cause, minutes: 47 }, rule, place],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ruleOrder, ...extra] });
      },
    });
    const dayPane = page.locator('[data-part=day]');
    const row = dayPane.locator('[data-work] [data-item]').filter({ hasText: 'Exporter les avoirs' });
    await expect(dayPane.locator('[data-part=lead] [data-part=ask-decision]').getByRole('radio').first()).toBeVisible();
    await row.scrollIntoViewIfNeeded();
    const beforeScroll = await dayPane.evaluate((el) => el.scrollTop);
    const beforeY = Math.round((await row.boundingBox())!.y);
    expect(beforeScroll).toBeGreaterThan(0);

    await row.click();
    await expect(title(page)).toHaveText('Exporter les avoirs');
    const card = sheet(page).locator('[data-part=ask-decision]');
    await expect(card).toContainText('Deux agents ont besoin de la même règle');

    await page.keyboard.press('Escape');
    await expect(dayPane).toBeVisible();
    await expect(row).toBeFocused();
    await expect.poll(() => dayPane.evaluate((el) => el.scrollTop)).toBe(beforeScroll);
    await expect.poll(async () => Math.round((await row.boundingBox())!.y)).toBe(beforeY);

    /** Open again, answer inside the sheet, then return to Aujourd’hui. */
    await row.click();
    await expect(card).toBeVisible();
    await awake(page);
    await card.getByRole('radio').first().click();
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect(card).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(dayPane).toBeVisible();
    await expect(dayPane.locator('[data-group=going]')).toContainText('Exporter les avoirs');
  });

  test('Day row and Usine Répondre agree with the sheet even when missions omit the agent', { tag: '@flow' }, async ({ page }) => {
    const ci = checking({
      id: 'ci',
      slug: 'reparer-la-ci',
      title: 'Réparer la CI',
      threadId: portal.id,
      who: 'fleet',
      action: 'review.logic: round 1 runs',
      waitsSince: now - 47 * 60_000,
    });
    await onDay(page, {
      subjects: [
        { ...portal, state: 'working' },
        { ...portal, id: 'zz', slug: 'autre', state: 'working' },
      ],
      asks: [{ ...rule, of: 'zz' }, { ...cause, of: portal.id }],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
      adjust(board) {
        board.desktop.missions = board.desktop.missions.filter((m) => !m.members.some((member) => member.id === portal.id));
      },
    });
    const row = page.locator('[data-part=day] [data-work] [data-item]').filter({ hasText: 'Réparer la CI' });
    await expect(row).toBeVisible();
    await row.click();
    await expect(title(page)).toHaveText('Réparer la CI');
    await expect(sheet(page).locator('[data-part=ask-decision]')).toBeVisible();
    await expect(sheet(page).locator('[data-part=ask-decision] h2')).toContainText('On corrige la cause de la panne');
  });

  test('Clicking Répondre on an order row in Usine opens the question inside its sheet', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    await visit(page, 'Usine');
    const row = page.locator('[data-order=ci]');
    await row.getByRole('button', { name: 'Répondre' }).click();
    await expect(title(page)).toHaveText('Réparer la CI');
    await expect(sheet(page).locator('[data-part=ask-decision]')).toBeVisible();
  });

  test('One living Decision card: choice and text carry cleanly both ways between day and sheet', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const dayCard = page.locator('[data-part=lead] [data-part=ask-decision]');
    const sheetCard = sheet(page).locator('[data-part=ask-decision]');
    await expect(dayCard.getByRole('radio').first()).toBeVisible();
    await awake(page);
    await dayCard.getByRole('radio').nth(0).click();
    await expect(dayCard.getByRole('radio').nth(0)).toBeChecked();

    /** Switch to sheet: day unmounts its card, sheet reads the kept choice and overwrites it. */
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await expect(sheetCard.getByRole('radio').nth(0)).toBeChecked();
    await expect(dayCard).toHaveCount(0);
    await sheetCard.getByRole('radio').nth(1).click();
    await expect(sheetCard.getByRole('radio').nth(1)).toBeChecked();

    /** Switch back to day: sheet unmounts its card, day sees the updated choice (k1, never k0). */
    await page.locator('[data-tab=day]').click();
    await expect(dayCard.getByRole('radio').nth(1)).toBeChecked();
    await expect(sheetCard).toHaveCount(0);

    /** Type free text in the sheet, verify the day shows it, overwrite with radio on the day, verify the sheet shows the radio. */
    await page.locator('[data-tab]').nth(1).click();
    await sheetCard.locator('[data-option-other]').click();
    await sheetCard.getByRole('textbox').fill('Mon texte long');
    await page.locator('[data-tab=day]').click();
    await expect(dayCard.getByRole('textbox')).toHaveValue('Mon texte long');
    await dayCard.getByRole('radio').nth(1).click();
    await page.locator('[data-tab]').nth(1).click();
    await expect(sheetCard.getByRole('radio').nth(1)).toBeChecked();

    /** Send from the day and confirm k1 is sent. */
    await page.locator('[data-tab=day]').click();
    await expect(dayCard.getByRole('radio').nth(1)).toBeChecked();
    await dayCard.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    expect(rig.chat.decisions.calls[0].answers[0].keys).toEqual(['k1']);
  });

  test('In-flight send transfers between sheet and day without allowing a second answer', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const dayCard = page.locator('[data-part=lead] [data-part=ask-decision]');
    const sheetCard = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await expect(sheetCard.getByRole('radio').first()).toBeVisible();
    await sheetCard.getByRole('radio').nth(0).click();
    const held = rig.holdRequest('answer');
    await sheetCard.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(held.waiting).toBe(true);

    /** Switch to day mid-flight: day shows the send in flight and blocks editing or re-sending. */
    await page.locator('[data-tab=day]').click();
    await expect(dayCard.getByRole('button', { name: /Envoi/ })).toBeVisible();
    await expect(dayCard.getByRole('radio').nth(1)).toHaveAttribute('aria-disabled', 'true');
    held.pass();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect(dayCard).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')).length)).toBe(0);
  });

  test('In-flight send started on the day finishes cleanly after opening the sheet', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const dayCard = page.locator('[data-part=lead] [data-part=ask-decision]');
    const sheetCard = sheet(page).locator('[data-part=ask-decision]');
    await expect(dayCard.getByRole('radio').first()).toBeVisible();
    await awake(page);
    await dayCard.getByRole('radio').nth(0).click();
    const held = rig.holdRequest('answer');
    await dayCard.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(held.waiting).toBe(true);

    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await expect(title(page)).toHaveText('Réparer la CI');
    await expect(sheetCard.getByRole('button', { name: /Envoi/ })).toBeVisible();
    await expect(dayCard).toHaveCount(0);
    held.pass();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect(sheetCard).toHaveCount(0);
    await expect(sheet(page).locator('[data-part=answered]')).toContainText('Réponse remise');
  });

  test('Uncertain receipt stays visible in both directions between sheet and day', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const baseHandle = rig.chat.handle;
    let failLookup = true;
    rig.chat.handle = (q) => {
      if (failLookup && q.decision && 'operation' in q.decision) return Promise.resolve('unavailable');
      return baseHandle(q);
    };
    const dayCard = page.locator('[data-part=lead] [data-part=ask-decision]');
    const sheetCard = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await sheetCard.getByRole('radio').nth(0).click();
    rig.chat.decisions.flags.lost = true;
    await sheetCard.getByRole('button', { name: /Envoyer/ }).click();
    await expect(sheetCard).toContainText('Ta réponse est peut-être arrivée');
    await expect(sheetCard.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

    await page.locator('[data-tab=day]').click();
    await expect(dayCard).toContainText('Ta réponse est peut-être arrivée');
    await expect(dayCard.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

    await page.locator('[data-tab]').nth(1).click();
    await expect(sheetCard).toContainText('Ta réponse est peut-être arrivée');
    await expect(sheetCard.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

    /** Once lookup works again, verifying on the day recovers the receipt without resending. */
    failLookup = false;
    await page.locator('[data-tab=day]').click();
    await expect(dayCard).toHaveCount(0);
    expect(rig.chat.decisions.calls.length).toBe(1);
  });

  test.describe('Phone talk pauses background decision reads', () => {
    test.use(small);
    test('Opening full-screen talk on a phone pauses background decision reads', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      await pocket(page);
      const ci = askingOrder();
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [cause],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      let reads = 0;
      const baseHandle = rig.chat.handle;
      rig.chat.handle = (q) => {
        if (q.decision) reads++;
        return baseHandle(q);
      };
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      await expect(sheet(page).locator('[data-part=ask-decision] h2')).toBeVisible();
      await agent(page).getByRole('button', { name: 'Échange' }).tap();
      await expect(sheet(page)).toHaveAttribute('data-talk', 'true');
      const whileOpen = reads;
      await poll(page);
      await expect.poll(() => reads).toBe(whileOpen);
      await agent(page).getByRole('button', { name: /Fermer/ }).tap();
      await poll(page);
      await expect.poll(() => reads).toBeGreaterThan(whileOpen);
    });
  });

  test('Sheet pins the active question while writing, counts others, and keeps focus and keys', { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    const ci = askingOrder();
    const older = { ...place, id: 'older', of: portal.id, minutes: 120 };
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.locator('[data-option-other]').click();
    const field = card.getByRole('textbox');
    await field.fill('Je suis en train');

    /** An older question of the same agent arrives: active card, text, and focus stay intact; count updates to 1 sur 2. */
    rig.asks.unshift(older);
    await poll(page);
    await expect(card.locator('[data-part=request-stands]')).toContainText('Question 1 sur 2');
    await expect(card.getByRole('heading', { level: 2 })).toContainText('On corrige la cause de la panne');
    await expect(field).toBeFocused();
    await page.keyboard.type('n');
    await expect(field).toHaveValue('Je suis en trainn');
    await expect(title(page)).toHaveText('Réparer la CI');

    /** Answering the pinned question brings up the older one next. */
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(() => rig.chat.decisions.calls.length).toBe(1);
    await expect(card.getByRole('heading', { level: 2 })).toContainText('On met les filtres');
    await expect(card.locator('[data-part=request-stands]')).toContainText('Réponse remise');
  });

  test('Remitted clears when the order asks a read-only follow-up or stops asking', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause, { ...place, id: 'two', of: portal.id }],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
      adjust(board) {
        for (const q of board.needsYou.questions.items) if (q.id === 'two') q.actionable = false;
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.getByRole('radio').nth(0).click();
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect(card).toHaveCount(0);
    await expect(sheet(page).locator('[data-part=answered]')).toContainText('Réponse remise');
    await expect(act(page).getByRole('button', { name: 'Répondre' })).toHaveCount(0);

    /** A follow-up read-only question becomes the order's action: remitted clears and Répondre appears leading to the day. */
    rig.chat.factory.orders[0].action = 'answer its question: `fleet context --question two`';
    await poll(page);
    await expect(sheet(page).locator('[data-part=answered]')).toHaveCount(0);
    const answerBtn = act(page).getByRole('button', { name: 'Répondre' });
    await expect(answerBtn).toBeVisible();
    await page.waitForTimeout(350);
    await answerBtn.click();
    await expect(page.locator('[data-part=day] [data-part=readonly-decision]')).toBeVisible();
  });

  test('Remitted clears once the order stops asking', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.getByRole('radio').nth(0).click();
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect(sheet(page).locator('[data-part=answered]')).toContainText('Réponse remise');
    rig.chat.factory.orders[0].who = 'agent';
    rig.chat.factory.orders[0].action = 'running checks';
    await poll(page);
    await expect(sheet(page).locator('[data-part=answered]')).toHaveCount(0);
  });

  test('Next question in the same sheet guards against a fast second click and Enter, without blocking Enter in the talk', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const second = {
      ...place,
      id: 'two',
      of: portal.id,
      options: ['Supprimer la base', 'Garder', 'Trois', 'Quatre', 'Cinq'],
    };
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [{ ...cause, text: 'On y va ?', options: ['Oui', 'Non'] }, second],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    const talkField = agent(page).getByRole('textbox');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await talkField.fill('Note pour agent');
    await card.getByRole('radio').nth(0).click();
    await awake(page);
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect(card.getByRole('heading', { level: 2 })).not.toContainText('On y va ?');

    /** Immediately after replacement, the arrival guard blocks clicks (300 ms) and Enter (400 ms) inside the question, not in the talk. */
    await expect(card).not.toHaveAttribute('data-awake');
    const firstChoice = (await card.locator('.choice-row').first().boundingBox())!;
    await page.mouse.click(firstChoice.x + 20, firstChoice.y + firstChoice.height / 2);
    await expect(card.getByRole('radio').first()).not.toBeChecked();
    await card.locator('[data-option-other]').focus();
    await page.keyboard.press('Enter');
    await expect(card.getByRole('textbox')).toHaveCount(0);
    await talkField.focus();
    await page.keyboard.press('Enter');
    await expect(talkField).toHaveValue('');
    await expect(agent(page)).toContainText('Note pour agent');

    /** Once awake, Enter inside the question acts normally. */
    await awake(page);
    await card.locator('[data-option-other]').focus();
    await page.keyboard.press('Enter');
    await expect(card.getByRole('textbox')).toBeVisible();
    expect(rig.chat.decisions.calls.length).toBe(1);
  });

  test('Answered elsewhere while writing keeps LostDecision with the draft and moves focus to the title', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.locator('[data-option-other]').click();
    await card.getByRole('textbox').fill('Je suis en train');

    rig.asks.splice(0);
    await poll(page);
    await expect(card).toContainText('Cette question n’attend plus ta réponse');
    await expect(card).toContainText('Je suis en train');
    await expect(title(page)).toBeFocused();

    await awake(page);
    await card.getByRole('button', { name: 'Fermer' }).click();
    await expect(card).toHaveCount(0);
    await expect(title(page)).toBeFocused();
  });

  test('Opening a conflict successor inside the sheet stays on the sheet', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const baseHandle = rig.chat.handle;
    let firstAnswer = true;
    rig.chat.handle = (q) => {
      if (q.decision && 'id' in q.decision && q.decision.id === 'q-next') {
        return Promise.resolve({
          id: 'q-next',
          revision: 'rev-next',
          state: 'open',
          questions: [
            {
              id: 'q-next',
              thread: portal.id,
              asker: `${portal.project}/${portal.slug}`,
              project: portal.project,
              text: 'Nouvelle version de la question ?',
              mode: 'single',
              status: 'open',
              seen: 's-next',
              opened: 'o-next',
              options: [
                { key: 'a', label: 'Oui, nouvelle version' },
                { key: 'b', label: 'Non' },
              ],
            },
          ],
        });
      }
      if (q.answer && firstAnswer) {
        firstAnswer = false;
        return Promise.resolve({
          id: cause.id,
          revision: 'rev-conflict',
          state: 'conflict',
          successor: 'q-next',
          questions: [
            {
              id: cause.id,
              thread: portal.id,
              asker: `${portal.project}/${portal.slug}`,
              project: portal.project,
              text: cause.text,
              mode: 'single',
              status: 'superseded',
              seen: 's1',
              opened: 'o1',
              options: [
                { key: 'k0', label: 'Corriger la cause' },
                { key: 'k1', label: 'Retirer le test' },
              ],
            },
          ],
        });
      }
      return baseHandle(q);
    };
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.getByRole('radio').nth(0).click();
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect(card.getByRole('heading', { level: 2 })).toContainText('Nouvelle version de la question ?');
    await expect(title(page)).toHaveText('Réparer la CI');
  });

  test('S1: board advancing before the answer reply never claims Rien n’est parti', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.getByRole('radio').nth(0).click();
    const held = rig.holdRequest('answer');
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(held.waiting).toBe(true);

    /** Daemon commits and advances the order before the HTTP reply returns. */
    held.does();
    Object.assign(rig.chat.factory.orders[0], { who: 'agent', action: 'its agent works', waitsSince: null });
    await poll(page);
    await expect(card).toContainText('Envoi');
    await expect(sheet(page)).not.toContainText('Rien n’est parti');

    held.pass();
    await expect(card).toHaveCount(0);
    await expect(sheet(page)).not.toContainText('Rien n’est parti');
    await expect(sheet(page).locator('[data-part=answered]')).toContainText(/Réponse remise|C’est transmis/);
    await poll(page);
    await expect(sheet(page)).not.toContainText('Rien n’est parti');
    expect(rig.chat.decisions.calls.length).toBe(1);
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')).length)).toBe(0);
  });

  test.describe('S2c at 390 x 844', () => {
    test.use(small);
    test('Uncertain receipt keeps Vérifier l’envoi as the order advances and says C’est transmis once recovered', { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      await pocket(page);
      const ci = askingOrder();
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [cause],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      const baseHandle = rig.chat.handle;
      let cut = false;
      rig.chat.handle = (q) => {
        if (cut && ('decision' in q || 'answer' in q)) {
          if ('answer' in q) {
            void baseHandle(q);
            Object.assign(rig.chat.factory.orders[0], { who: 'agent', action: 'its agent works', waitsSince: null });
          }
          return Promise.resolve('unavailable');
        }
        return baseHandle(q);
      };
      const card = sheet(page).locator('[data-part=ask-decision]');
      await visit(page, 'Usine');
      await lineOf(page, 'ci').tap();
      await expect(card.locator('.choice-row').first()).toBeVisible();
      await card.locator('.choice-row').nth(0).tap();
      await awake(page);
      cut = true;
      await card.getByRole('button', { name: /Envoyer/ }).tap();
      await expect(card).toContainText('Ta réponse est peut-être arrivée');
      await expect(card.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();

      /** While offline and the order has moved on, the sheet keeps Vérifier l'envoi instead of LostDecision. */
      await poll(page);
      await expect(card.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
      await expect(sheet(page)).not.toContainText('Rien n’est parti');

      /** Network returns: receipt is recovered and confirmed with C'est transmis even though the order moved on. */
      cut = false;
      await poll(page);
      await expect(card).toHaveCount(0);
      await expect(sheet(page)).not.toContainText('Rien n’est parti');
      await expect(sheet(page).locator('[data-part=answered]')).toContainText('C’est transmis');
      await poll(page);
      await expect(sheet(page).locator('[data-part=answered]')).toContainText('C’est transmis');
      await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')).length)).toBe(0);
      expect(rig.chat.decisions.calls.length).toBe(1);
    });
  });

  for (const listed of [true, false]) {
    test(`T1/T1w: successor stays shown across polls with typed text and focus (listed=${listed})`, { tag: '@flow' }, async ({ page }) => {
      const ci = askingOrder();
      let after = false;
      const nextPrompt = {
        id: 'q-next',
        thread: portal.id,
        asker: `${portal.project}/${portal.slug}`,
        project: portal.project,
        text: 'Nouvelle version de la question ?',
        mode: 'single' as const,
        status: 'open',
        seen: 's-next',
        opened: 1,
        options: [
          { key: 'a', label: 'Oui, nouvelle version' },
          { key: 'b', label: 'Non' },
        ],
      };
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }],
        asks: [cause],
        today: true,
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
        adjust(board) {
          if (!after) return;
          const old = board.needsYou.questions.items.find((x) => x.id === cause.id);
          board.needsYou.questions.items = listed && old ? [{ ...old, id: 'q-next', text: 'Nouvelle version de la question ?' }] : [];
        },
      });
      const baseHandle = rig.chat.handle;
      rig.chat.handle = (q) => {
        if (q.decision && 'id' in q.decision && q.decision.id === 'q-next') {
          return Promise.resolve({
            version: 1,
            id: 'q-next',
            revision: 'rev-next',
            state: 'open',
            replaces: cause.id,
            ancestors: [cause.id],
            questions: [nextPrompt],
          });
        }
        if (q.answer?.id === cause.id) {
          return Promise.resolve({
            version: 1,
            id: cause.id,
            revision: 'rev-conflict',
            state: 'conflict',
            successor: 'q-next',
            questions: [{ ...nextPrompt, id: cause.id, status: 'superseded' }],
          });
        }
        return baseHandle(q);
      };
      const card = sheet(page).locator('[data-part=ask-decision]');
      await visit(page, 'Usine');
      await lineOf(page, 'ci').click();
      await card.getByRole('radio').nth(0).click();
      await card.getByRole('button', { name: /Envoyer/ }).click();
      await expect(card.getByRole('heading', { level: 2 })).toContainText('Nouvelle version de la question ?');

      /** Type in the successor's free-text box, then poll as the old question leaves the board. */
      await awake(page);
      const check = card.getByRole('button', { name: 'Vérifier et continuer' });
      if (await check.count()) {
        await check.click();
        await awake(page);
      }
      await card.locator('[data-option-other]').click();
      const box = card.getByRole('textbox');
      await box.fill('Je réponds à la nouvelle');
      await box.focus();

      after = true;
      if (listed) rig.chat.factory.orders[0].action = 'answer its question: `fleet context --question q-next`';
      await poll(page);
      await expect(card.getByRole('heading', { level: 2 })).toContainText('Nouvelle version de la question ?');
      await expect(sheet(page)).not.toContainText('Cette question n’attend plus ta réponse');
      await expect(box).toBeFocused();
      await expect(box).toHaveValue('Je réponds à la nouvelle');
      await page.keyboard.type(' !');
      await expect(box).toHaveValue('Je réponds à la nouvelle !');

      /** A second poll keeps the successor and typed text intact. */
      await poll(page);
      await expect(box).toHaveValue('Je réponds à la nouvelle !');
    });
  }

  for (const [end, where, expected] of [
    ['rejected', 'list', 'Envoi refusé'],
    ['conflict', 'list', 'Ta réponse n’est pas partie'],
    ['rejected', 'pr', 'Envoi refusé'],
  ] as const) {
    test(`N4/S3: ${end} while away on ${where} is told once on return to the sheet`, { tag: '@flow' }, async ({ page }) => {
      const ci = askingOrder();
      const rig = await onDay(page, {
        subjects: [{ ...portal, state: 'working' }, { ...guests, state: 'working' }],
        asks: [{ ...rule, id: 'rule', of: guests.id }, cause],
        today: true,
        adjust(b) {
          if (where === 'pr')
            b.prs = {
              total: 1, read: 1, readAt: b.at, requests: [],
              groups: [{ key: 'feedback', items: [{ repo: 'atelier/web', number: 42, title: 'Affiner les droits', fact: 'Changes requested', head: 'a'.repeat(40), updatedAt: b.at, forYou: true }] }],
            };
        },
        prepare({ factory }) {
          Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
        },
      });
      const card = sheet(page).locator('[data-part=ask-decision]');
      await visit(page, 'Usine');
      await lineOf(page, 'ci').click();
      await card.getByRole('radio').nth(0).click();
      const held = rig.holdRequest('answer', true);
      await card.getByRole('button', { name: /Envoyer/ }).click();
      await expect.poll(held.waiting).toBe(true);

      if (where === 'list') await visit(page, 'Usine');
      else {
        await page.keyboard.press('Control+k');
        await page.getByRole('dialog', { name: 'Rechercher' }).getByRole('searchbox').fill('affiner');
        await page.getByRole('option', { name: /^Affiner les droits/ }).click();
        await expect(page.locator('[data-part=sheet]:visible').getByRole('heading', { level: 1 })).toHaveText('Affiner les droits');
      }

      if (end === 'rejected') held.release('rejected');
      else held.release({ version: 1, id: cause.id, state: 'conflict', revision: 'rev-2', questions: [] });
      await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')).length)).toBe(0);

      /** Returning to the sheet tells the refusal once. */
      await page.locator('[data-tab]').nth(1).click();
      await expect(card).toContainText(expected);

      /** Leaving and returning a second time does not repeat the old refusal. */
      await visit(page, 'Usine');
      await page.locator('[data-tab]').nth(1).click();
      await expect(card.getByRole('radio').nth(0)).toBeChecked();
      await expect(card).not.toContainText(expected);
    });
  }

  test('N4/M1: refusal received while reading another machine shows once on the right machine only', { tag: '@flow' }, async ({ page }) => {
    const ci = askingOrder();
    const rig = await onDay(page, {
      subjects: [{ ...portal, state: 'working' }],
      asks: [cause],
      today: true,
      prepare({ factory }) {
        Object.assign(factory, { enabled: true, acts: true, follows: true, projects: ['portail'], orders: [ci] });
      },
    });
    const card = sheet(page).locator('[data-part=ask-decision]');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await card.getByRole('radio').nth(0).click();
    const held = rig.holdRequest('answer', true);
    await card.getByRole('button', { name: /Envoyer/ }).click();
    await expect.poll(held.waiting).toBe(true);

    await choose(page, 'macbook-work');
    await expect(page.locator('[data-part=ask-decision]:visible')).toHaveCount(0);
    held.release('rejected');
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter((k) => k.endsWith(':pending')).length)).toBe(0);
    await expect(page.locator('body')).not.toContainText('Envoi refusé');

    await choose(page, 'Ce poste');
    await page.locator('[data-tab]').filter({ hasText: 'Réparer la CI' }).click();
    await expect(card).toContainText('Envoi refusé');
    await visit(page, 'Usine');
    await lineOf(page, 'ci').click();
    await expect(card).not.toContainText('Envoi refusé');
  });
});
