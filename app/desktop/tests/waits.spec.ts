import { expect, test, type Locator, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import { repositories } from './access';
import { beside, cause, day, morning, name, now as today, place } from './beside';
import { order, plain } from './factory';
import { confirm, find, invitation, journal, open, places, plus, projectPage, request, result, seedMessages, sends, toProject, visit } from './rig';
import { sessions } from './blockages';
import { small } from './phone';
import { entries } from './queue';
import { act, agent, look, other, sheet, title, up } from './sheet';
import type { FullOrder, Improvement, Study } from '../src/factory';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
const stopped = () => order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why, acts: ['suspend'] });
const view = (page: Page) => page.locator('[data-part=day], [data-part=project], [data-part=new-work-page]');
const form = (page: Page) => view(page).getByRole('form', { name: 'Nouveau travail' });
/** The page of the factory, or the order that stands in its place. */
const here = (page: Page) => view(page).or(sheet(page));
const button = (page: Page, name: string) => here(page).getByRole('button', { name, exact: true });
const line = (page: Page) => here(page).locator('[data-part=waiting-line]:not(:empty)');
/** A question hides the page from who reads its roles. */
const behind = (page: Page) => page.getByRole('region', { name: 'Ordre', exact: true, includeHidden: true });
const ask = (page: Page) => page.getByRole('alertdialog');
const inside = (page: Page, name: string) => ask(page).getByRole('button', { name, exact: true });
const reason = (page: Page) => ask(page).getByLabel('Pourquoi');
/** The act of a question by its place: its words change. */
const does = (page: Page) => ask(page).locator('button').nth(1);
const waited = (page: Page) => ask(page).locator('[data-part=waiting-line]');
const check = 'Vérifier l’envoi';
const unsure = 'Fleet l’a peut-être reçu. Le vérifier ne l’envoie pas une deuxième fois.';

async function factory(page: Page, orders: FullOrder[] = [stopped()], study?: Study) {
  await page.clock.install({ time: now });
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, projects: ['web'], orders, study }),
  });
  return rig;
}
/** The same on the sheet of its first order. */
async function onSheet(page: Page, orders = [stopped()]) {
  const rig = await factory(page, orders);
  await look(page, orders[0].title!);
  return rig;
}
/** From here on, a test moves the clock of the window by hand. */
const stop = (page: Page) => page.clock.pauseAt(now + 60_000);
/** What stops an order asks why: its question, with a reason, and the button that sends it. */
async function asks(page: Page, name: 'Suspendre' | 'Abandonner', reason: string) {
  await opens(page, name);
  await ask(page).getByLabel('Pourquoi').fill(reason);
  return inside(page, name);
}
/** A menu and a question come with a frame of the window, which a test can have stopped. */
async function opens(page: Page, name: 'Suspendre' | 'Abandonner') {
  const tool = await other(page, `${name}…`);
  await page.clock.runFor(50);
  await tool.click();
  await page.clock.runFor(50);
}
/** Whether the menu of an order still offers to stop it. */
async function offers(page: Page, name: 'Suspendre' | 'Abandonner', can = true) {
  const tool = await other(page, `${name}…`);
  /** A menu comes and leaves with a frame of the window. */
  await page.clock.runFor(50);
  if (can) await expect(tool).toBeEnabled();
  else await expect(tool).toBeDisabled();
  await page.keyboard.press('Escape');
  await page.clock.runFor(50);
  await expect(tool).toHaveCount(0);
}
/** The clock stands still: a question leaves once it has moved. */
async function closed(page: Page) {
  await expect.poll(async () => (await page.clock.runFor(16), ask(page).count())).toBe(0);
}
/** A question whose act is on its way, and whose reply the test holds. */
async function asked(page: Page) {
  const rig = await onSheet(page);
  const sends = await asks(page, 'Suspendre', 'Demain');
  await stop(page);
  const held = rig.holdRequest('order');
  await sends.press('Enter');
  await expect.poll(held.calls).toBe(1);
  return { ...rig, held };
}
/** The reply is lost, and a second later, in the time of the window, Fleet is asked what it has: `asked` counts it. */
async function lose(page: Page, held: { release: (how: string) => void }, asked: () => number, how = 'offline') {
  const before = asked();
  held.release(how);
  await expect.poll(async () => (await page.clock.runFor(1000), asked())).toBeGreaterThan(before);
}

const start = { act: 'start', project: 'web', slug: 'reparer-la-redirection', task: 'Réparer la redirection' } as const;
const opened = (page: Page) => act(page).getByText('Son agent démarre.');
/** A request that is ready to leave, and whose reply the test holds. */
async function typed(page: Page) {
  const rig = await factory(page, []);
  await page.locator('[data-part=new-work]').click();
  await form(page).getByLabel('Demande').fill(start.task);
  await expect(button(page, 'Lancer sur web')).toBeEnabled();
  await stop(page);
  return { ...rig, held: rig.holdRequest('order') };
}

test('A launch says at once what goes on, then for how long, then reads its receipt and never sends twice', { tag: '@flow' }, async ({ page }) => {
  const { chat, held, holdRequest } = await typed(page);
  await button(page, 'Lancer sur web').click();
  await expect(button(page, 'Lancement…')).toBeVisible();
  await expect(button(page, 'Lancement…').locator('[data-part=turning]')).toBeVisible();
  await page.clock.runFor(2999);
  await expect(line(page)).toBeHidden();
  await page.clock.runFor(1);
  await expect(line(page)).toHaveText(/^3 s ?Fleet écrit ton travail\. Tu peux aller ailleurs/);
  await page.clock.runFor(4000);
  await expect(line(page)).toHaveText(/^7 s/);
  await expect(line(page)).toHaveRole('status');
  await expect(line(page).locator('[aria-hidden]'), 'a screen reader is not told each second').toHaveText('7 s');
  await page.clock.runFor(7999);
  await expect(button(page, 'Lancement…')).toBeVisible();
  await page.clock.runFor(1);
  await expect(button(page, check)).toBeFocused();
  await expect(button(page, check).locator('[data-part=turning]')).toHaveCount(0);
  await expect(line(page)).toHaveText(new RegExp(`^15 s ?${unsure}$`));

  await page.keyboard.press('Enter');
  await expect(line(page)).toContainText('Fleet n’a encore rien reçu. L’envoi continue');
  chat.factory.act(start);
  const reads = holdRequest('orders');
  await page.keyboard.press('Enter');
  await expect.poll(reads.calls).toBe(1);
  await page.clock.runFor(299);
  await expect(button(page, check)).toBeVisible();
  await page.clock.runFor(1);
  await expect(button(page, 'Lecture du reçu…')).toBeVisible();
  await page.clock.runFor(2700);
  await expect(line(page)).toContainText('Fleet relit son reçu.');
  reads.pass();
  await expect(opened(page)).toBeVisible();
  held.release({ version: 1, order: start.slug, refused: null });
  await page.clock.runFor(1000);
  await expect(opened(page)).toBeVisible();
  expect(held.calls()).toBe(1);
  expect(chat.factory.orders).toHaveLength(1);
  await places(page).getByRole('button', { name: 'Nouveau travail' }).click();
  await expect(form(page).getByLabel('Demande')).toHaveValue('');
});

test('What does not lead to a page says it after 300 ms', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, chat } = await onSheet(page);
  const sends = await asks(page, 'Suspendre', 'Demain');
  await stop(page);
  const held = holdRequest('order');
  await sends.press('Enter');
  await expect.poll(held.calls).toBe(1);
  await page.clock.runFor(299);
  await expect(inside(page, 'Suspendre')).toHaveAttribute('data-waiting', '');
  await page.clock.runFor(2);
  await expect(inside(page, 'Suspension…')).toBeVisible();
  await inside(page, 'Fermer').press('Enter');
  await closed(page);
  await page.clock.runFor(300);
  await expect(button(page, 'Suspension…')).toBeVisible();
  await page.clock.runFor(2500);
  await expect(line(page)).toHaveText(/^3 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs\.$/);
  await page.clock.runFor(12_000);
  await button(page, check).press('Enter');
  await expect(line(page)).toContainText('Fleet n’a encore rien reçu');
  await expect(ask(page)).toHaveCount(0);
  chat.factory.act({ act: 'suspend', id: 'export', reason: 'Demain' });
  await button(page, check).press('Enter');
  await expect(button(page, 'Reprendre')).toBeVisible();
  await expect(line(page)).toBeHidden();
  expect(held.calls()).toBe(1);
});

test('What did not leave says why where it waited, keeps what was typed, and one press tries again', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await typed(page);
  const ink = () => form(page).getByLabel('Demande').evaluate((el) => [getComputedStyle(el).color, getComputedStyle(el).opacity]);
  const black = await ink();
  await button(page, 'Lancer sur web').click();
  await expect(form(page).getByLabel('Demande')).not.toBeEditable();
  await page.clock.runFor(5000);
  expect(await ink(), 'what is on its way keeps its look').toEqual(black);
  const place = async () => (({ x, y, height }) => ({ x, middle: y + height / 2 }))((await line(page).boundingBox())!);
  const before = await place();
  await lose(page, held, () => chat.factory.calls.length, 'timeout');
  await expect(line(page)).toHaveText('Pas parti : Fleet ne répond pas. Ta demande reste ici.');
  await expect(line(page)).toHaveRole('alert');
  await expect(line(page).locator('[data-tone=destructive]')).toBeVisible();
  expect(await place()).toEqual(before);
  await expect(form(page).getByLabel('Demande')).toHaveValue(start.task);
  await expect(form(page).getByLabel('Demande')).toBeEditable();
  await button(page, 'Lancer sur web').click();
  await expect(opened(page)).toBeVisible();
  expect(chat.factory.orders).toHaveLength(1);
});

test('A reply that was lost is no failure when Fleet has what it was asked', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await typed(page);
  await button(page, 'Lancer sur web').click();
  await expect.poll(held.calls).toBe(1);
  chat.factory.act(start);
  await lose(page, held, () => chat.factory.calls.length);
  await expect(opened(page)).toBeVisible();
  expect(held.calls()).toBe(1);
});

test('What Fleet was still writing down when its reply was lost is found too', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await typed(page);
  await button(page, 'Lancer sur web').click();
  await expect.poll(held.calls).toBe(1);
  held.release('offline');
  await page.clock.runFor(900);
  await expect(line(page)).toBeHidden();
  chat.factory.act(start);
  await expect.poll(async () => (await page.clock.runFor(500), opened(page).isVisible())).toBe(true);
  expect(held.calls()).toBe(1);
});

test('An order of before is not the receipt of a new one', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await typed(page);
  chat.factory.orders = [order(start.slug, 'building', now, { title: start.task })];
  await button(page, 'Lancer sur web').click();
  await expect.poll(held.calls).toBe(1);
  await lose(page, held, () => chat.factory.calls.length);
  await expect(line(page)).toHaveText('Pas parti : hors connexion. Ta demande reste ici.');
});

test('A restart of before is not the receipt of a new one', { tag: '@flow' }, async ({ page }) => {
  const at = now - 500;
  const { holdRequest } = await onSheet(page, [{ ...stopped(), movedAt: at, facts: [{ kind: 'retry', by: 'owner', at }] }]);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await expect.poll(held.calls).toBe(1);
  const reads = holdRequest('orders');
  await lose(page, held, reads.calls);
  await page.clock.runFor(1000);
  reads.pass();
  await expect(line(page)).toHaveText('Pas parti : hors connexion. Rien n’a changé.');
});

test('When nobody knows whether it left, the act reads and does not send', { tag: '@flow' }, async ({ page }) => {
  const { chat, held, holdRequest } = await typed(page);
  chat.factory.failure = 'offline';
  await button(page, 'Lancer sur web').click();
  await expect.poll(held.calls).toBe(1);
  await lose(page, held, () => chat.factory.calls.length);
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  await expect(line(page)).toHaveRole('alert');
  await expect(line(page).locator('[data-tone=warning]')).toBeVisible();
  await expect(button(page, check)).toBeVisible();
  await expect(form(page).getByLabel('Demande')).toBeEditable();
  await page.clock.runFor(300);
  await button(page, check).click();
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  await form(page).getByLabel('Demande').press('Control+Enter');
  await page.clock.runFor(300);
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  expect(held.calls(), 'the key of the field reads too').toBe(1);
  const slow = holdRequest('orders');
  await button(page, check).press('Enter');
  await expect.poll(slow.waiting).toBe(true);
  await page.clock.runFor(3000);
  await expect(line(page)).toHaveText('Fleet relit son reçu.');
  await expect(form(page).getByLabel('Demande'), 'one can write while it is read again').toBeEditable();
  slow.release('offline');
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  chat.factory.failure = undefined;
  await button(page, check).click();
  await expect(line(page)).toHaveText('Pas parti : hors connexion. Ta demande reste ici.');
  await expect(button(page, 'Lancer sur web')).toBeEnabled();
  expect(held.calls()).toBe(1);
  expect(chat.factory.acted).toEqual([]);
});

test('A refusal is certain: it is told even when nothing can be read', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await typed(page);
  chat.factory.failure = 'offline';
  await button(page, 'Lancer sur web').click();
  await expect.poll(held.calls).toBe(1);
  held.release('rejected');
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta demande reste ici.');
});

test('What was read before the reply was lost does not say that it did not leave', { tag: '@flow' }, async ({ page }) => {
  const { chat, held, holdRequest } = await typed(page);
  await button(page, 'Lancer sur web').click();
  await page.clock.runFor(15_000);
  const early = holdRequest('orders');
  await button(page, check).press('Enter');
  await expect.poll(early.calls).toBe(1);
  const empty = chat.handle({ orders: {} });
  const last = holdRequest('orders');
  await lose(page, held, last.calls);
  await page.clock.runFor(3000);
  await expect(line(page)).toHaveText(/^(19|2\d) s ?Fleet relit son reçu\.$/);
  await expect(form(page).getByLabel('Demande'), 'what is still looked for is on its way').not.toBeEditable();
  early.release(empty);
  chat.factory.act(start);
  last.pass();
  await expect(opened(page)).toBeVisible();
  expect(held.calls()).toBe(1);
});

for (const [what, says] of [
  ['did it', ''],
  ['refused', 'Pas parti : Fleet l’a refusé. Rien n’a changé.'],
])
  test(`A receipt that is read after the reply changes nothing, when Fleet ${what}`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await onSheet(page);
    await expect(button(page, 'Relancer la relecture')).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    await button(page, 'Relancer la relecture').click();
    await page.clock.runFor(15_000);
    const early = holdRequest('orders');
    await button(page, check).press('Enter');
    await expect.poll(early.calls).toBe(1);
    const before = chat.handle({ orders: { order: 'export' } });
    holdRequest('orders').release();
    if (says) held.release('rejected');
    else held.pass();
    await offers(page, 'Abandonner');
    if (says) await expect(line(page)).toHaveText(says);
    else await expect(line(page)).toBeHidden();
    await page.clock.runFor(3000);
    if (says) await expect(line(page)).toHaveText(says);
    else await expect(line(page)).toBeHidden();
    early.release(before);
    await page.clock.runFor(1000);
    await offers(page, 'Abandonner');
    if (says) await expect(line(page)).toHaveText(says);
    else await expect(line(page)).toBeHidden();
    expect(held.calls()).toBe(1);
  });

for (const [what, did] of [
  ['a restart', { act: 'retry', id: 'export' }],
  ['a suspension', { act: 'suspend', id: 'export', reason: 'Demain' }],
] as const)
  test(`An act keeps its place until its receipt is read, whatever its order offers since: ${what}`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await onSheet(page);
    await expect(sheet(page)).toContainText('La relecture n’a pas pu se faire, deux fois');
    const sends = did.act === 'suspend' ? await asks(page, 'Suspendre', did.reason) : button(page, 'Relancer la relecture');
    await stop(page);
    const held = holdRequest('order');
    await sends.press('Enter');
    if (did.act === 'suspend') {
      await page.keyboard.press('Escape');
      await closed(page);
    }
    await expect.poll(held.calls).toBe(1);
    chat.factory.act(did);
    await page.clock.runFor(21_000);
    await expect(sheet(page)).not.toContainText('La relecture n’a pas pu se faire, deux fois');
    const place = await button(page, check).boundingBox();
    chat.factory.failure = 'offline';
    await lose(page, held, () => chat.factory.calls.length);
    await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
    expect(await button(page, check).boundingBox()).toEqual(place);
    await offers(page, 'Abandonner', false);
    chat.factory.failure = undefined;
    await button(page, check).press('Enter');
    if (did.act === 'suspend') await expect(button(page, 'Reprendre')).toBeEnabled();
    else await offers(page, 'Suspendre');
    await expect(button(page, check)).toHaveCount(0);
    await expect(line(page)).toBeHidden();
    expect(held.calls()).toBe(1);
  });

test('An act that is done takes no second press before the list is read again', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await expect.poll(held.calls).toBe(1);
  /** Its order moves meanwhile, for a reason of its own. */
  await expect(sheet(page).locator('[data-part=name] > p')).not.toContainText('depuis');
  chat.factory.orders = chat.factory.orders.map((one) => ({ ...one, movedAt: now + 1000, waitsSince: now + 1000 }));
  await page.clock.runFor(21_000);
  await expect(sheet(page).locator('[data-part=name] > p')).toContainText('depuis 11:00');
  const done = chat.factory.act({ act: 'retry', id: 'export' });
  /** The list, the order and what else is read again once it is done: none of them comes. */
  chat.factory.failure = 'timeout';
  const read = chat.factory.calls.length;
  held.release(done);
  await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(read);
  await page.clock.runFor(5000);
  await button(page, 'Relance…').press('Enter');
  await offers(page, 'Abandonner', false);
  await expect(line(page)).toBeHidden();
  chat.factory.failure = undefined;
  await page.clock.runFor(16_000);
  await offers(page, 'Abandonner');
  await expect(button(page, 'Relance…')).toHaveCount(0);
  expect(chat.factory.acted).toHaveLength(1);
});

test('The order that one acts on stays on the page, however the list ranks it since', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [stopped(), order('menu', 'reviewing', now + 60_000, { title: 'Ouvrir le menu', who: 'owner', hold: why, action: why })]);
  await toProject(page);
  const first = projectPage(page).locator('[data-work]').first();
  await expect(first).toContainText('Exporter');
  await look(page, 'Exporter');
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await expect.poll(held.calls).toBe(1);
  chat.factory.act({ act: 'retry', id: 'export' });
  await page.clock.runFor(21_000);
  await expect(title(page)).toHaveText('Exporter');
  await expect(button(page, check)).toBeFocused();
  held.release({ version: 1, order: 'export', refused: null });
  await offers(page, 'Suspendre');
  await expect(title(page)).toHaveText('Exporter');
  await up(page);
  await expect(first).toContainText('Ouvrir le menu');
});

test('An order that one leaves and comes back to still waits for what it was asked', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page, [stopped(), order('menu', 'building', now, { title: 'Ouvrir le menu' })]);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await expect(button(page, 'Relance…')).toBeVisible();
  await look(page, 'Ouvrir le menu');
  await expect(button(page, 'Relance…')).toHaveCount(0);
  await offers(page, 'Abandonner');
  await page.clock.runFor(4000);
  await expect(line(page)).toBeHidden();
  await look(page, 'Exporter');
  await expect(line(page)).toHaveText(/^4 s ?Fleet relance la relecture\. Tu peux aller ailleurs\.$/);
  await expect(button(page, 'Relance…')).toBeVisible();
  await offers(page, 'Abandonner', false);
  await button(page, 'Relance…').click({ force: true });
  expect(held.calls()).toBe(1);

  await look(page, 'Ouvrir le menu');
  held.release('rejected');
  await offers(page, 'Abandonner');
  await look(page, 'Exporter');
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Rien n’a changé.');
  await look(page, 'Ouvrir le menu');
  await look(page, 'Exporter');
  await expect(button(page, 'Relancer la relecture')).toBeEnabled();
  await expect(line(page), 'a failure is told once').toBeHidden();
  expect(chat.factory.acted).toEqual([]);
});

test('An act that takes the place of another one by itself lets a press fall for a moment', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await page.clock.runFor(15_000);
  const reads = holdRequest('orders');
  await button(page, check).click();
  await page.clock.runFor(299);
  await button(page, check).click();
  expect(reads.calls()).toBe(0);
  await page.clock.runFor(1);
  await button(page, check).click();
  await expect.poll(reads.calls).toBe(1);
  held.release('rejected');
  await expect(button(page, 'Relancer la relecture')).toBeEnabled();
  await button(page, 'Relancer la relecture').click();
  await page.clock.runFor(299);
  await button(page, 'Relancer la relecture').click();
  expect(chat.factory.acted, 'a press meant for the receipt sends nothing').toEqual([]);
  await button(page, 'Relancer la relecture').press('Enter');
  await expect.poll(() => chat.factory.acted.length, 'the keyboard is not concerned').toBe(1);
});

test('So does the one that comes once another is over', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page);
  const sends = await asks(page, 'Suspendre', 'Demain');
  await stop(page);
  const held = holdRequest('order');
  await sends.press('Enter');
  await page.keyboard.press('Escape');
  await closed(page);
  await expect.poll(held.calls).toBe(1);
  await page.clock.runFor(15_000);
  await expect(button(page, check)).toBeVisible();
  held.pass();
  await expect(button(page, 'Reprendre')).toBeEnabled();
  await button(page, 'Reprendre').click();
  await page.clock.runFor(299);
  await button(page, 'Reprendre').click();
  expect(chat.factory.acted.map(({ act }) => act)).toEqual(['suspend']);
  await page.clock.runFor(1);
  await button(page, 'Reprendre').click();
  await expect.poll(() => chat.factory.acted.map(({ act }) => act)).toEqual(['suspend', 'resume']);
});

test('A question that is open has not moved, and takes its press', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await onSheet(page);
  const sends = await asks(page, 'Abandonner', 'Plus utile');
  await stop(page);
  const aside = { act: 'suspend', id: 'export', reason: 'Demain' } as const;
  chat.factory.act(aside);
  const read = chat.factory.calls.length;
  await expect.poll(async () => (await page.clock.runFor(2000), chat.factory.calls.length), { intervals: [10] }).toBeGreaterThan(read);
  await expect(page.getByRole('button', { name: 'Reprendre', includeHidden: true })).toHaveCount(1);
  await sends.click();
  await expect.poll(() => chat.factory.acted).toEqual([aside, { act: 'abandon', id: 'export', reason: 'Plus utile' }]);
});

test('A question stays with its act, says for how long, and leaves once Fleet has done it', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await asked(page);
  const place = () => does(page).boundingBox();
  const before = await place();
  const still = () => expect.poll(place).toEqual(before);
  await page.clock.runFor(299);
  await expect(inside(page, 'Annuler')).toBeVisible();
  await page.clock.runFor(2);
  await expect(inside(page, 'Fermer')).toBeVisible();
  await expect(inside(page, 'Suspension…')).toBeFocused();
  await expect(page.locator('[data-part=turning]'), 'one mark turns').toHaveCount(1);
  await expect(reason(page)).toHaveValue('Demain');
  expect(await reason(page).evaluate((el) => !!el.closest('[inert]')), 'what is on its way takes no letter').toBe(true);
  await page.clock.runFor(2697);
  await expect(waited(page)).toBeHidden();
  await page.clock.runFor(2);
  await expect(waited(page)).toHaveText(/^3 s ?Fleet n’a pas encore répondu\.$/);
  await still();
  await page.clock.runFor(12_000);
  await expect(inside(page, check)).toBeFocused();
  await expect(waited(page)).toHaveText(new RegExp(`^15 s ?${unsure}$`));
  await still();
  await page.keyboard.press('Enter');
  await expect(waited(page)).toContainText('Fleet n’a encore rien reçu. L’envoi continue');
  await still();
  chat.factory.act({ act: 'suspend', id: 'export', reason: 'Demain' });
  await page.keyboard.press('Enter');
  await closed(page);
  await expect(button(page, 'Reprendre')).toBeEnabled();
  expect(held.calls()).toBe(1);
});

for (const [how, leave] of [
  ['its button', (page: Page) => inside(page, 'Fermer').click()],
  ['Escape', (page: Page) => page.keyboard.press('Escape')],
] as const)
  test(`A question that one closes with ${how} leaves its wait to its page`, { tag: '@flow' }, async ({ page }) => {
    const { held } = await asked(page);
    await page.clock.runFor(4000);
    const says = behind(page).locator('[data-part=waiting-line]:not(:empty)');
    await expect(says, 'the page behind it does not repeat it').toHaveCount(0);
    await expect(behind(page).locator('[data-part=does]')).toHaveCount(0);
    await leave(page);
    await expect(says, 'nor does it wait for the next second').toHaveText(/^4 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs\.$/);
    await closed(page);
    await expect(button(page, 'Suspension…')).toBeFocused();
    await offers(page, 'Abandonner', false);
    await page.clock.runFor(300);
    await button(page, 'Suspension…').click({ force: true });
    await expect(ask(page)).toHaveCount(0);
    held.pass();
    await expect(button(page, 'Reprendre')).toBeEnabled();
    expect(held.calls()).toBe(1);
  });

test('What is done in a question changes its page once, when the list has it', { tag: '@flow' }, async ({ page }) => {
  const { held } = await asked(page);
  await page.clock.runFor(4000);
  const said = await behind(page).evaluateHandle((stands) => {
    const act = () => stands.querySelector('[data-part=act] [data-part=does]')?.textContent ?? '';
    const all = [act()];
    new MutationObserver(() => all.at(-1) !== act() && all.push(act())).observe(stands, { subtree: true, childList: true, characterData: true });
    return all;
  });
  held.pass();
  await closed(page);
  await expect(button(page, 'Reprendre')).toBeEnabled();
  expect(await said.jsonValue()).toEqual(['', 'Reprendre']);
});

test('A list that comes late after a question is waited for on the page', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await asked(page);
  await page.clock.runFor(4000);
  const done = chat.factory.act({ act: 'suspend', id: 'export', reason: 'Demain' });
  chat.factory.failure = 'timeout';
  held.release(done);
  await closed(page);
  await expect(button(page, 'Relancer la relecture')).toBeDisabled();
  await expect(button(page, 'Autres actions')).toBeFocused();
  await page.clock.runFor(300);
  await expect(button(page, 'Suspension…')).toBeVisible();
  await offers(page, 'Abandonner', false);
  chat.factory.failure = undefined;
  await page.clock.runFor(21_000);
  await expect(button(page, 'Reprendre')).toBeEnabled();
  expect(chat.factory.acted).toHaveLength(1);
});

test('A question stays until its receipt is read, even once nothing reads its order', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page, [stopped(), order('menu', 'building', now, { title: 'Ouvrir le menu' })]);
  const sends = await asks(page, 'Abandonner', 'Plus utile');
  await stop(page);
  const held = holdRequest('order');
  await sends.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  Object.assign(chat.factory, { orders: chat.factory.orders.filter(({ id }) => id !== 'export'), lost: 'export' });
  await page.clock.runFor(21_000);
  await expect(behind(page)).toContainText('n’a pas pu être lu');
  await expect(waited(page)).toHaveText(`21 s${unsure}`);
  held.release('rejected');
  await closed(page);
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
});

test('A question says why its act was not done, and one press tries again', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await asked(page);
  const place = await does(page).boundingBox();
  await page.clock.runFor(5000);
  held.release('rejected');
  await expect(waited(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await expect(waited(page)).toHaveRole('alert');
  await expect(inside(page, 'Annuler')).toBeVisible();
  await expect(inside(page, 'Suspendre')).toBeFocused();
  expect(await does(page).boundingBox()).toEqual(place);
  await expect(reason(page)).toHaveValue('Demain');
  await reason(page).press('End');
  await page.keyboard.type(' matin');
  await inside(page, 'Suspendre').click();
  await expect.poll(() => chat.factory.acted).toEqual([{ act: 'suspend', id: 'export', reason: 'Demain matin' }]);
  await closed(page);
  await expect(button(page, 'Reprendre')).toBeEnabled();
});

test('When nobody knows, a question still reads and does not send, and its words can be copied', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await asked(page);
  chat.factory.failure = 'offline';
  await lose(page, held, () => chat.factory.calls.length);
  await expect(waited(page)).toHaveText(`Hors connexion. ${unsure}`);
  await expect(inside(page, 'Fermer')).toBeVisible();
  expect(await reason(page).evaluate((el) => !!el.closest('[inert]'))).toBe(false);
  chat.factory.failure = undefined;
  await inside(page, check).press('Enter');
  await expect(waited(page)).toHaveText('Pas parti : hors connexion. Ta raison est gardée.');
  await expect(inside(page, 'Suspendre')).toBeEnabled();
  expect(chat.factory.acted).toEqual([]);
});

for (const [when, leaves] of [
  ['at once', async (page) => (await asked(page)).held.pass()],
  [
    'late',
    async (page) => {
      const { held } = await asked(page);
      await page.clock.runFor(4000);
      held.pass();
    },
  ],
  [
    'before anything was sent',
    async (page) => {
      const { chat, holdRequest } = await onSheet(page);
      await asks(page, 'Suspendre', 'Demain');
      await stop(page);
      const reads = holdRequest('orders');
      await page.clock.runFor(21_000);
      await expect.poll(reads.waiting).toBe(true);
      chat.factory.act({ act: 'suspend', id: 'export', reason: 'Demain' });
      reads.pass();
    },
  ],
] as [string, (page: Page) => Promise<void>][])
  test(`A question that leaves by itself ${when} takes along the press that was meant for it`, { tag: '@flow' }, async ({ page }) => {
    await leaves(page);
    await closed(page);
    const { x, y, width, height } = (await page.locator('[data-tab=day]').boundingBox())!;
    const press = () => page.mouse.click(x + width / 2, y + height / 2);
    await expect(button(page, 'Autres actions')).toBeFocused();
    await press();
    await page.clock.runFor(280);
    await press();
    await expect(sheet(page)).toBeVisible();
    await expect(button(page, 'Autres actions')).toBeFocused();
    await page.clock.runFor(20);
    await press();
    await expect(view(page)).toBeVisible();
  });

test('An order suspended from its menu gives the focus back to the menu, before its list is read again', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await onSheet(page);
  const sends = await asks(page, 'Suspendre', 'Demain');
  const reads = holdRequest('orders');
  await sends.press('Enter');
  await expect(ask(page)).toHaveCount(0);
  await expect(button(page, 'Abandonner…')).toBeDisabled();
  await expect(button(page, 'Autres actions')).toBeFocused();
  reads.pass();
  await expect(button(page, 'Reprendre')).toBeEnabled();
  await expect(button(page, 'Autres actions')).toBeFocused();
});

test('A confirmation that answers at once covers the page for 300 ms so a double click does not reach it', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const rig = await open(page, (board) => void ((board.needsYou.questions.items = []), (board.desktop.chiefFresh = true)), true, true, { now });
  seedMessages(rig.chat, 2);
  await rig.refresh();
  const held = rig.holdRequest('fresh');
  await (await plus(page)).getByRole('menuitem', { name: 'Nouvelle conversation…' }).click();
  await expect(ask(page)).toBeVisible();
  await stop(page);
  await inside(page, 'Nouvelle conversation').click();
  await closed(page);
  const target = page.locator('[data-part=open-chief-page]');
  const { x, y, width, height } = (await target.boundingBox())!;
  const press = () => page.mouse.click(x + width / 2, y + height / 2);
  await press();
  await page.clock.runFor(280);
  await press();
  await expect(page.locator('[data-part=chief-page]')).toHaveCount(0);
  await page.clock.runFor(20);
  await press();
  await expect(page.locator('[data-part=chief-page]')).toBeVisible();
  held.pass();
});

test('A question closed by hand does not cover the page behind it', { tag: '@flow' }, async ({ page }) => {
  await onSheet(page);
  await opens(page, 'Suspendre');
  await stop(page);
  await inside(page, 'Annuler').click();
  await closed(page);
  const { x, y, width, height } = (await page.locator('[data-tab=day]').boundingBox())!;
  await page.mouse.click(x + width / 2, y + height / 2);
  await expect(view(page)).toBeVisible();
});

/** The browser has an image to show first: from here on, nothing that the window leaves to a task of its own is drawn. */
const late = (page: Page) => page.evaluate(() => void (MessagePort.prototype.postMessage = () => {}));
for (const [how, says, lost] of [
  ['is refused', 'Cet ordre est déjà terminé.', false],
  ['did not leave', 'Pas parti : hors connexion. Rien n’a changé.', true],
] as const)
  test(`An act that ${how} frees its button in the update that says so: the next press counts`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await onSheet(page);
    await expect(button(page, 'Relancer la relecture')).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    await button(page, 'Relancer la relecture').click();
    await expect.poll(held.waiting).toBe(true);
    if (lost) {
      chat.factory.failure = 'offline';
      await lose(page, held, () => chat.factory.calls.length);
      await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
      chat.factory.failure = undefined;
    }
    await late(page);
    if (lost) await button(page, check).press('Enter');
    else held.release({ version: 1, order: null, refused: 'order retry refused: order export is closed' });
    await expect(line(page)).toHaveText(says);
    await button(page, 'Relancer la relecture').press('Enter');
    await expect.poll(() => chat.factory.acted).toEqual([{ act: 'retry', id: 'export' }]);
  });

test('A question that is refused frees its button in the update that says so: the next press counts', { tag: '@flow' }, async ({ page }) => {
  const { chat, held } = await asked(page);
  await expect.poll(held.waiting).toBe(true);
  await late(page);
  held.release({ version: 1, order: null, refused: 'order suspend refused: order export is closed' });
  await expect(waited(page)).toHaveText('Cet ordre est déjà terminé.');
  await inside(page, 'Suspendre').press('Enter');
  await expect.poll(() => chat.factory.acted).toEqual([{ act: 'suspend', id: 'export', reason: 'Demain' }]);
});

test('A reason that did not leave is kept, and says so', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await onSheet(page);
  const send = await asks(page, 'Suspendre', 'Après la livraison.');
  chat.factory.failure = 'rejected';
  await send.click();
  await expect(waited(page)).toHaveText(/^Pas parti : .+\. Ta raison est gardée\.$/);
  chat.factory.failure = undefined;
  await inside(page, 'Annuler').click();
  await expect(line(page)).toHaveText(/^Pas parti : .+\. Ta raison est gardée\.$/);
  await opens(page, 'Suspendre');
  await expect(reason(page)).toHaveValue('Après la livraison.');
});

test('An act that is refused under an open menu is offered again there in the update that says so', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await onSheet(page);
  const sends = await asks(page, 'Suspendre', 'Après la livraison.');
  await stop(page);
  const held = holdRequest('order');
  await sends.click();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('Escape');
  await closed(page);
  const again = await other(page, 'Suspendre…');
  await page.clock.runFor(50);
  await expect(again).toBeDisabled();
  await behind(page);
  held.release({ version: 1, order: null, refused: 'order suspend refused: order export is closed' });
  await expect(line(page)).toHaveText('Cet ordre est déjà terminé.');
  await expect(again).toBeEnabled();
});

test('A check ends with what it was about', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await onSheet(page);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  const first = holdRequest('order');
  await button(page, 'Relancer la relecture').press('Enter');
  await page.clock.runFor(15_000);
  const slow = holdRequest('orders');
  await button(page, check).press('Enter');
  await expect.poll(slow.calls).toBe(1);
  first.release('rejected');
  await expect(button(page, 'Relancer la relecture')).toBeEnabled();
  holdRequest('orders').release();
  chat.factory.failure = 'offline';
  const second = holdRequest('order');
  await button(page, 'Relancer la relecture').press('Enter');
  await expect.poll(second.calls).toBe(1);
  await lose(page, second, () => chat.factory.calls.length);
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  await page.clock.runFor(1000);
  const asked = chat.factory.calls.length;
  await button(page, check).press('Enter');
  await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(asked);
});

test('A clock that comes late counts no second too many', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await onSheet(page);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  holdRequest('order');
  await button(page, 'Relancer la relecture').press('Enter');
  await page.clock.runFor(4000);
  await expect(line(page)).toHaveText(/^4 s/);
  await page.clock.fastForward(1600);
  await expect(line(page)).toHaveText(/^5 s/);
  await page.clock.runFor(400);
  await expect(line(page)).toHaveText(/^6 s/);
});

test('Each second changes the line alone', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await onSheet(page);
  await expect(button(page, 'Relancer la relecture')).toBeVisible();
  await stop(page);
  holdRequest('order');
  await button(page, 'Relancer la relecture').press('Enter');
  await page.clock.runFor(3000);
  await expect(line(page)).toHaveText(/^3 s/);
  /** The page makes room for the line that has just come. */
  await page.clock.runFor(1000);
  await expect(line(page)).toHaveText(/^4 s/);
  await sheet(page).evaluate((order) => {
    const seen = window as Window & { changed?: string[] };
    seen.changed = [];
    new MutationObserver((all) => {
      for (const { target } of all) {
        const el = target instanceof Element ? target : target.parentElement!;
        seen.changed!.push(el.closest('[data-part=waiting-line]') ? 'line' : el.outerHTML.slice(0, 120));
      }
    }).observe(order, { subtree: true, childList: true, characterData: true, attributes: true });
  });
  await page.clock.runFor(4000);
  await expect(line(page)).toHaveText(/^8 s/);
  const changed = await page.evaluate(() => (window as Window & { changed?: string[] }).changed!);
  expect(changed.length).toBeGreaterThan(3);
  expect(new Set(changed)).toEqual(new Set(['line']));
});

test('On a desk the line comes without moving the act that waits, nor any other', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await onSheet(page);
  const hint = sheet(page).getByText(/Une fois la cause réparée/);
  await expect(hint).toBeVisible();
  await stop(page);
  const places = async () => Promise.all((await sheet(page).getByRole('button').all()).map((one) => one.boundingBox()));
  const before = await places();
  expect(before.length).toBeGreaterThan(6);
  const held = holdRequest('order');
  await button(page, 'Relancer la relecture').click();
  await page.clock.runFor(4000);
  await expect(line(page)).toBeVisible();
  await expect(hint, 'it stands in the place of the hint').toBeHidden();
  await expect.poll(places).toEqual(before);
  await expect.poll(async () => {
    const pressed = (await button(page, 'Relance…').boundingBox())!;
    const said = (await line(page).boundingBox())!;
    return said.x + said.width < pressed.x && said.y < pressed.y + pressed.height;
  }).toBe(true);
  held.release('rejected');
  await expect(hint).toBeHidden();
  await expect(line(page)).toContainText('Pas parti');
  await expect.poll(places).toEqual(before);

  await page.locator('[data-part=new-work]').click();
  await form(page).getByLabel('Demande').fill(start.task);
  await page.clock.runFor(1000);
  await expect(form(page)).toContainText('Fichiers et dossiers réservés');
  const sends = form(page).locator('[type=submit]');
  const place = (await sends.boundingBox())!;
  holdRequest('order');
  await sends.click();
  await page.clock.runFor(4000);
  await expect(line(page)).toBeVisible();
  expect(await sends.boundingBox()).toEqual(place);
  const beside = (await line(page).boundingBox())!;
  expect(beside.x).toBeGreaterThan(place.x + place.width);
  expect(Math.abs(beside.y + beside.height / 2 - place.y - place.height / 2)).toBeLessThan(1);
});

const found = (id: string, title: string): Improvement => ({
  id, target: 'web', title, cause: 'Chaque agent cherche la commande.', request: 'Écris la commande dans le README.',
  proof: 'Le prochain ordre la lance du premier coup.', evidence: [], state: 'open', work: null,
});
test('In a study each act says beside itself what it waits for and why it did not leave', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [], { every: 10, unread: 3, last: null, improvements: [found('i1-1', 'Dire comment lancer les tests'), found('i1-2', 'Raccourcir la consigne')] });
  await toProject(page);
  const [first, second] = ['Dire comment', 'Raccourcir'].map((title) => view(page).getByRole('listitem').filter({ hasText: title }));
  await expect(second).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await second.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(second.getByRole('button', { name: 'Lancement…' })).toBeVisible();
  await expect(first.getByRole('button', { name: 'Lancer sur web' })).toBeDisabled();
  await expect(button(page, 'Analyser maintenant')).toBeDisabled();
  await page.clock.runFor(4000);
  await expect(line(page).filter({ visible: true })).toHaveCount(1);
  await expect(second.getByRole('status')).toHaveText(/^4 s ?Fleet lance cette amélioration\. Tu peux aller ailleurs\.$/);
  held.release('rejected');
  await expect(second.getByRole('alert')).toHaveText('Pas parti : Fleet l’a refusé. Rien n’a changé.');
  await button(page, 'Analyser maintenant').click();
  await expect(view(page).getByText('Analyse de 3 ordres en cours')).toBeVisible();
  await expect(line(page).filter({ visible: true })).toHaveCount(0);
  expect(chat.factory.acted).toEqual([{ act: 'study' }]);
});

for (const [what, name, act, over] of [
  ['an improvement', 'Lancer sur web', { act: 'improve', id: 'i1-1' }, 'Déjà décidées'],
  ['an analysis', 'Analyser maintenant', { act: 'study' }, 'Analyse de 3 ordres en cours'],
] as const)
  test(`In a study what was asked keeps its place until it is over: ${what}`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await factory(page, [], { every: 10, unread: 3, last: null, improvements: [found('i1-1', 'Dire comment lancer les tests'), found('i1-2', 'Raccourcir la consigne')] });
    await toProject(page);
    const next = view(page).getByRole('listitem').filter({ hasText: 'Raccourcir' }).getByRole('button', { name: 'Lancer sur web' });
    await expect(next).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    const place = async (name: string) => (({ x, y }) => ({ x, y }))((await button(page, name).first().boundingBox())!);
    await button(page, name).first().scrollIntoViewIfNeeded();
    const before = await place(name);
    await button(page, name).first().press('Enter');
    await expect.poll(held.calls).toBe(1);
    chat.factory.act(act);
    const read = chat.factory.calls.length;
    await page.clock.runFor(21_000);
    await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(read);
    chat.factory.failure = 'offline';
    await lose(page, held, () => chat.factory.calls.length);
    await expect(line(page).filter({ visible: true })).toHaveText(`Hors connexion. ${unsure}`);
    expect(await place(check)).toEqual(before);
    await expect(next).toBeDisabled();
    chat.factory.failure = undefined;
    await button(page, check).press('Enter');
    await expect(view(page).getByText(over)).toBeVisible();
    await expect(button(page, check)).toHaveCount(0);
    await expect(next).toBeEnabled();
    expect(held.calls()).toBe(1);

    await next.click();
    await page.clock.runFor(299);
    await next.click();
    expect(chat.factory.acted, 'the next one has just come there').toEqual([act]);
    await page.clock.runFor(1);
    await next.click();
    await expect.poll(() => chat.factory.acted).toEqual([act, { act: 'improve', id: 'i1-2' }]);
  });

for (const [name, act] of [
  ['Lancer sur web', { act: 'improve', id: 'i1-1' }],
  ['Écarter', { act: 'dismiss', id: 'i1-1' }],
  ['Analyser maintenant', { act: 'study' }],
] as const)
  test(`In a study what is done takes no second press before the list is read again: ${name}`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await factory(page, [], { every: 10, unread: 3, last: null, improvements: [found('i1-1', 'Dire comment lancer les tests'), found('i1-2', 'Raccourcir la consigne')] });
    await toProject(page);
    await expect(button(page, name).first()).toBeVisible();
    await stop(page);
    const reads = holdRequest('orders');
    await button(page, name).first().press('Enter');
    await expect.poll(reads.waiting).toBe(true);
    await page.clock.runFor(1000);
    const waits = view(page).locator('button[data-waiting]');
    await expect(waits).toBeFocused();
    await expect(view(page).getByRole('listitem').filter({ hasText: 'Raccourcir' }).getByRole('button', { name: 'Écarter' }), 'nor does another one').toBeDisabled();
    await page.keyboard.press('Enter');
    reads.pass();
    await expect(waits).toHaveCount(0);
    await expect(view(page).getByRole('button', { name: 'Écarter' }).last()).toBeEnabled();
    expect(chat.factory.acted).toEqual([act]);
  });

test('In a study what waits is still there for who comes back, and is not asked twice', { tag: '@flow' }, async ({ page }) => {
  const act = { act: 'improve', id: 'i1-1' } as const;
  const { chat, holdRequest } = await factory(page, [], { every: 10, unread: 3, last: null, improvements: [found('i1-1', 'Dire comment lancer les tests'), found('i1-2', 'Raccourcir la consigne')] });
  const back = async () => {
    await projectPage(page).getByRole('button', { name: 'Aujourd’hui' }).press('Enter');
    await expect(projectPage(page)).toHaveCount(0);
    await page.locator('[data-project-link=web]').press('Enter');
    await page.clock.runFor(50);
  };
  const next = view(page).getByRole('listitem').filter({ hasText: 'Raccourcir' }).getByRole('button', { name: 'Lancer sur web' });
  await toProject(page);
  await expect(next).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Lancer sur web').first().press('Enter');
  await expect.poll(held.calls).toBe(1);
  chat.factory.act(act);
  const read = chat.factory.calls.length;
  await page.clock.runFor(21_000);
  await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(read);
  await back();
  await expect(line(page).filter({ visible: true })).toHaveText(`21 s${unsure}`);
  await expect(next).toBeDisabled();

  const list = holdRequest('orders');
  held.release({ version: 1, order: 'web-1', refused: null });
  await expect(button(page, check)).toHaveCount(0);
  await back();
  await expect(view(page).locator('button[data-waiting]')).toHaveCount(1);
  await expect(next).toBeDisabled();
  await next.press('Enter');
  list.pass();
  await expect(next).toBeEnabled();
  expect(chat.factory.acted).toEqual([act]);
  expect(held.calls()).toBe(1);
});

type Day = Awaited<ReturnType<typeof day>>;
/** What this window keeps of what has left, until its receipt. */
const pending = (page: Page, of = '') =>
  page.evaluate((of) => Object.entries(localStorage).find(([key]) => key.includes(of) && key.endsWith(':pending'))![1], of);
const words = 'Quel test échoue ?';
/** Fleet has what was written to Nora. */
const arrives = async (page: Page, { chat }: Day) =>
  void chat.direct.push({
    ...{ mission: 'parent', thread: 't2', generation: createHash('sha256').update('t2').digest('hex'), seq: 1 },
    ...{ operation: (await pending(page)).replace('retry:', ''), message: words, sent: today, received: null, answered: null, reply: null },
  });
/** Where a message is written, where it shows, how it leaves, and how Fleet has it when its reply is lost. */
const talks = {
  'the Chief': {
    field: 'Message au Chief',
    shown: (page: Page) => page.locator('[data-part=message]').last(),
    sends: 'message',
    arrives: async (page: Page, { chat }: Day) => void chat.handle({ message: JSON.parse(await pending(page)) }),
  },
  'an agent': {
    field: 'Message direct à Nora',
    shown: (page: Page) => beside(page).getByRole('region', { name: 'Conversation de l’agent' }).getByRole('article').last(),
    sends: 'agent-message',
    arrives,
  },
  'the agent of an order': {
    field: /^Message direct à /,
    shown: (page: Page) => agent(page).getByRole('region', { name: /^Échange avec / }).getByRole('article').last(),
    sends: 'agent-message',
    arrives,
  },
} as const;
for (const [who, { field, shown, sends, arrives }] of Object.entries(talks))
  test(`A message to ${who} says under itself what it waits for, and is never sent twice`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 944 });
    await page.clock.install({ time: today });
    const orders = [order('export', 'building', today, { title: 'Exporter', threadId: 't2' })];
    const rig = await day(page, { ...morning(), prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, orders }) });
    if (who === 'an agent') {
      await find(page, 'Nora');
      await expect(name(page)).toBeFocused();
      await page.keyboard.press('Enter');
    }
    if (who === 'the agent of an order') {
      await look(page, 'Exporter');
    }
    const box = page.getByRole('textbox', { name: field });
    await box.fill(words);
    await page.clock.pauseAt(today + 60_000);
    const held = rig.holdRequest(sends);
    await box.press('Enter');
    await expect.poll(held.waiting).toBe(true);
    const mark = shown(page).locator('[data-part=turning]');
    await expect(shown(page)).toContainText('Envoi…');
    await page.clock.runFor(299);
    await expect(mark).toHaveCount(0);
    await page.clock.runFor(1);
    await expect(mark).toBeVisible();
    await page.clock.runFor(2700);
    await expect(shown(page)).toContainText(/3 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs\./);
    await box.fill('Et ensuite ?');
    await page.clock.runFor(12_000);
    const reads = shown(page).getByRole('button', { name: check });
    await expect(shown(page)).toContainText(unsure);
    rig.holdRequest(sends).release();
    await reads.click();
    await expect(shown(page)).toContainText('Fleet n’a encore rien reçu. L’envoi continue, rien ne part deux fois.');
    await arrives(page, rig);
    await reads.click();
    await expect(shown(page)).not.toContainText('Fleet n’a');
    await expect(reads).toHaveCount(0);
    held.release('timeout');
    await page.clock.runFor(1000);
    await expect(page.getByText(/^(Envoi )?à vérifier/i).filter({ visible: true })).toHaveCount(0);
    await expect(box).toHaveValue('Et ensuite ?');
    expect(held.calls()).toBe(1);
    expect(rig.calls.filter((call) => call['agent-message']?.message)).toEqual([]);
    expect(rig.calls.filter((call) => call.message)).toHaveLength(who === 'the Chief' ? 1 : 0);
  });

test('An answer says what it waits for in the place of its hint, and is never sent twice', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: today });
  const rig = await day(page, { ...morning(), asks: [cause, place] });
  const acts = request(page).locator('[data-part=request-acts]');
  await request(page).getByRole('radio', { name: /^Retirer le test/ }).click();
  await expect(acts).toContainText('Tu peux encore changer.');
  await page.clock.pauseAt(today + 60_000);
  const held = rig.holdRequest('answer');
  const send = acts.getByRole('button', { name: sends });
  const before = await send.boundingBox();
  await send.click();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(2999);
  await expect(acts).toContainText('Tu peux encore changer.');
  await page.clock.runFor(1);
  await expect(acts.getByRole('status')).toHaveText(/^3 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs, elle est en route\.$/);
  await expect(acts).not.toContainText('Tu peux encore changer.');
  expect(await acts.getByRole('button', { name: 'Envoi…' }).boundingBox()).toEqual(before);
  await page.clock.runFor(12_000);
  await acts.getByRole('button', { name: check }).press('Enter');
  await expect(acts.getByRole('status')).toContainText('Fleet n’a encore rien reçu');
  const operation = await pending(page, ':decision:');
  rig.chat.decisions.receipts.set(operation, {
    ...{ state: 'committed', operation, id: 'cause', committed: new Date(today).toISOString() },
    recipients: [{ thread: 't0', label: 'portail/reparer-la-ci', state: 'delivered' }],
  });
  await acts.getByRole('button', { name: check }).press('Enter');
  await expect(page.getByText('Réponse remise')).toBeVisible();
  held.release('timeout');
  await page.clock.runFor(1000);
  await expect(page.getByText('Réception à vérifier')).toHaveCount(0);
  expect(held.calls()).toBe(1);
  expect(rig.calls.filter((call) => call.answer)).toEqual([]);
});

type Rig = Awaited<ReturnType<typeof open>>;
/** An act, ready to be pressed. */
interface Ready {
  rig: Rig;
  press: () => Promise<void>;
  /** Where it says what it waits for. */
  within: Locator;
  /** What was typed for it. */
  typed?: () => Promise<void>;
}
interface Act {
  reach: (page: Page) => Promise<Ready>;
  /** What is asked of Fleet, and what tells it from a reading. */
  by: 'proposal' | 'proof' | 'review' | 'line';
  sends: (call: ReturnType<typeof journal>[number]) => unknown;
  /** What is known to have done nothing, and what is said of it. */
  not?: string;
  failed: string;
  says?: string;
  done: string | RegExp;
}
/** Presses `yes` in the question of `button`. It is still open when it was not done. */
const through = (page: Page, button: Locator, yes: string, fill?: () => Promise<unknown>) => async () => {
  if (!(await ask(page).count())) {
    await button.press('Enter');
    await page.clock.runFor(100);
    await fill?.();
  }
  await inside(page, yes).press('Enter');
};
async function agreement(page: Page, body = 'Une ligne') {
  const at = Date.now();
  const rig = await open(page, undefined, true, true, {
    now: at,
    eligible: false,
    prepare: ({ queue }) => {
      queue.enabled = true;
      queue.items = entries('proposal', 1, at, 'p');
      queue.proposals = {
        p0: {
          ...{ id: 'p0', agent: 'ops', project: 'portail', tool: 'github.comment', summary: 'Répondre à la review' },
          ...{ args: { body }, preconditions: [], status: 'pending' },
          createdAt: new Date(at - 60_000).toISOString(),
          expiresAt: new Date(at + 3_600_000).toISOString(),
        },
      };
    },
  });
  await find(page, 'Toutes les demandes');
  const all = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await all.locator('[data-reference]').click();
  return { rig, within: ask(page), all, opener: (name: string) => all.getByRole('button', { name }), choose: (name: string) => all.getByRole('radio', { name }).check() };
}
async function checked(page: Page) {
  const { dialog, ...rig } = await result(page);
  const press = (name: string) => dialog.getByRole('button', { name, exact: true });
  return { rig, within: dialog, press };
}
async function edited(page: Page, lines: Rig['chat']['factory']['lines'] = {}) {
  const lesson = { id: 'stall', kind: 'stall' as const, value: null, orders: ['menu', 'panier'], of: 6 };
  const add = { threatAlways: false, wakes: 2, step: null, guidance: null };
  const rig = await open(page, undefined, true, true, {
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, lines, lessons: [{ ...lesson, add }] }),
  });
  return { rig, within: await toProject(page) };
}
const refusedFields = 'Vérifie les champs et le format des captures.';
const keyless = { not: 'canceled', failed: 'Empreinte annulée, rien n’est parti.' };
const verdict = 'Fleet n’a pas encore répondu. Tu peux aller ailleurs, elle est en route.';
/** In a question, « Fermer » says that one can leave. */
const short = 'Fleet n’a pas encore répondu.';

const acts: Record<string, Act> = {
  'An agreement': {
    by: 'proposal',
    sends: (call) => call.proposal && call.proposal.act !== 'read',
    async reach(page) {
      const { opener, choose, ...ready } = await agreement(page);
      await choose('Approuver');
      return { ...ready, press: through(page, opener('Approuver…'), 'Approuver') };
    },
    failed: 'Fleet refuse de l’appliquer en l’état, et la proposition attend toujours. Si ce qu’elle modifie a changé depuis, l’agent doit la proposer à nouveau.',
    says: short,
    done: 'Proposition approuvée. Son action attend que Fleet l’exécute.',
  },
  'A refusal': {
    by: 'proposal',
    sends: (call) => call.proposal && call.proposal.act !== 'read',
    async reach(page) {
      const { opener, choose, all, ...ready } = await agreement(page);
      await choose('Refuser');
      /** They stand on the page, behind the question. */
      const [reason, note] = [all.getByRole('combobox', { name: 'Raison', includeHidden: true }), all.getByRole('textbox', { includeHidden: true })];
      await reason.selectOption('unneeded');
      await note.fill('Déjà fait');
      return {
        ...ready,
        press: through(page, opener('Refuser…'), 'Refuser'),
        typed: async () => (await expect(reason).toHaveValue('unneeded'), expect(note).toHaveValue('Déjà fait')),
      };
    },
    failed: 'Fleet n’a pas pris cette décision. La proposition attend toujours.',
    says: short,
    done: 'Cette proposition est refusée. Rien ne confirme que ta raison a été gardée.',
  },
  'A correction': {
    by: 'proof',
    sends: (call) => call.proof?.action === 'correct',
    async reach(page) {
      const { press, ...ready } = await checked(page);
      await press('Demander une correction').click();
      const field = ready.within.getByLabel('Ce qui doit changer');
      await field.fill('Garde le menu');
      return { ...ready, press: () => press('Envoyer à l’agent').press('Enter'), typed: () => expect(field).toHaveValue('Garde le menu') };
    },
    failed: refusedFields,
    done: 'Correction enregistrée · en attente de réponse',
  },
  'An observation': {
    by: 'proof',
    sends: (call) => call.proof?.action === 'record',
    async reach(page) {
      const { press, ...ready } = await checked(page);
      await press('Ajouter une vérification').click();
      const names = ['Scénario', 'Étapes suivies', 'Comportement observé'];
      for (const name of names) await ready.within.getByLabel(name).fill(name);
      return {
        ...ready,
        press: () => press('Enregistrer mon observation').press('Enter'),
        typed: async () => {
          for (const name of names) await expect(ready.within.getByLabel(name)).toHaveValue(name);
        },
      };
    },
    failed: refusedFields,
    done: 'Observation enregistrée.',
  },
  'A publication': {
    by: 'proof',
    sends: (call) => call.proof?.action === 'publish',
    async reach(page) {
      const { press, ...ready } = await checked(page);
      await press('Préparer la section Vérifications').click();
      await expect(press('Publier sur la PR')).toBeEnabled();
      return { ...ready, press: () => press('Publier sur la PR').press('Enter') };
    },
    failed: refusedFields,
    done: 'Publication confirmée sur GitHub.',
  },
  'A share': {
    by: 'proof',
    sends: (call) => call.proof?.action === 'share',
    async reach(page) {
      const { press, rig } = await checked(page);
      await press('Voir les captures').click();
      await press('Préparer le partage des captures').click();
      await expect(press('Partager ces deux captures')).toBeEnabled();
      return { rig, within: ask(page), press: through(page, press('Partager ces deux captures'), 'Partager les captures') };
    },
    failed: refusedFields,
    says: short,
    done: 'Partage confirmé sur GitHub.',
  },
  'A request of a review': {
    ...keyless,
    by: 'review',
    sends: (call) => call.review?.action === 'confirm',
    async reach(page) {
      const { send, ...rig } = await invitation(page);
      return { rig, within: ask(page), press: through(page, send, 'Envoyer la demande') };
    },
    says: short,
    done: /^Message livré dans Slack/,
  },
  'The end of a follow-up': {
    ...keyless,
    by: 'review',
    sends: (call) => call.review?.action === 'revoke',
    async reach(page) {
      const { send, panel, ...rig } = await invitation(page);
      await send.click();
      await confirm(page, 'Envoyer la demande');
      const stops = panel.getByRole('button', { name: 'Retirer le suivi' });
      await expect(stops).toBeEnabled();
      return { rig, within: ask(page), press: through(page, stops, 'Confirmer le retrait') };
    },
    says: short,
    done: /^Suivi retiré\./,
  },
  'The line of a project': {
    by: 'line',
    sends: (call) => call.line?.workflow,
    async reach(page) {
      const { rig, within } = await edited(page);
      await within.getByRole('button', { name: 'Changer · Code' }).click();
      await within.getByLabel('Consignes pour l’agent').fill('Utilise npm.');
      await within.getByRole('button', { name: 'Revoir le changement' }).click();
      return {
        ...{ rig, within, press: () => within.getByRole('button', { name: /^Enregistrer/ }).press('Enter') },
        typed: () => expect(within).toContainText('Utilise npm.'),
      };
    },
    failed: 'Pas enregistré : Fleet l’a refusé. Tes changements restent ici.',
    says: 'Fleet écrit ces étapes.',
    done: 'Enregistré. Les prochains travaux suivront ces étapes.',
  },
  'A lesson that is put aside': {
    by: 'line',
    sends: (call) => call.line?.workflow,
    async reach(page) {
      const { rig, within } = await edited(page);
      await within.getByRole('button', { name: 'Changer · Code' }).click();
      const field = within.getByLabel('Consignes pour l’agent');
      await field.fill('Utilise npm.');
      return {
        ...{ rig, within, press: () => within.getByRole('button', { name: 'Écarter' }).press('Enter') },
        typed: () => expect(field).toHaveValue('Utilise npm.'),
      };
    },
    failed: 'Pas enregistré : Fleet l’a refusé. Rien n’a changé.',
    says: 'Fleet écarte cette proposition.',
    done: 'Proposition écartée. Elle ne reviendra pas.',
  },
};
/** Only one of them shows: in the question, or in the foot of the page. */
const toldIn = (within: Locator) => within.locator('[data-part=waiting-line]').filter({ visible: true });
for (const [what, act] of Object.entries(acts))
  test(`${what} says in its place why it was not done and for how long it waits, and is never sent twice`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { rig, press, within, typed } = await act.reach(page);
    const calls = journal(rig.chat);
    await page.clock.pauseAt(Date.now() + 60_000);
    const told = toldIn(within);

    const refused = rig.holdRequest(act.by, true);
    await press();
    await expect.poll(refused.waiting).toBe(true);
    refused.release(act.not ?? 'rejected');
    await expect(told).toHaveText(act.failed);
    await expect(told).toHaveRole('alert');
    await typed?.();

    const held = rig.holdRequest(act.by, true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    await page.clock.runFor(2999);
    await expect(told).toHaveCount(0);
    await page.clock.runFor(1);
    await expect(told).toHaveText(`3 s${act.says ?? `${short} Tu peux aller ailleurs.`}`);
    await page.clock.runFor(12_000);
    await expect(told).toHaveText(`15 s${unsure}`);
    const checks = within.getByRole('button', { name: check });
    await checks.press('Enter');
    await expect(told).toContainText('Fleet n’a encore rien reçu. L’envoi continue, rien ne part deux fois.');
    held.does();
    await checks.press('Enter');
    await expect(page.getByText(act.done).filter({ visible: true }).first()).toBeVisible();
    await expect.poll(async () => (await page.clock.runFor(16), told.count())).toBe(0);
    expect(calls.filter(act.sends)).toHaveLength(1);
  });

for (const [what, works] of [
  ['A share', ({ proofs }) => void (proofs.flags.partial = true)],
  ['A request of a review', ({ proofs }) => void (proofs.sending.unknown = true)],
] as [string, (chat: Rig['chat']) => void][])
  test(`${what} that Fleet has and still works on says so, and does not leave again`, { tag: '@flow' }, async ({ page }) => {
    const { reach, by, sends } = acts[what];
    await page.clock.install();
    const { rig, press, within } = await reach(page);
    const calls = journal(rig.chat);
    await page.clock.pauseAt(Date.now() + 60_000);
    works(rig.chat);
    const held = rig.holdRequest(by, true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    held.does();
    await page.clock.runFor(15_000);
    const checks = within.getByRole('button', { name: check });
    await checks.press('Enter');
    await expect(toldIn(within)).toHaveText('15 sFleet l’a reçu et y travaille encore. Rien ne part deux fois.');
    await expect(checks).toBeEnabled();
    expect(calls.filter(sends)).toHaveLength(1);
    held.pass();
    await expect(page.getByText(/^Envoi à vérifier/).filter({ visible: true }).first()).toBeVisible();
  });

for (const [what, says] of [
  ['A share', 'Consulter l’opération'],
  ['A request of a review', 'Réponse perdue. Consulte le reçu avant de continuer.'],
])
  for (const [how, leave] of [
    ['leaves its question', async () => {}],
    ['comes after its question was closed', async (page: Page) => (await page.keyboard.press('Escape'), closed(page))],
  ] as const)
    test(`${what} whose lost reply ${how} waits no more`, { tag: '@flow' }, async ({ page }) => {
      const { reach, by } = acts[what];
      await page.clock.install();
      const { rig, press } = await reach(page);
      await page.clock.pauseAt(Date.now() + 60_000);
      const held = rig.holdRequest(by, true);
      await press();
      await expect.poll(held.waiting).toBe(true);
      await page.clock.runFor(4000);
      await leave(page);
      await expect(page.locator('button[data-waiting]')).toHaveCount(1);
      held.release('timeout');
      await expect(page.getByText(says).filter({ visible: true }).first()).toBeVisible();
      await closed(page);
      await page.clock.runFor(1000);
      await expect(page.locator('button[data-waiting]')).toHaveCount(0);
      await expect(page.locator('[data-part=turning]:visible')).toHaveCount(0);
    });

for (const [what, reason, theirs] of [
  ['The line of a project', 'Tes changements restent ici.', { wakes: 3 }],
  ['A lesson that is put aside', 'Rien n’a changé.', { dismissed: ['tests'] }],
] as const) {
  test(`${what} is looked for when its reply was lost`, { tag: '@flow' }, async ({ page }) => {
    const { reach, by, sends, done } = acts[what];
    await page.clock.install();
    const { rig, press, within, typed } = await reach(page);
    const calls = journal(rig.chat);
    await page.clock.pauseAt(Date.now() + 60_000);
    const first = rig.holdRequest(by, true);
    await press();
    await expect.poll(first.waiting).toBe(true);
    first.release('timeout');
    await expect(toldIn(within)).toHaveCount(0);
    await page.clock.runFor(1000);
    await expect(toldIn(within)).toHaveText(`Pas enregistré : Fleet ne répond pas. ${reason}`);
    await typed?.();
    const second = rig.holdRequest(by, true);
    await press();
    await expect.poll(second.waiting).toBe(true);
    second.does();
    second.release('timeout');
    await expect.poll(async () => (await page.clock.runFor(500), within.getByText(done).isVisible())).toBe(true);
    await expect(toldIn(within)).toHaveCount(0);
    expect(calls.filter(sends)).toHaveLength(1);
  });

  test(`${what} that another window wrote first is no receipt, and is to be compared`, { tag: '@flow' }, async ({ page }) => {
    const { reach, by } = acts[what];
    await page.clock.install();
    const { rig, press, within, typed } = await reach(page);
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest(by, true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    rig.chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, ...theirs } as typeof plain };
    held.release('timeout');
    const changed = within.getByText('Ces étapes ont changé depuis ton brouillon.');
    await expect.poll(async () => (await page.clock.runFor(500), changed.isVisible())).toBe(true);
    await expect(toldIn(within)).toHaveCount(0);
    await typed?.();
  });
}

for (const [where, gone] of [
  ['at its act', false],
  ['over the line that it has left', true],
] as const)
  test(`A lesson that another one was put aside before says so ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { rig, within } = await edited(page, { web: { revision: 'r1', workflow: { ...plain, dismissed: ['tests'] } } });
    const aside = within.getByRole('button', { name: 'Écarter' });
    await expect(aside).toBeEnabled();
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest('line', true);
    await aside.press('Enter');
    await expect.poll(held.waiting).toBe(true);
    /** Two names that read as one once they are joined. */
    rig.chat.factory.lines.web = { revision: 'r9', workflow: { ...plain, dismissed: ['tests,stall'] } };
    if (gone) rig.chat.factory.lessons = [];
    held.release('timeout');
    const says = within.getByText('Ces étapes ont changé entre-temps.');
    await expect.poll(async () => (await page.clock.runFor(500), says.count())).toBe(1);
    await expect(aside).toHaveCount(gone ? 0 : 1);
    await expect(toldIn(within)).toHaveCount(gone ? 0 : 1);
  });

test.describe('A project on a phone', () => {
  test.use({ ...small, viewport: { width: 390, height: 844 } });

  test('The hand that saves a line stays over the check of its receipt', { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { rig, within } = await acts['The line of a project'].reach(page);
    const save = within.getByRole('button', { name: /^(Enregistrer 1 changement|Enregistrement…)$/ });
    await save.scrollIntoViewIfNeeded();
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest('line', true);
    const before = await save.boundingBox();
    await save.tap();
    await expect.poll(held.waiting).toBe(true);
    await page.clock.runFor(3000);
    await expect(toldIn(within)).toContainText('Fleet écrit ces étapes.');
    await expect.poll(() => save.boundingBox()).toEqual(before);
    await page.clock.runFor(12_000);
    const receipt = within.getByRole('button', { name: check });
    await expect.poll(() => receipt.boundingBox()).toEqual(before);
    held.pass();
  });
});

test('A repair refused because the line was already repaired still says why', { tag: '@flow' }, async ({ page }) => {
  const { rig, within } = await edited(page, { web: { revision: 'r1', workflow: plain, problem: 'its file is damaged' } });
  await within.getByRole('button', { name: 'Revoir le changement' }).click();
  rig.chat.factory.lines.web = { revision: 'r2', workflow: plain };
  await within.getByRole('button', { name: /^Enregistrer/ }).click();
  await expect(within.getByText('Ces étapes ont changé entre-temps.')).toBeVisible();
  await expect(within.getByRole('button', { name: /^Enregistrer/ })).toHaveCount(0);
});

test('A damaged line is no receipt of its own repair', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, within } = await edited(page, { web: { revision: 'r1', workflow: plain, problem: 'its file is damaged' } });
  await within.getByRole('button', { name: 'Revoir le changement' }).click();
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = rig.holdRequest('line', true);
  await within.getByRole('button', { name: /^Enregistrer/ }).press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(15_000);
  const checks = within.getByRole('button', { name: check });
  await checks.press('Enter');
  await expect(toldIn(within)).toContainText('Fleet n’a encore rien reçu.');
  held.does();
  await checks.press('Enter');
  await expect(within.getByText('Enregistré. Les prochains travaux suivront ces étapes.')).toBeVisible();
  expect(rig.chat.factory.lines.web).toMatchObject({ revision: 'r2', workflow: plain });
});

test('A line that is damaged in another way since is no receipt of its repair', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, within } = await edited(page, { web: { revision: 'r1', workflow: plain, problem: 'its file is damaged' } });
  await within.getByRole('button', { name: 'Revoir le changement' }).click();
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = rig.holdRequest('line', true);
  await within.getByRole('button', { name: /^Enregistrer/ }).press('Enter');
  await expect.poll(held.waiting).toBe(true);
  rig.chat.factory.lines.web = { revision: 'r9', workflow: plain, problem: 'it is not UTF-8' };
  held.release('timeout');
  await expect.poll(async () => (await page.clock.runFor(500), toldIn(within).count())).toBe(1);
  await expect(toldIn(within)).toHaveText('Ces étapes ont changé entre-temps.');
  await expect(within.getByText('it is not UTF-8')).toBeVisible();
  await expect(within.getByText('Enregistré. Les prochains travaux suivront ces étapes.')).toHaveCount(0);
});

test('A lesson that waits keeps its place when one writes it on the line meanwhile', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, press, within } = await acts['A lesson that is put aside'].reach(page);
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = rig.holdRequest('line', true);
  await press();
  await expect.poll(held.waiting).toBe(true);
  await within.getByRole('region', { name: 'Propositions du projet' }).getByRole('button', { name: 'Ajouter' }).press('Enter');
  const steps = within.getByRole('list', { name: 'Étapes' });
  await expect(steps).toContainText('après deux essais');
  const review = within.getByRole('button', { name: 'Revoir les 2 changements' });
  await expect(review, 'the line that says what waits is on this step').toBeDisabled();
  await page.clock.runFor(15_000);
  held.does();
  await within.getByRole('button', { name: check }).press('Enter');
  await expect(within.getByText('Proposition écartée. Elle ne reviendra pas.')).toBeVisible();
  await expect(within.getByRole('region', { name: 'Propositions du projet' })).toHaveCount(0);
  await expect(steps).toContainText('après deux essais');
  await expect(review).toBeEnabled();
});

test('Why a line was not saved leaves once one writes again', { tag: '@flow' }, async ({ page }) => {
  const { rig, press, within } = await acts['A lesson that is put aside'].reach(page);
  const refused = rig.holdRequest('line', true);
  await press();
  await expect.poll(refused.waiting).toBe(true);
  refused.release('rejected');
  await expect(toldIn(within)).toHaveText('Pas enregistré : Fleet l’a refusé. Rien n’a changé.');
  await within.getByLabel('Consignes pour l’agent').press('End');
  await page.keyboard.type(' Toujours');
  await expect(toldIn(within)).toHaveCount(0);
});

test('A correction that leaves keeps its look, and takes no letter', { tag: '@flow' }, async ({ page }) => {
  const { rig, press, within } = await acts['A correction'].reach(page);
  const field = within.getByLabel('Ce qui doit changer');
  const look = () => field.evaluate((el) => [getComputedStyle(el).color, getComputedStyle(el).opacity, getComputedStyle(el).backgroundColor, el.getBoundingClientRect().top]);
  const before = await look();
  const held = rig.holdRequest('proof', true);
  await press();
  await expect.poll(held.waiting).toBe(true);
  await expect(within.locator('button[data-waiting=late]')).toBeVisible();
  expect(await look()).toEqual(before);
  await expect(within.getByText(/^Envoi à vérifier/)).toHaveCount(0);
  expect(await field.evaluate((el) => !!el.closest('[inert]'))).toBe(true);
  held.release('rejected');
  await expect(toldIn(within)).toHaveText(refusedFields);
  expect(await field.evaluate((el) => !!el.closest('[inert]'))).toBe(false);
});

test('The receipt of what left first takes nothing of what was written since', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, press, within } = await acts['A correction'].reach(page);
  await page.clock.pauseAt(Date.now() + 60_000);
  const field = within.getByLabel('Ce qui doit changer');
  const first = rig.holdRequest('proof', true);
  await press();
  await expect.poll(first.waiting).toBe(true);
  first.release('timeout');
  const looks = within.getByRole('button', { name: 'Consulter l’opération' });
  await expect.poll(async () => (await page.clock.runFor(500), looks.isVisible())).toBe(true);
  await looks.press('Enter');
  await expect(within.getByRole('button', { name: 'Revérifier cette demande' })).toBeVisible();
  await field.fill('Garde le filtre');
  const second = rig.holdRequest('proof', true);
  await press();
  await expect.poll(second.waiting).toBe(true);
  /** Fleet did what left first after all. */
  first.does();
  await page.clock.runFor(15_000);
  await within.getByRole('button', { name: check }).press('Enter');
  await expect(within.getByText('Correction enregistrée · en attente de réponse').filter({ visible: true }).first()).toBeVisible();
  await expect(field).toHaveValue('Garde le filtre');
  expect(await page.evaluate(() => Object.entries(localStorage).filter(([key]) => key.endsWith(':draft')).map(([, value]) => value).join())).toContain('Garde le filtre');
});

for (const [state, says] of [
  ['conflict', 'La section gérée a été modifiée. Fleet a conservé le texte de la PR.'],
  ['uncertain', `Fleet ne répond pas. ${unsure}`],
])
  test(`A receipt that is ${state} is not told as nothing received`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { rig, press, within } = await acts['A publication'].reach(page);
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest('proof', true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    await page.clock.runFor(15_000);
    const reads = rig.holdRequest('proof', true);
    await within.getByRole('button', { name: check }).press('Enter');
    await expect.poll(reads.waiting).toBe(true);
    reads.release({ version: 1, state, operation: null });
    await expect(toldIn(within)).toContainText(says);
    if (state === 'conflict') {
      const consult = within.getByRole('button', { name: 'Consulter l’opération' });
      const again = rig.holdRequest('proof', true);
      await consult.press('Enter');
      await expect.poll(again.waiting).toBe(true);
      await expect(toldIn(within)).toHaveCount(0);
      again.release({ version: 1, state, operation: null });
      await expect(toldIn(within)).toContainText(says);
      await expect(consult).toBeEnabled();
    }
  });

for (const what of ['A publication', 'A request of a review'])
  test(`${what} keeps waiting if the receipt cannot be read`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { by, reach } = acts[what];
    const { rig, press, within } = await reach(page);
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest(by, true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    await page.clock.runFor(15_000);
    const reads = rig.holdRequest(by, true);
    const checks = within.getByRole('button', { name: check });
    await checks.press('Enter');
    await expect.poll(reads.waiting).toBe(true);
    reads.release({ version: 1, state: 'unavailable', operation: null, request: null });
    await expect(toldIn(within)).toHaveText(`15 sFleet ne répond pas. ${unsure}`);
    await expect(checks).toBeEnabled();
    held.does();
    await checks.press('Enter');
    await expect(page.getByText(acts[what].done).filter({ visible: true }).first()).toBeVisible();
    expect(held.calls()).toBe(1);
  });

test('A refusal after the question was closed stays on its page when asked again', { tag: '@flow' }, async ({ page }) => {
  const { held } = await asked(page);
  await page.keyboard.press('Escape');
  await closed(page);
  held.release('rejected');
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await opens(page, 'Suspendre');
  await expect(reason(page)).toHaveValue('Demain');
  await expect(waited(page)).toBeHidden();
});

test('A question that is asked again does not repeat why it failed before', { tag: '@flow' }, async ({ page }) => {
  const { held } = await asked(page);
  held.release('rejected');
  await expect(waited(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await inside(page, 'Annuler').press('Enter');
  await closed(page);
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
  await opens(page, 'Suspendre');
  await expect(reason(page)).toHaveValue('Demain');
  await expect(waited(page)).toBeHidden();
});

/** What only reads, up to its button. */
const readings: Record<string, { reach: (page: Page) => Promise<{ rig: Rig; within: Locator }>; by: string; says: string; then: string | RegExp }> = {
  'Préparer la section Vérifications': { reach: checked, by: 'proof', says: 'Fleet prépare la section.', then: 'Section de la PR' },
  'Voir les captures': { reach: checked, by: 'proof-file', says: 'Fleet lit les captures.', then: 'Préparer le partage des captures' },
  'Préparer le partage des captures': {
    async reach(page) {
      const { press, ...ready } = await checked(page);
      await press('Voir les captures').click();
      await expect(press('Préparer le partage des captures')).toBeEnabled();
      return ready;
    },
    ...{ by: 'proof', says: 'Fleet prépare le partage.', then: 'Partager les captures' },
  },
  'Relire la demande': {
    async reach(page) {
      const { press, ...ready } = await checked(page);
      await press('Demander une review').click();
      await ready.within.getByLabel('Destinataire Slack').selectOption('dm:lea');
      await ready.within.getByLabel('Message de review').fill('Peux-tu vérifier les droits ?');
      return ready;
    },
    ...{ by: 'review', says: 'Fleet prépare la demande.', then: 'Message privé à Léa Martin' },
  },
};
for (const [name, { reach, by, says, then }] of Object.entries(readings))
  test(`What only reads says what it reads, and has no send to check: ${name}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install();
    const { rig, within } = await reach(page);
    const reads = within.getByRole('button', { name, exact: true });
    await expect(reads).toBeEnabled();
    await page.clock.pauseAt(Date.now() + 60_000);
    const held = rig.holdRequest(by);
    await reads.press('Enter');
    await expect.poll(held.waiting).toBe(true);
    await page.clock.runFor(2999);
    await expect(toldIn(within)).toHaveCount(0);
    await page.clock.runFor(12_001);
    await expect(toldIn(within)).toHaveText(`15 s${says}`);
    await expect(toldIn(within)).toHaveRole('status');
    await expect(within.getByRole('button', { name: check })).toHaveCount(0);
    held.pass();
    await expect(within.getByText(then).filter({ visible: true }).first()).toBeVisible();
    await expect(within.getByText(says)).toHaveCount(0);
  });

test('A result that opens says for how long it is read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const rig = await open(page, undefined, true, true);
  const held = rig.holdRequest('proof');
  await page.locator('[data-part=day]').getByRole('button', { name: /Affiner les droits/ }).click();
  await page.clock.pauseAt(Date.now() + 60_000);
  await page.getByRole('button', { name: 'Voir le résultat' }).press('Enter');
  await expect.poll(async () => (await page.clock.runFor(16), held.waiting()), { intervals: [10] }).toBe(true);
  const says = page.getByRole('dialog', { name: 'Résultat de la PR' }).getByRole('status').filter({ visible: true });
  await expect(says).toHaveText('Vérification en cours…');
  await page.clock.runFor(3000);
  await expect(says).toHaveText('3 sFleet relit le résultat.');
  held.pass();
  await expect(page.getByText('Exporter un contact sans permission')).toBeVisible();
});

for (const what of ['A request of a review', 'The end of a follow-up'])
  test(`${what} that is done says for how long what follows is read`, { tag: '@flow' }, async ({ page }) => {
    const { reach, by, done } = acts[what];
    await page.clock.install();
    const { rig, press } = await reach(page);
    await page.clock.pauseAt(Date.now() + 60_000);
    const says = page.getByRole('region', { name: 'Première demande de review', includeHidden: true }).getByRole('status', { includeHidden: true }).first();
    const held = rig.holdRequest(by, true);
    await press();
    await expect.poll(held.waiting).toBe(true);
    held.pass();
    const reads = rig.holdRequest(by, true);
    await expect.poll(reads.waiting).toBe(true);
    await expect(says).toHaveText('Vérification en cours…');
    await closed(page);
    await page.clock.runFor(3000);
    await expect(says).toHaveText(/^\d s ?Fleet relit les demandes\.$/);
    reads.pass();
    await expect(page.getByText(done).filter({ visible: true }).first()).toBeVisible();
    await expect(page.getByText('Fleet relit les demandes.')).toHaveCount(0);
  });

test('A request that Slack refuses gives its words back, and says to read it again', { tag: '@flow' }, async ({ page }) => {
  const { send, panel, peer } = await invitation(page);
  peer.sending.refused = true;
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(ask(page)).toHaveCount(0);
  await expect(panel.getByRole('status').first()).toHaveText('Envoi refusé par Slack. Relis la demande avant de réessayer.');
  await expect(panel.getByLabel('Message de review')).toHaveValue('Peux-tu vérifier les droits ?');
  await expect(panel.getByRole('button', { name: 'Relire la demande' })).toBeEnabled();
  expect(peer.sending.posts).toBe(1);
});

test('The older activity of a request says for how long it is read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { dialog, peer, holdRequest } = await result(page);
  const at = Date.now();
  peer.request('delivered', { activity: Array.from({ length: 12 }, (_, i) => ({ id: 12 - i, kind: 'reply', head: 'a'.repeat(40), at, outcome: 'verified' })) });
  peer.follow('scheduled');
  await dialog.getByText('Demander une review').click();
  await dialog.getByText('Activité du suivi').click();
  const lines = dialog.getByText(/^Réponse/);
  const shown = await lines.count();
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = holdRequest('review', true);
  await dialog.getByRole('button', { name: 'Activité plus ancienne' }).press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(3000);
  await expect(toldIn(dialog)).toHaveText('3 sFleet lit l’activité.');
  held.pass();
  await expect(dialog.getByRole('button', { name: 'Activité plus ancienne' })).toHaveCount(0);
  await expect(toldIn(dialog)).toHaveCount(0);
  expect(await lines.count()).toBeGreaterThan(shown);
});

test('What another act waits for stands still behind a question, then says its seconds at once', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { send, panel, dialog, holdRequest } = await invitation(page);
  await send.click();
  await confirm(page, 'Envoyer la demande');
  const stops = panel.getByRole('button', { name: 'Retirer le suivi' });
  await expect(stops).toBeEnabled();
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = holdRequest('proof');
  await dialog.getByRole('button', { name: 'Recharger le résultat' }).press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(2000);
  await stops.press('Enter');
  await page.clock.runFor(8000);
  await expect(inside(page, 'Confirmer le retrait')).toBeVisible();
  await expect(page.getByText('Fleet relit le résultat.')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await closed(page);
  await expect(toldIn(dialog)).toHaveText(/^10 s ?Fleet relit le résultat\.$/);
});

test('Back on its list, a verdict still says what it waits for, and its receipt can be read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, opener, choose } = await agreement(page);
  await choose('Approuver');
  const calls = journal(rig.chat);
  await page.clock.pauseAt(Date.now() + 60_000);
  const held = rig.holdRequest('proposal', true);
  await through(page, opener('Approuver…'), 'Approuver')();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(4000);
  await page.keyboard.press('Escape');
  await closed(page);
  const all = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await all.getByRole('button', { name: 'Retour à la liste' }).press('Enter');
  await expect(all.locator('[data-reference]')).toBeVisible();
  await expect(toldIn(all)).toHaveText(`4 s${verdict}`);
  await expect(all.getByRole('button', { name: 'Recharger la liste' })).toBeDisabled();
  await page.clock.runFor(11_000);
  await expect(toldIn(all)).toHaveText(`15 s${unsure}`);
  const checks = all.getByRole('button', { name: check });
  await expect(checks).toBeEnabled();
  held.does();
  await checks.press('Enter');
  await expect(all.getByText(acts['An agreement'].done)).toBeVisible();
  await expect(toldIn(all)).toHaveCount(0);
  expect(calls.filter(acts['An agreement'].sends)).toHaveLength(1);
});

test('A verdict that was given up says nothing over the next one', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { rig, opener, choose, within } = await agreement(page);
  await choose('Approuver');
  await page.clock.pauseAt(Date.now() + 60_000);
  const press = through(page, opener('Approuver…'), 'Approuver');
  const first = rig.holdRequest('proposal', true);
  await press();
  await expect.poll(first.waiting).toBe(true);
  rig.chat.queue.restart();
  const all = page.getByRole('dialog', { name: 'Toutes les demandes' });
  await page.clock.runFor(6_000);
  await expect(all.getByText(/la connexion a changé/)).toBeVisible();
  await closed(page);
  const reads = rig.holdRequest('attention');
  await all.getByRole('button', { name: 'Recharger la liste' }).press('Enter');
  await expect.poll(reads.waiting).toBe(true);
  await page.clock.runFor(15_000);
  await expect(all.getByRole('status')).toHaveText('15 sFleet lit la liste.');
  await expect(all.getByRole('button', { name: check })).toHaveCount(0);
  reads.pass();
  await all.locator('[data-reference]').press('Enter');
  await choose('Approuver');
  await expect(opener('Approuver…')).toBeEnabled();
  const second = rig.holdRequest('proposal', true);
  await press();
  await expect.poll(second.waiting).toBe(true);
  first.release('rejected');
  await page.clock.runFor(15_000);
  await expect(toldIn(within)).toHaveText(`15 s${unsure}`);
  await expect(inside(page, check)).toBeEnabled();
});

test('The end of a question of before says why it was refused, and has no receipt to read', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install();
  const { send, panel, peer, ...rig } = await invitation(page);
  await send.click();
  await confirm(page, 'Envoyer la demande');
  await expect(panel.getByRole('button', { name: 'Retirer le suivi' })).toBeEnabled();
  peer.follow('obsolete');
  await panel.getByRole('button', { name: 'Actualiser la demande' }).click();
  await panel.getByText('Examiner la question précédente').click();
  await page.clock.pauseAt(Date.now() + 60_000);
  const press = through(page, panel.getByRole('button', { name: 'Retirer cette question' }), 'Confirmer le retrait de la question');
  const refused = rig.holdRequest('review', true);
  await press();
  await expect.poll(refused.waiting).toBe(true);
  refused.release('rejected');
  await expect(waited(page)).toHaveText('Demande refusée. Vérifie les informations et actualise la demande.');
  const held = rig.holdRequest('review', true);
  await press();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(15_000);
  await expect(waited(page)).toHaveText(`15 s${short}`);
  await expect(inside(page, check)).toHaveCount(0);
  held.pass();
  await closed(page);
  await expect(panel.getByRole('status').first()).toContainText('Question retirée sans réponse.');
  expect(peer.sending.retireCalls).toBe(1);
});

const many = Array.from({ length: 65 }, (_, i) => i);
for (const [name, by, first, says, section] of [
  ['Toutes les demandes', 'attention', 'Lecture de la liste…', 'Fleet lit la liste.'],
  ['Accès par dépôt', 'access', 'Vérification des accès…', 'Fleet vérifie les accès.', 'Accès'],
  ['Agents bloqués', 'blockages', 'Relevé des agents…', 'Fleet relève l’état des agents.', 'Terminaux'],
] as const)
  test(`A list says for how long it has been read, and has no send to check: ${name}`, { tag: '@flow' }, async ({ page }) => {
    await page.clock.install({ time: now });
    const { holdRequest } = await open(page, undefined, true, true, {
      now,
      prepare({ queue, access, blockages }) {
        queue.enabled = access.enabled = blockages.enabled = true;
        queue.items = entries('question', 130, now, 'q');
        access.items = many.flatMap((i) => repositories(`p${i}`, false, false));
        blockages.sessions = many.flatMap((i) => sessions(`a${i}`, now - 3_600_000, 'blocked', 'blocked'));
      },
    });
    await stop(page);
    const list = section ? page.getByRole('region', { name: section, exact: true }) : page.getByRole('dialog', { name });
    const held = holdRequest(by);
    await find(page, name);
    await expect.poll(async () => (await page.clock.runFor(16), held.waiting()), { intervals: [10] }).toBe(true);
    await expect(list.getByRole('status').first()).toHaveText(first);
    await page.clock.runFor(3000);
    await expect(list.getByRole('status').first()).toHaveText(`3 s${says}`);
    await page.clock.runFor(12_000);
    await expect(list.getByRole('status').first()).toHaveText(`15 s${says}`);
    await expect(page.getByRole('button', { name: check })).toHaveCount(0);
    held.pass();
    await expect(list.locator('[data-reference]')).toHaveCount(100);

    /** It is said beside the act that reads on, once there are lines to read. */
    const next = list.getByRole('button', { name: 'Afficher la suite' });
    await next.focus();
    const place = await next.boundingBox();
    const slow = holdRequest(by);
    await next.press('Enter');
    await expect.poll(slow.waiting).toBe(true);
    await page.clock.runFor(2999);
    await expect(toldIn(list)).toHaveCount(0);
    await page.clock.runFor(12_001);
    await expect(toldIn(list)).toHaveText(`15 s${says}`);
    await expect(page.getByRole('button', { name: check })).toHaveCount(0);
    expect(await list.locator('button[data-waiting]').boundingBox()).toEqual(place);
    slow.pass();
    await expect(list.locator('[data-reference]')).toHaveCount(130);
    await expect(toldIn(list)).toHaveCount(0);
  });

/** What the Chief follows, with the button that ends it. */
async function followed(page: Page) {
  await page.clock.install({ time: now });
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: ({ watches }) =>
      void watches.push({
        ...{ conversation: 'thread:t1', thread: 't1', label: 'Navigation', deadline: null, source: null, action: null },
        ...{ checked: now - 6000, success: now - 6000, state: 'active', alert: null },
      }),
  });
  const panel = page.locator('[data-part=tracking]');
  await panel.locator(':scope > summary').click();
  await stop(page);
  return { rig, panel, press: through(page, panel.getByRole('button', { name: 'Arrêter le suivi' }), 'Arrêter le suivi') };
}

for (const [where, by, refusal, words, reach] of [
  ['in the conversation', 'watch', 'rejected', 'Arrêt du suivi refusé. Relis le suivi avant de réessayer.', followed],
  ['in a request of a review', 'review', keyless.not, keyless.failed, async (page: Page) => (await page.clock.install(), acts['A request of a review'].reach(page))],
] as const)
  test(`What a question says is not said behind it before it closes, ${where}`, { tag: '@flow' }, async ({ page }) => {
    const { rig, press } = await reach(page);
    const refused = rig.holdRequest(by, true);
    await press();
    await expect.poll(refused.waiting).toBe(true);
    refused.release(refusal);
    await expect(waited(page)).toHaveText(words);
    await expect(page.getByText(words)).toHaveCount(1);
    await page.keyboard.press('Escape');
    await closed(page);
    await expect(page.getByText(words)).toBeVisible();
    if (by === 'review') await expect(page.getByText(words)).toHaveAttribute('data-tone', 'destructive');
  });

test('What the Chief follows says in its question how long its end takes, and why it was refused', { tag: '@flow' }, async ({ page }) => {
  const { rig, panel, press } = await followed(page);
  const calls = journal(rig.chat);
  const refused = rig.holdRequest('watch');
  await press();
  await expect.poll(refused.waiting).toBe(true);
  refused.release('rejected');
  await expect(waited(page)).toHaveText('Arrêt du suivi refusé. Relis le suivi avant de réessayer.');
  await expect(waited(page)).toHaveRole('alert');

  const held = rig.holdRequest('watch');
  await press();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(3000);
  await expect(waited(page)).toHaveText(`3 s${short}`);
  await page.clock.runFor(12_000);
  await expect(waited(page)).toHaveText(`15 s${short}`);
  await expect(inside(page, 'Fermer')).toBeVisible();
  await expect(inside(page, check)).toHaveCount(0);
  held.pass();
  await closed(page);
  await expect(panel.getByRole('button', { name: 'Arrêter le suivi' })).toHaveCount(0);
  expect(calls.filter((call) => call.watch)).toHaveLength(1);
});

test('A message of the queue says what it waits for once it leaves, and is never sent twice', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  const { chat, refresh, holdRequest } = await open(page, undefined, true, true, { now });
  seedMessages(chat, 1);
  const [before] = chat.turns;
  Object.assign(before, { state: 'pending', reply: null, finished: null });
  await refresh();
  await expect(page.getByRole('button', { name: 'Mettre en file' })).toBeVisible();
  const box = page.getByRole('textbox', { name: 'Message au Chief' });
  await box.fill('Et ensuite ?');
  await box.press('Enter');
  const queued = page.getByRole('region', { name: 'Messages en file' });
  await expect(queued.getByRole('status')).toHaveText('Un message partira ensuite.');
  const calls = journal(chat);
  await stop(page);
  const held = holdRequest('message');
  Object.assign(before, { state: 'answered', reply: 'Terminé', finished: now });
  await expect.poll(async () => (await page.clock.runFor(100), held.waiting()), { intervals: [10] }).toBe(true);
  await page.clock.runFor(3000);
  await expect(queued.getByRole('status')).toHaveText('3 sFleet n’a pas encore répondu. Tu peux aller ailleurs.');
  await page.clock.runFor(12_000);
  await expect(queued.getByRole('status')).toContainText(`15 s${unsure}`);
  const checks = queued.getByRole('button', { name: check });
  await checks.press('Enter');
  await expect(queued.getByRole('status')).toContainText('Fleet n’a encore rien reçu. L’envoi continue');
  held.does();
  await checks.press('Enter');
  await expect(queued).toHaveCount(0);
  expect(chat.turns.at(-1)!.message).toBe('Et ensuite ?');
  expect(calls.filter((call) => call.message)).toHaveLength(1);
});

for (const [how, viewport, stands] of [
  ['upright', small.viewport, 'over'],
  ['on its side', { width: 844, height: 390 }, 'over'],
  ['with its keyboard open', { width: 844, height: 300 }, 'before'],
] as const)
  test.describe(`a phone ${how}`, () => {
    test.use({ ...small, viewport });
    test(`A question says ${stands} its buttons what it waits for, and they stay under the thumb`, { tag: '@flow' }, async ({ page }) => {
      const { chat, held, holdRequest } = await asked(page);
      const acts = async () => {
        const [leaves, does] = await Promise.all([0, 1].map((n) => ask(page).locator('button').nth(n).boundingBox()));
        return { y: [leaves!.y, does!.y], height: [leaves!.height, does!.height], end: does!.x + does!.width };
      };
      const before = await acts();
      const still = async () => {
        const row = (await waited(page).boundingBox())!;
        const [first] = await ask(page).locator('button').all();
        if (stands === 'over') expect(row.y + row.height).toBeLessThanOrEqual(before.y[0]);
        else expect(row.x + row.width).toBeLessThanOrEqual((await first.boundingBox())!.x);
        expect((await ask(page).boundingBox())!.y).toBeGreaterThanOrEqual(0);
        expect(await acts()).toEqual(before);
      };
      await page.clock.runFor(3000);
      await expect(waited(page)).toHaveText(`3 s${short}`);
      await still();
      await page.clock.runFor(12_000);
      await expect(inside(page, check)).toBeVisible();
      await still();
      held.release('rejected');
      await expect(waited(page)).toHaveText('Pas parti : Fleet l’a refusé. Ta raison est gardée.');
      await still();
      const last = holdRequest('order');
      await page.clock.runFor(300);
      await inside(page, 'Suspendre').tap();
      await expect.poll(last.waiting).toBe(true);
      await page.clock.runFor(300);
      await inside(page, 'Fermer').tap();
      await closed(page);
      last.pass();
      await expect(button(page, 'Reprendre')).toBeEnabled();
      expect(chat.factory.acted).toHaveLength(1);
    });
  });

test.describe('a phone', () => {
  test.use(small);
  for (const [what, reach] of [
    [
      'an order',
      async (page) => {
        const rig = await onSheet(page);
        await stop(page);
        const press = async () => (await asks(page, 'Suspendre', 'Demain')).tap();
        return { ...{ rig, by: 'order', stands: behind(page), place: behind(page).locator('button', { hasText: 'Relancer la relecture' }), press }, refused: 'Pas parti : Fleet l’a refusé. Ta raison est gardée.', says: `${short} Tu peux aller ailleurs.` };
      },
    ],
    [
      'an agreement',
      async (page) => {
        await page.clock.install();
        const { rig, opener, choose } = await agreement(page, 'Une ligne\n'.repeat(80));
        await choose('Approuver');
        await page.clock.pauseAt(Date.now() + 60_000);
        const stands = page.getByRole('dialog', { name: 'Toutes les demandes', includeHidden: true });
        const press = async () => (await opener('Approuver…').tap(), await page.clock.runFor(300), inside(page, 'Approuver').tap());
        return { ...{ rig, by: 'proposal', stands, place: stands.locator('button', { hasText: /^(Approuver…|Envoi…)$/ }), press }, refused: String(acts['An agreement'].failed), says: verdict };
      },
    ],
  ] as [string, (page: Page) => Promise<{ rig: Rig; by: string; stands: Locator; place: Locator; press: () => Promise<unknown>; refused: string; says: string }>][])
    test(`What stands behind a question stays as it was, then says what the question said, and its button has not moved: ${what}`, { tag: '@flow' }, async ({ page }) => {
      const { rig, by, stands, place, press, refused, says } = await reach(page);
      const first = rig.holdRequest(by, true);
      await press();
      await expect.poll(first.waiting).toBe(true);
      const at = await place.boundingBox();
      const tells = async (words: string) => {
        await expect(stands.locator('[data-part=waiting-line]').last()).toHaveText(words);
        expect(await place.boundingBox(), words).toEqual(at);
      };
      await page.clock.runFor(4000);
      await expect(waited(page)).toHaveText(`4 s${short}`);
      await tells('');
      first.release('rejected');
      await expect(waited(page)).toHaveText(refused);
      await tells('');
      await inside(page, 'Annuler').tap();
      await tells(refused);
      await closed(page);
      const last = rig.holdRequest(by, true);
      await press();
      await expect.poll(last.waiting).toBe(true);
      await tells(refused);
      await page.clock.runFor(4000);
      await expect(waited(page)).toHaveText(`4 s${short}`);
      await tells(refused);
      await inside(page, 'Fermer').tap();
      await tells(`4 s${says}`);
      await closed(page);
      await tells(`4 s${says}`);
    });
});

test('A question that leaves says the same until it has gone', { tag: '@flow' }, async ({ page }) => {
  const { held } = await asked(page);
  await page.clock.runFor(4000);
  await expect(waited(page)).toBeVisible();
  const words = await ask(page).evaluateHandle((question) => {
    const others: (string | null)[] = [];
    const text = question.textContent;
    new MutationObserver(() => question.textContent !== text && others.push(question.textContent)).observe(question, { subtree: true, childList: true, characterData: true });
    return others;
  });
  held.pass();
  await closed(page);
  expect(await words.jsonValue()).toEqual([]);
});
