import { expect, test, type Page } from '@playwright/test';
import type { FullOrder, OrderFact, Piece } from '../src/factory';
import { day, now } from './beside';
import { find, open, openCheck, poll, request } from './rig';
import { evidence, order } from './factory';
import { enlarge, pocket, small, unfit } from './phone';
import { act, agent, lineOf, other, part, passed, pr, read, second, sheet, step, stepsAre, title, worker, works } from './sheet';

test.use({ timezoneId: 'Europe/Paris' });

const minute = 60_000;
const ago = (minutes: number) => now - minutes * minute;
const fact = (kind: string, minutes: number, own: Partial<OrderFact> = {}): OrderFact => ({ kind, by: 'daemon', at: ago(minutes), ...own });
/** An order that waits for its owner to free it, for forty minutes. */
const held = (says: string, own: Partial<FullOrder> = {}, by: 'hold' | 'action' = 'hold') =>
  order('redirection', 'checking', now, {
    title: 'Corriger la redirection après la connexion', project: 'portail', threadId: worker.id, createdAt: ago(26 * 60),
    who: 'owner', hold: by === 'hold' ? says : null, action: says, waitsSince: ago(40), pr: { ...pr, checks: passed('build', 'types', 'tests') }, ...own,
  });
const lacks = (all: Record<string, string>) =>
  evidence(Object.fromEntries(Object.entries(all).map(([name, why]): [string, Omit<Piece, 'name'>] => [name, { state: 'missing', why }])));
const stopped = 'its agent was woken 3 times and brought nothing new: look at its thread, then `fleet order retry redirection`';
const wakes = [fact('submit', 150), fact('wake', 90), fact('wake', 80), fact('wake', 53), fact('stalled', 40)];
/** Its checks fail, and its agent brings nothing new. */
const stalled = (own: Partial<FullOrder> = {}) =>
  held(stopped, { evidence: lacks({ 'checks.required': 'tests failed' }), pr: { ...pr, checks: [...passed('build', 'types'), { name: 'tests', state: 'failed' }] }, facts: wakes, ...own });
/** Nobody could review it: the tool that does is signed out. */
const unread = () =>
  held('the logic review failed 2 times: REVIEWER_UNAVAILABLE: codex ended with exit 1 and no answer: Not logged in. Mend it, then `fleet order retry redirection`', {
    phase: 'reviewing', evidence: lacks({ 'review.logic': 'round 1 has not run' }),
    facts: [fact('submit', 90), fact('review_end', 57, { axis: 'logic', round: 1, status: 'void' }), fact('review_end', 41, { axis: 'logic', round: 1, status: 'void' })],
  });
const reserved = () =>
  held(stopped, { evidence: [{ name: 'paths.reserved', state: 'missing', why: 'it changes config/routes.yml, which no order may: put it back as it is on main' }, ...evidence()], facts: wakes });

/** Nothing moves on the page unless its test runs the clock. */
const still = (page: Page) => page.clock.pauseAt(now + minute);
/** Its agent takes a message, and this window can show its terminal. */
const hears = { adjust: ({ desktop }: { desktop: object }) => void Object.assign(desktop, { jump: true }) };
const ways = (page: Page) => sheet(page).getByRole('list', { name: 'Façons de repartir' }).locator('> li');
const way = (page: Page, name: string) => ways(page).filter({ has: page.getByRole('heading', { name, exact: true }) });
const names = (page: Page) => ways(page).getByRole('heading');
const hint = (page: Page) => way(page, 'Donner un indice et relancer').getByRole('textbox');
const relaunch = (page: Page) => way(page, 'Donner un indice et relancer').getByRole('button');
const top = (page: Page) => sheet(page).evaluate((el) => el.scrollTop);
type Rig = Awaited<ReturnType<typeof read>>;
const letters = ({ calls }: Rig) => calls.flatMap((call) => (call['agent-message']?.message === undefined ? [] : [call['agent-message'].message]));

test('A work that is held says why, where that was read and when, then its ways out, the likeliest first', { tag: '@flow' }, async ({ page }) => {
  await read(page, stalled(), hears);
  await expect(title(page)).toBeFocused();
  await expect(sheet(page).locator('[data-part=name] > p')).toHaveText('Bloquédepuis 08:05, après trois réveils');
  await stepsAre(page).toEqual(['Ce qui bloque', 'Reprendre, à toi', 'Changement, 3 à lire, arrêté ici', 'Contrôles, renvoyé', 'Relecture, à venir']);
  const cause = part(page, 'Un contrôle échoue encore');
  await expect(cause).toContainText('tests');
  await expect(cause).toContainText('Fleet a réveillé Claude trois fois, la dernière fois à 07:52, et rien de nouveau n’est venu.');
  await expect(cause.getByRole('link')).toHaveText('Lu sur GitHub à 08:05');
  await expect(agent(page)).toContainText('Bloqué : un contrôle échoue encore');
  await expect(sheet(page).getByRole('status').first()).toHaveText('Corriger la redirection après la connexion : Un contrôle échoue encore.');

  await expect(part(page, 'Trois façons de repartir')).toBeVisible();
  await expect(names(page)).toHaveText(['Donner un indice et relancer', 'Prendre la main', 'Laisser tomber']);
  await expect(ways(page).getByRole('button')).toHaveText([/^Relancer/, 'Ouvrir son terminal', 'Abandonner…']);
  await expect(ways(page).locator('[data-variant=default]'), 'the likeliest alone is filled').toHaveText(/^Relancer/);
  await expect(act(page), 'nothing says it twice').toHaveCount(0);
  await expect(sheet(page)).not.toContainText(/its agent|fleet order/);

  await step(page, 'Reprendre').click();
  await expect(part(page, 'Trois façons de repartir').getByRole('heading', { level: 2 })).toBeFocused();
});

test('A hint reaches the agent, then the work starts again', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  const words = 'Le test attend une adresse entière.\nRegarde login.spec.ts.';
  await hint(page).fill(words);
  const message = rig.holdRequest('agent-message');
  const retry = rig.holdRequest('order');
  await hint(page).press('Control+Enter');
  await expect.poll(message.waiting).toBe(true);
  await expect(relaunch(page)).toHaveText(/Relance…/);
  await expect(relaunch(page)).toHaveAttribute('data-waiting', 'late');
  expect(retry.waiting(), 'its agent has the hint first').toBe(false);
  message.pass();
  await expect.poll(retry.waiting).toBe(true);
  await expect(way(page, 'Donner un indice et relancer').getByRole('status')).toContainText('Fleet relance son agent. Tu peux aller ailleurs.');
  await expect(hint(page), 'what left stays as it left').toHaveAttribute('readonly', '');
  retry.pass();

  await expect(ways(page)).toHaveCount(0);
  await expect(title(page)).toBeFocused();
  await expect.poll(() => top(page)).toBe(0);
  await expect(sheet(page).locator('[data-part=name] > p')).toHaveText(/^Repartià \d\d:\d\d$/);
  await stepsAre(page).toEqual(expect.arrayContaining(['Fusion, à venir']));
  await expect.poll(() => letters(rig)).toEqual([words]);
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'retry', id: 'redirection' }]);

  rig.chat.factory.orders = [stalled({ movedAt: now + minute })];
  await expect(hint(page), 'the next one starts empty').toHaveValue('');
});

test('A hint that did not leave stays, and one that arrived never leaves twice', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  const line = way(page, 'Donner un indice et relancer').getByRole('alert');
  await hint(page).fill('Regarde login.spec.ts.');
  const refused = rig.holdRequest('agent-message');
  await relaunch(page).click();
  await expect.poll(refused.waiting).toBe(true);
  refused.release('rejected');
  await expect(line).toHaveText('Pas parti : Fleet l’a refusé. Ton indice reste ici.');
  await expect(hint(page)).toHaveValue('Regarde login.spec.ts.');
  expect(rig.chat.factory.acted, 'nothing is started again without it').toEqual([]);

  const retry = rig.holdRequest('order');
  await relaunch(page).click();
  await expect.poll(retry.waiting).toBe(true);
  retry.release('rejected');
  await expect(line).toHaveText('Pas parti : Fleet l’a refusé. Ton indice est arrivé, il ne partira pas deux fois.');
  await expect(hint(page)).toHaveValue('Regarde login.spec.ts.');
  await hint(page).fill('Regarde login.spec.ts.   ');
  await expect(way(page, 'Donner un indice et relancer')).toContainText('ne partira pas deux fois');
  await relaunch(page).click();
  await expect(ways(page)).toHaveCount(0);
  expect(letters(rig), 'what Fleet refused never reached its agent').toEqual(['Regarde login.spec.ts.']);
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'retry', id: 'redirection' }]);
});

test('A hint leaves again for the agent that took the place of the one that had it', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  await hint(page).fill('Regarde login.spec.ts.');
  const retry = rig.holdRequest('order');
  await relaunch(page).click();
  await expect.poll(retry.waiting).toBe(true);
  retry.release('rejected');
  const said = way(page, 'Donner un indice et relancer');
  await expect(said).toContainText('ne partira pas deux fois');

  rig.subjects.find(({ id }) => id === worker.id)!.run = '2';
  await poll(page);
  await expect(said).not.toContainText('Il a déjà ton indice');
  await expect(hint(page)).toHaveValue('Regarde login.spec.ts.');
  await relaunch(page).click();
  await expect(ways(page)).toHaveCount(0);
  const [first, second] = rig.chat.direct;
  expect([first.message, second.message]).toEqual(Array(2).fill('Regarde login.spec.ts.'));
  expect(second.generation).not.toBe(first.generation);
  expect(second.operation).not.toBe(first.operation);
});

test('A lost hint reply is checked before retrying the order', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  rig.chat.state.failAck = true;
  await hint(page).fill('Regarde login.spec.ts.');
  await relaunch(page).click();
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'retry', id: 'redirection' }]);
  await expect.poll(() => letters(rig)).toEqual(['Regarde login.spec.ts.']);
  await expect(ways(page)).toHaveCount(0);
});

test('A canceled signature keeps the hint editable without a receipt request', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  const call = rig.holdRequest('agent-message');
  await hint(page).fill('Vérifie le chemin.');
  await relaunch(page).click();
  await expect.poll(call.waiting).toBe(true);
  call.release('canceled');
  await expect(way(page, 'Donner un indice et relancer')).toContainText('Empreinte annulée, rien n’est parti.');
  await expect(hint(page)).toBeEditable();
  await expect.poll(() => rig.calls.filter((call) => call['agent-message'])).toEqual([]);
});

test('A late send keeps its place if the order stops again', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  await hint(page).fill('Vérifie le chemin.');
  rig.chat.factory.orders = [stalled({ who: 'agent', hold: null, action: 'its agent builds the change', movedAt: now })];
  const call = rig.holdRequest('agent-message');
  await ways(page).getByRole('button', { name: 'Envoyer' }).press('Enter');
  await expect.poll(call.waiting).toBe(true);
  rig.chat.factory.orders = [stalled({ movedAt: now + minute })];
  await expect(hint(page)).toBeVisible();
  await expect(ways(page).getByRole('button', { name: 'Envoi…' })).toBeDisabled();
  await expect(ways(page).getByRole('button', { name: /^Relancer/ })).toHaveCount(0);
  call.pass();
  await expect(ways(page).getByRole('button', { name: /^Relancer/ })).toBeEnabled();
  await expect.poll(() => letters(rig)).toEqual(['Vérifie le chemin.']);
  await expect.poll(() => rig.chat.factory.acted).toEqual([]);
});

test('A paused agent keeps the hint here', { tag: '@flow' }, async ({ page }) => {
  await read(page, stalled(), { adjust: (board) => void (board.paused = true) });
  await hint(page).fill('À reprendre');
  await expect(relaunch(page)).toBeDisabled();
});

test('A cleared proposal leaves no empty message when the order moves', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, reserved(), hears);
  const field = way(page, 'Faire sans').getByRole('textbox');
  await expect(field).toHaveValue(/^Remets/);
  await field.fill('  ');
  rig.chat.factory.orders = [stalled({ who: 'agent', hold: null, action: 'its agent builds the change', movedAt: now })];
  await expect(sheet(page).locator('[data-step=held]')).toHaveCount(0);
  await expect(ways(page)).toHaveCount(0);
});

test('Without a word the work starts again as it is, and a hint too long waits', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  await hint(page).fill('a'.repeat(4097));
  await expect(relaunch(page)).toHaveText(/^Indice trop long/);
  await expect(relaunch(page)).toBeDisabled();
  await expect(way(page, 'Donner un indice et relancer')).toContainText('1 caractère de trop, 4 096 au plus');
  await hint(page).fill('');
  await relaunch(page).click();
  await expect(ways(page)).toHaveCount(0);
  await expect.poll(() => letters(rig)).toEqual([]);
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'retry', id: 'redirection' }]);
});

test('A work that goes on by itself leaves to its owner what they were writing', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled(), hears);
  await hint(page).pressSequentially('Regarde ');
  rig.chat.factory.orders = [stalled({ who: 'agent', hold: null, action: 'its agent builds the change', movedAt: now })];
  const written = way(page, 'Ton indice n’est pas parti');
  await expect(written).toBeVisible();
  await expect(written.getByRole('textbox')).toBeFocused();
  await page.keyboard.type('login.');
  await expect(written.getByRole('textbox')).toHaveValue('Regarde login.');
  await expect(sheet(page).locator('[data-step=held]')).toHaveCount(0);
  const sent = rig.holdRequest('agent-message');
  await written.getByRole('button', { name: 'Envoyer' }).press('Enter');
  await expect.poll(sent.waiting).toBe(true);
  await expect(written.getByRole('textbox')).toHaveAttribute('readonly', '');
  await expect(written.getByRole('button', { name: 'Retirer' })).toBeDisabled();
  sent.pass();
  await expect(ways(page)).toHaveCount(0);
  await expect(title(page), 'who sent it goes on from the title').toBeFocused();
  await expect.poll(() => letters(rig)).toEqual(['Regarde login.']);
  await expect.poll(() => rig.chat.factory.acted).toEqual([]);
});

test('A command is written whole, is copied, and its act checks that it worked', { tag: '@flow' }, async ({ page }) => {
  const copied: string[] = [];
  await page.exposeFunction('copied', (text: string) => void copied.push(text));
  await page.addInitScript(() => {
    const { copied } = window as unknown as { copied: (text: string) => Promise<void> };
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: copied } });
  });
  /** The daemon tells of no change: only what its owner presses reads it again. */
  const rig = await read(page, reserved(), { ...hears, prepare: (chat) => void (chat.factory.follows = false) });
  await expect(part(page, 'Il lui faut un fichier réservé')).toContainText('config/routes.yml');
  await expect(names(page)).toHaveText(['Donner ton accord pour ce fichier', 'Faire sans', 'Continuer sans Fleet']);
  await expect(sheet(page)).toContainText('sauf si tu autorises sa modification');
  const first = way(page, 'Donner ton accord pour ce fichier');
  await expect(first.locator('pre')).toHaveText('fleet order retry redirection --allow config/routes.yml');
  const copy = first.getByRole('button', { name: 'Copier' });
  const wide = await copy.evaluate((el) => el.getBoundingClientRect().width);
  await copy.click();
  await expect(first.getByRole('button', { name: 'Copié' })).toBeVisible();
  await expect.poll(() => first.getByRole('button', { name: 'Copié' }).evaluate((el) => el.getBoundingClientRect().width)).toBe(wide);
  await expect.poll(() => copied).toEqual(['fleet order retry redirection --allow config/routes.yml']);

  await first.getByRole('button', { name: 'Vérifier' }).click();
  await expect(first).toContainText('Ordre relu à 08:45.');
  const updated = reserved();
  updated.evidence[0].why = updated.evidence[0].why!.replace('config/routes.yml', 'config/users.yml');
  rig.chat.factory.orders = [updated];
  await first.getByRole('button', { name: 'Vérifier' }).click();
  await expect(first.locator('pre')).toContainText('config/users.yml');
  rig.chat.factory.orders = [stalled({ who: 'agent', hold: null, action: 'its agent builds the change', movedAt: now })];
  await first.getByRole('button', { name: 'Vérifier' }).click();
  await expect(ways(page)).toHaveCount(0);
  await expect.poll(() => rig.chat.factory.acted).toEqual([]);
});

test('A review that nobody could do says what stopped each try, and how to sign in again', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, unread(), hears);
  const cause = part(page, 'La relecture n’a pas pu se faire, deux fois');
  await expect(cause.getByRole('listitem')).toHaveText(['Essai 1sans résultat, à 07:48', 'Essai 2sans résultat, à 08:04']);
  await expect(cause).toContainText('Au dernier essai, Codex n’était plus connecté sur ce poste.');
  await expect(names(page)).toHaveText(['Reconnecter Codex, puis relancer', 'La relire toi-même', 'Laisser tomber']);
  await expect(ways(page).first().locator('pre')).toHaveText('codex login');
  await ways(page).first().getByRole('button', { name: 'Relancer la relecture' }).click();
  await expect(ways(page)).toHaveCount(0);
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'retry', id: 'redirection' }]);
});

test('A work is given up from its ways out: a question says what that does, and nothing leaves before its act', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, reserved(), hears);
  const last = way(page, 'Continuer sans Fleet').getByRole('button');
  await last.click();
  const ask = page.getByRole('alertdialog', { name: 'Continuer sans Fleet ?' });
  await expect(ask).toContainText('Son agent, sa branche et sa PR restent.');
  await expect(ask.getByLabel('Pourquoi')).toHaveValue('Il lui faut config/routes.yml, qui est réservé.');
  await ask.getByLabel('Pourquoi').fill('Je finis à la main.');
  await page.keyboard.press('Escape');
  await expect(ask).toHaveCount(0);
  await expect(last).toBeFocused();
  await expect.poll(() => rig.chat.factory.acted).toEqual([]);

  await last.click();
  await expect(ask.getByLabel('Pourquoi'), 'what was written is still there').toHaveValue('Je finis à la main.');
  const sent = rig.holdRequest('order');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect.poll(sent.waiting).toBe(true);
  await ask.getByRole('button', { name: 'Fermer' }).click();
  await expect(ask).toHaveCount(0);
  await expect(last).toHaveText(/Abandon…/);
  await expect(act(page), 'it waits where it was pressed').toHaveCount(0);
  sent.release('rejected');
  await expect(way(page, 'Continuer sans Fleet').getByRole('alert')).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await last.click();
  await expect(ask.getByLabel('Pourquoi')).toHaveValue('Je finis à la main.');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect(act(page)).toContainText('Cet ordre est abandonné');
  await expect(ways(page)).toHaveCount(0);
  await expect.poll(() => rig.chat.factory.acted).toEqual([{ act: 'abandon', id: 'redirection', reason: 'Je finis à la main.' }]);
});

test('A suspension of a held work waits in its foot, and leaves it its ways out', { tag: '@flow' }, async ({ page }) => {
  const rig = await read(page, stalled({ acts: ['suspend'] }), hears);
  await (await other(page, 'Suspendre…')).click();
  const ask = page.getByRole('alertdialog', { name: 'Suspendre ce travail ?' });
  await ask.getByLabel('Pourquoi').fill('Après jeudi');
  const sent = rig.holdRequest('order');
  await ask.getByRole('button', { name: 'Suspendre' }).click();
  await expect.poll(sent.waiting).toBe(true);
  await expect(act(page), 'its question says it first').toHaveCount(0);
  await ask.getByRole('button', { name: 'Fermer' }).click();
  await expect(act(page).getByRole('button', { name: 'Suspension…' })).toBeVisible();
  await expect(relaunch(page)).toBeDisabled();
  sent.release('rejected');
  await expect(act(page).getByRole('alert')).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await expect(relaunch(page)).toBeEnabled();
  await (await other(page, 'Suspendre…')).click();
  await expect(ask.getByLabel('Pourquoi')).toHaveValue('Après jeudi');
});

const others = 'Close any other on GitHub without merging it, since its merge would end the order. Its work can open again from a branch that this folder was never on';
for (const [name, one, cause, all] of [
  ['its PR is closed', held('PR #241 is closed: reopen it or abandon the order'), 'Sa PR a été fermée sans être fusionnée', ['La rouvrir > Ouvrir la PR', 'Laisser tomber > Abandonner…']],
  [
    'two PRs come from its folder', held(`2 open PRs come from its folder: #241 (fleet/a), #252 (fleet/b). Only #241 carries the order. ${others}`),
    'Deux PR ouvertes viennent de son dossier', ['Fermer la #252, sans la fusionner > Ouvrir la #252', 'Garder ce qu’elle contient > Nouveau travail'],
  ],
  [
    'no check ran', held('no check ran on PR #241 and main requires none, so nothing proves the change. You need no administrator rights: take the PR out of draft if its CI skips drafts', { pr: { ...pr, checks: [] } }),
    'Aucun contrôle n’a tourné', ['Sortir la PR du brouillon > Ouvrir la PR', 'Lancer un contrôle à la main > Ouvrir les contrôles'],
  ],
  [
    'its agent is gone', held('its thread is gone: `fleet order abandon <id> --reason <text>`, then start it again', { threadId: undefined }, 'action'),
    'Son agent n’existe plus', ['L’abandonner, puis recommencer > Abandonner…', 'Finir sans lui > Ouvrir la PR'],
  ],
  ['its agent waits in its terminal', held('its agent is blocked: look at the pane of web-1', {}, 'action'), 'Il attend dans son terminal', ['Lui répondre dans son terminal > Ouvrir son terminal', 'Laisser tomber > Abandonner…']],
  ['Fleet is paused', held('Fleet is paused: `fleet resume` starts its agent', {}, 'action'), 'Fleet est en pause', ['Reprendre Fleet > Copier, Vérifier']],
  [
    'GitHub takes long', held('a long wait on GitHub since 2026-12-15T05:00:00.000Z: its CI has not ended on the last commit of PR #241, and its agent has nothing to do. Look at its runs on GitHub. The order goes on by itself once they end'),
    'GitHub n’a pas fini ses contrôles', ['Regarder ses contrôles > Ouvrir les contrôles'],
  ],
] as const)
  test(`A work says what holds it when ${name}, and what its owner can do from there`, { tag: '@flow' }, async ({ page }) => {
    await read(page, one, hears);
    await expect(part(page, cause)).toBeVisible();
    await expect(part(page, cause)).toContainText(/(?:Lu sur GitHub|Vu par Fleet|Dit par Fleet) à 08:05/);
    await expect
      .poll(() => ways(page).evaluateAll((rows) => rows.map((row) => `${row.querySelector('h3')!.textContent} > ${[...row.querySelectorAll('button')].map((one) => one.textContent).join(', ')}`)))
      .toEqual(all);
  });

test('What holds a work can come while its page is read: it takes no press at first', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await read(page, stalled({ who: 'agent', hold: null, action: 'its agent builds the change' }), hears);
  await expect(ways(page)).toHaveCount(0);
  await still(page);
  rig.chat.factory.orders = [stalled({ movedAt: now })];
  await expect.poll(async () => (await page.clock.runFor(50), ways(page).count())).toBe(3);
  const drops = way(page, 'Laisser tomber').getByRole('button');
  await drops.click();
  await expect(page.getByRole('alertdialog'), 'it was meant for what stood there').toHaveCount(0);
  await page.clock.runFor(300);
  await drops.click();
  await expect(page.getByRole('alertdialog')).toBeVisible();
});

test('A work that stops beside a version that is kept says what holds it and the other work on its files', { tag: '@flow' }, async ({ page }) => {
  const near = (number: number, title: string) => ({ kind: 'pr' as const, number, url: `https://github.com/atelier/portail/pull/${number}`, title, files: ['src/auth/afterLogin.ts'] });
  const { chat } = await read(page, stalled({ who: 'agent', hold: null, action: 'its agent builds the change', overlaps: [near(8, 'Refaire la connexion')] }), hears);
  const others = part(page, 'Changement').getByRole('region', { name: 'Travaux voisins' }).getByRole('listitem');
  const version = sheet(page).locator('[data-part=name] > p');
  await expect(others).toHaveText(['Refaire la connexion · PR #8 : src/auth/afterLogin.ts']);
  await expect(ways(page)).toHaveCount(0);

  const came = second(stalled({ overlaps: [near(9, 'Trier les routes')] }));
  chat.factory.orders = [came];
  await expect(names(page)).toHaveText(['Donner un indice et relancer', 'Prendre la main', 'Laisser tomber']);
  await expect(others).toHaveText(['Trier les routes · PR #9 : src/auth/afterLogin.ts']);
  await expect(version, 'the page stays on what its owner reads').toContainText('Version 2 est là');

  await hint(page).fill('Regarde login.spec.ts.');
  chat.factory.orders = [{ ...came, overlaps: [] }];
  await expect(others).toHaveCount(0);
  await expect(hint(page)).toHaveValue('Regarde login.spec.ts.');
  await expect(names(page)).toHaveCount(3);
});

test.describe('on a phone', () => {
  test.use({ ...small, colorScheme: 'light' });

  test('Its foot leads to the ways out, and each of them is under a thumb', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    const failing = ['tests', 'types', 'build', 'e2e'].map((name) => ({ name, state: 'failed' as const }));
    await read(page, stalled({ pr: { ...pr, checks: failing } }), hears);
    const choose = act(page).getByRole('button', { name: 'Choisir comment repartir' });
    await expect(part(page, 'Quatre contrôles échouent encore')).toBeInViewport();
    await expect(choose).toHaveAttribute('data-variant', 'default');
    await expect(names(page)).toHaveText(['Donner un indice et relancer', 'Prendre la main', 'Laisser tomber']);
    await expect(way(page, 'Prendre la main'), 'no phone opens a terminal of the computer').toContainText('pas depuis un téléphone');
    await expect(way(page, 'Prendre la main').getByRole('button')).toHaveCount(0);
    await choose.click();
    await expect(part(page, 'Trois façons de repartir').getByRole('heading', { level: 2 })).toBeFocused();
    await expect(hint(page)).toBeInViewport();
    await expect(choose, 'one act is filled at a time').toHaveAttribute('data-variant', 'outline');
    await expect.poll(() => unfit(page)).toEqual([]);
    await expect(relaunch(page).locator('kbd'), 'no key is shown to a finger').toBeHidden();
    await hint(page).fill('Regarde login.spec.ts.');
    await relaunch(page).click();
    await expect(ways(page)).toHaveCount(0);
    await expect(title(page)).toBeFocused();
    await expect.poll(() => top(page)).toBe(0);
  });

  test('A command slides, and what copies it stays in sight', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, reserved(), hears);
    const first = way(page, 'Donner ton accord pour ce fichier');
    const command = first.locator('pre');
    await command.scrollIntoViewIfNeeded();
    await expect(command).toHaveAttribute('data-after');
    await expect(command).not.toHaveCSS('mask-image', 'none');
    await command.evaluate((el) => el.scrollLeft = el.scrollWidth);
    await expect(command).toHaveAttribute('data-before');
    await expect(command).not.toHaveAttribute('data-after');
    const copy = first.getByRole('button', { name: 'Copier' });
    await expect(copy).toBeInViewport({ ratio: 1 });
    await expect.poll(async () => {
      const verify = await first.getByRole('button', { name: 'Vérifier' }).boundingBox();
      return Math.abs((await copy.boundingBox())!.y - verify!.y);
    }).toBeLessThan(2);
    await expect.poll(() => unfit(page)).toEqual([]);
    await enlarge(page, 1.5);
    await command.scrollIntoViewIfNeeded();
    await expect(first.getByRole('button', { name: 'Copier' })).toBeInViewport({ ratio: 1 });
    await expect.poll(() => sheet(page).evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  });
});

test('A silent agent can be nudged once, with a visible message and without an order retry', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await day(page, {
    subjects: [{ id: 't0', project: 'portail', slug: 'importer-les-contacts', agent: 'Iris', activity: { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true } }],
    adjust: ({ desktop }) => void Object.assign(desktop, { jump: true }),
  });
  await find(page, 'Iris');
  const stop = page.getByRole('region', { name: 'Plus rien ne bouge depuis 14 min' });
  await expect(stop.getByRole('button', { name: 'Ouvrir son terminal' })).toBeVisible();
  const wake = stop.getByRole('button', { name: 'Relancer' });
  const message = 'Où en es-tu ? Reprends le travail si tu peux.';
  await expect(stop).toContainText(message);
  const call = rig.holdRequest('agent-message');
  await wake.click();
  await expect.poll(call.waiting).toBe(true);
  await expect(stop.getByRole('button', { name: 'Relance…' })).toBeDisabled();
  call.pass();
  await expect(stop).toContainText('Message envoyé');
  await expect.poll(() => rig.calls.flatMap((call) => call['agent-message']?.message ?? [])).toEqual([message]);
  await expect.poll(() => rig.chat.factory.acted).toEqual([]);
});

test('An old agent page offers no nudge or terminal for a replacement session', { tag: '@flow' }, async ({ page }) => {
  let session = 'session-t0';
  const rig = await day(page, {
    subjects: [{ id: 't0', project: 'portail', slug: 'importer-les-contacts', agent: 'Iris', activity: { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true } }],
    adjust: ({ desktop }) => { desktop.jump = true; desktop.missions[0].members[0].session = session; },
  });
  await find(page, 'Iris');
  const stop = page.getByRole('region', { name: /Plus rien ne bouge depuis/ });
  await expect(stop).toBeVisible();
  session = 'another-session';
  await rig.refresh();
  await expect(page.getByText('Aucune autre session n’a été substituée.')).toBeVisible();
  await expect(stop).toHaveCount(0);
});

test('A later silence does not inherit a failed nudge', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const activity = { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true };
  const rig = await day(page, { subjects: [{ id: 't0', project: 'portail', slug: 'importer-les-contacts', agent: 'Iris', activity }] });
  await find(page, 'Iris');
  const stop = page.getByRole('region', { name: /Plus rien ne bouge depuis/ });
  const call = rig.holdRequest('agent-message');
  await stop.getByRole('button', { name: 'Relancer' }).click();
  await expect.poll(call.waiting).toBe(true);
  call.release('rejected');
  await expect(stop).toContainText('Envoi non confirmé');
  activity.at = new Date(ago(11)).toISOString();
  await rig.refresh();
  await expect(stop).toContainText('depuis 11 min');
  await expect(stop).not.toContainText('Envoi non confirmé');
});

test('An unknown effect gives the exact commands to check it and settle it, never a second send', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ id: 'p-41', agent: 'Iris', summary: 'Publier un commentaire sur GitHub' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const check = request(page);
  await expect(check).toContainText('Fleet ne sait pas si c’est fait');
  await expect(check.getByRole('region', { name: /^Commande/ })).toHaveText(['fleet context --proposal p-41', 'fleet settle p-41 done', 'fleet settle p-41 failed']);
  await expect(check.getByRole('button', { name: 'Copier', exact: true })).toHaveCount(3);
  await expect(check.getByRole('button', { name: /Approuver|Renvoyer/ })).toHaveCount(0);
  await expect.poll(() => chat.factory.acted).toEqual([]);
});

for (const reducedMotion of ['reduce', 'no-preference'] as const)
  test(`A restart lays the move over the new state with motion set to ${reducedMotion}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ reducedMotion });
    await page.addInitScript(() => {
      const { animate } = Element.prototype;
      Element.prototype.animate = function (...args) {
        const move = animate.apply(this, args);
        if (this.matches('.order-body')) move.pause();
        return move;
      };
    });
    await read(page, stalled(), hears);
    await relaunch(page).click();
    await expect(ways(page)).toHaveCount(0);
    const body = sheet(page).locator('.order-body');
    await expect.poll(() => body.evaluate((el) => el.getAnimations().map((move) => (move.effect as KeyframeEffect).getKeyframes()[0].opacity)))
      .toEqual(reducedMotion === 'reduce' ? [] : ['0.3']);
    await expect(title(page)).toBeFocused();
  });

test('A silent agent on an order has a way out on the sheet and a terminal on the desk', { tag: '@flow' }, async ({ page }) => {
  await read(page, stalled({ who: 'agent', action: 'its agent builds the change', hold: null }), {
    ...hears, subjects: [{ ...worker, activity: { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true } }],
  });
  const quiet = sheet(page).getByRole('region', { name: 'Plus rien ne bouge depuis 14 min' });
  await expect(quiet.getByRole('button', { name: 'Relancer' })).toBeVisible();
  await expect(quiet.getByRole('button', { name: 'Ouvrir son terminal' })).toBeVisible();
  await expect(sheet(page)).not.toContainText('Tu n’as rien à faire.');
});

test('An older daemon order without threadId still shows its silent agent on the day and sheet', { tag: '@flow' }, async ({ page }) => {
  const older = stalled({ who: 'agent', action: 'its agent builds the change', hold: null, threadId: undefined });
  await works(page, [older], {
    ...hears, subjects: [{ ...worker, slug: 'redirection', activity: { tool: 'Bash', at: new Date(ago(14)).toISOString(), stalled: true } }],
  });
  await expect(page.locator('[data-part=day]')).toContainText('Son agent ne donne plus de signe.');
  await lineOf(page, older.id).click();
  const quiet = sheet(page).getByRole('region', { name: 'Plus rien ne bouge depuis 14 min' });
  await expect(quiet.getByRole('button', { name: 'Relancer' })).toBeVisible();
  await expect(quiet.getByRole('button', { name: 'Ouvrir son terminal' })).toBeVisible();
});

test.describe('a phone held sideways', () => {
  test.use({ ...small, viewport: { width: 844, height: 390 } });
  test('The ways out and the exchange are both one tap away', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await read(page, reserved(), hears);
    await expect(sheet(page)).not.toContainText('de atelier');
    await expect(way(page, 'Donner ton accord pour ce fichier').getByRole('heading')).toBeInViewport({ ratio: 1 });
    await act(page).getByRole('button', { name: 'Choisir comment repartir' }).tap();
    await expect(way(page, 'Donner ton accord pour ce fichier').getByRole('button', { name: 'Copier' })).toBeInViewport({ ratio: 1 });
    await act(page).getByRole('button', { name: /Écrire à son agent/ }).tap();
    const field = agent(page).getByRole('textbox');
    await expect(field).toBeInViewport({ ratio: 1 });
    await field.tap();
    await expect(field).toBeFocused();
  });
});

test('What holds a work leads to the review of the version that it speaks of', { tag: '@flow' }, async ({ page }) => {
  const one = stalled({ phase: 'reviewing', evidence: lacks({ 'review.logic': 'round 1 waits for an answer' }), pr: { ...pr, checks: passed('build', 'types', 'tests') } });
  const rig = await read(page, one, hears);
  const from = sheet(page).getByRole('button', { name: /^Dit par la relecture/ });
  await expect(from).toBeVisible();
  const waiting = sheet(page).getByRole('button', { name: 'Version 2 est là' });
  rig.chat.factory.orders = [second(one)];
  await expect(waiting).toBeVisible();
  await from.click();
  await expect(waiting).toHaveCount(0);
  await expect(part(page, 'Relecture')).toBeInViewport();
});

test('Structured hold data names the cause and uses hostOf even when the sentence is reworded', { tag: '@flow' }, async ({ page }) => {
  const structuredUnread = held('reworded daemon sentence', {
    phase: 'reviewing',
    held: { kind: 'unread', axis: 'logic', count: 2, command: 'codex', reason: 'REVIEWER_UNAVAILABLE: codex ended with exit 1 and no answer: Not logged in', machine: 'atelier' },
    evidence: lacks({ 'review.logic': 'round 1 has not run' }),
    facts: [fact('submit', 90), fact('review_end', 57, { axis: 'logic', round: 1, status: 'void' }), fact('review_end', 41, { axis: 'logic', round: 1, status: 'void' })],
  });
  await read(page, structuredUnread, hears);
  const cause = part(page, 'La relecture n’a pas pu se faire, deux fois');
  await expect(cause).toContainText('Au dernier essai, Codex n’était plus connecté sur ce poste.');
  await expect(ways(page).first()).toContainText('Dans un terminal sur ce poste :');
  await expect(ways(page).first().locator('pre')).toHaveText('codex login');
});

test('Structured reserved hold names the file and uses hostOf without parsing the sentence', { tag: '@flow' }, async ({ page }) => {
  const structuredReserved = held('reworded daemon sentence', {
    held: { kind: 'reserved', file: 'config/routes.yml', base: 'main', machine: 'atelier' },
    evidence: [{ name: 'paths.reserved', state: 'missing' }, ...evidence()],
    facts: wakes,
  });
  await read(page, structuredReserved, hears);
  await expect(part(page, 'Il lui faut un fichier réservé')).toContainText('config/routes.yml');
  const first = way(page, 'Donner ton accord pour ce fichier');
  await expect(first).toContainText('Dans un terminal sur ce poste :');
  await expect(first.locator('pre')).toHaveText('fleet order retry redirection --allow config/routes.yml');
});

test('A reserved file name with control characters is made visible and gives no command to copy', { tag: '@flow' }, async ({ page }) => {
  const unsafe = held('reworded daemon sentence', {
    held: { kind: 'reserved', file: "tools/Scripts/a'\u0003\necho PWNED > \"$OUT\"\n#", base: 'main', machine: 'atelier' },
    evidence: [{ name: 'paths.reserved', state: 'missing' }, ...evidence()],
    facts: wakes,
  });
  await read(page, unsafe, hears);
  await expect(part(page, 'Il lui faut un fichier réservé')).toContainText("tools/Scripts/a'\\x03\\necho PWNED > \"$OUT\"\\n#");
  const first = way(page, 'Donner ton accord pour ce fichier');
  await expect(first).toContainText('ne peut pas être donnée');
  await expect(first.locator('pre')).toHaveCount(0);
});
