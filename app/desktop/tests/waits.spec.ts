import { expect, test, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import { beside, cause, day, morning, name, now as today, place } from './beside';
import { order } from './factory';
import { find, open, request } from './rig';
import type { FullOrder, Improvement, Study } from '../src/factory';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
const stopped = () => order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why, acts: ['suspend'] });
const view = (page: Page) => page.getByRole('region', { name: 'Usine', exact: true });
const form = (page: Page) => view(page).getByRole('form', { name: 'Nouveau travail' });
const button = (page: Page, name: string) => view(page).getByRole('button', { name, exact: true });
const line = (page: Page) => view(page).locator('[data-part=waiting-line]');
const check = 'Vérifier l’envoi';
const unsure = 'Fleet l’a peut-être reçu. Le vérifier ne l’envoie pas une deuxième fois.';

async function factory(page: Page, orders: FullOrder[] = [stopped()], study?: Study) {
  await page.clock.install({ time: now });
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: ({ factory }) => void Object.assign(factory, { enabled: true, acts: true, orders, study }),
  });
  await page.getByRole('navigation', { name: 'Espaces' }).getByRole('button', { name: /^Usine/ }).click();
  return rig;
}
/** From here on, a test moves the clock of the window by hand. */
const stop = (page: Page) => page.clock.pauseAt(now + 60_000);
/** The reply is lost, and a second later, in the time of the window, Fleet is asked what it has: `asked` counts it. */
async function lose(page: Page, held: { release: (how: string) => void }, asked: () => number, how = 'offline') {
  const before = asked();
  held.release(how);
  await expect.poll(async () => (await page.clock.runFor(1000), asked())).toBeGreaterThan(before);
}

const start = { act: 'start', project: 'web', slug: 'reparer-la-redirection', task: 'Réparer la redirection' } as const;
const opened = (page: Page) => view(page).getByRole('heading', { level: 2, name: 'Son agent démarre.' });
/** A request that is ready to leave, and whose reply the test holds. */
async function typed(page: Page) {
  const rig = await factory(page, []);
  await button(page, 'Nouveau travail').click();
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
  await button(page, 'Nouveau travail').click();
  await expect(form(page).getByLabel('Demande')).toHaveValue('');
});

test('What does not lead to a page says it after 300 ms', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, chat } = await factory(page);
  await expect(button(page, 'Suspendre…')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Suspendre…').press('Enter');
  await page.clock.runFor(100);
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Demain');
  await ask.getByRole('button', { name: 'Suspendre' }).press('Enter');
  await expect.poll(held.calls).toBe(1);
  await page.clock.runFor(299);
  await expect(button(page, 'Suspendre…')).toHaveAttribute('data-waiting', '');
  await page.clock.runFor(2);
  await expect(button(page, 'Suspension…')).toBeVisible();
  await page.clock.runFor(2700);
  await expect(line(page)).toHaveText(/^3 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs\.$/);
  await page.clock.runFor(12_000);
  await button(page, check).press('Enter');
  await expect(line(page)).toContainText('Fleet n’a encore rien reçu');
  await expect(ask).toHaveCount(0);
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
  const { holdRequest } = await factory(page, [{ ...stopped(), movedAt: at, facts: [{ kind: 'retry', by: 'owner', at }] }]);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer').click();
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
    const { chat, holdRequest } = await factory(page);
    await expect(button(page, 'Relancer')).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    await button(page, 'Relancer').click();
    await page.clock.runFor(15_000);
    const early = holdRequest('orders');
    await button(page, check).press('Enter');
    await expect.poll(early.calls).toBe(1);
    const before = chat.handle({ orders: { order: 'export' } });
    holdRequest('orders').release();
    if (says) held.release('rejected');
    else held.pass();
    await expect(button(page, 'Abandonner…')).toBeEnabled();
    await expect(line(page)).toHaveText(says);
    await page.clock.runFor(3000);
    await expect(line(page)).toHaveText(says);
    early.release(before);
    await page.clock.runFor(1000);
    await expect(button(page, 'Abandonner…')).toBeEnabled();
    await expect(line(page)).toHaveText(says);
    expect(held.calls()).toBe(1);
  });

for (const [what, name, act, then] of [
  ['a restart', 'Relancer', { act: 'retry', id: 'export' }, 'Suspendre…'],
  ['a suspension', 'Suspendre…', { act: 'suspend', id: 'export', reason: 'Demain' }, 'Reprendre'],
] as const)
  test(`An act keeps its place until its receipt is read, whatever its order offers since: ${what}`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await factory(page);
    await expect(button(page, name)).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    await button(page, name).press('Enter');
    if (act.act === 'suspend') {
      const ask = page.getByRole('alertdialog');
      await ask.getByLabel('Pourquoi').fill(act.reason);
      await ask.getByRole('button', { name: 'Suspendre' }).press('Enter');
    }
    await expect.poll(held.calls).toBe(1);
    chat.factory.act(act);
    await page.clock.runFor(21_000);
    await expect(view(page).locator('[data-order]')).not.toContainText('Relecture en panne');
    const place = await button(page, check).boundingBox();
    chat.factory.failure = 'offline';
    await lose(page, held, () => chat.factory.calls.length);
    await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
    expect(await button(page, check).boundingBox()).toEqual(place);
    await expect(button(page, 'Abandonner…')).toBeDisabled();
    chat.factory.failure = undefined;
    await button(page, check).press('Enter');
    await expect(button(page, then)).toBeEnabled();
    await expect(button(page, check)).toHaveCount(0);
    await expect(line(page)).toBeHidden();
    expect(held.calls()).toBe(1);
  });

test('An act that is done takes no second press before the list is read again', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer').click();
  await expect.poll(held.calls).toBe(1);
  /** Its order moves meanwhile, for a reason of its own. */
  await expect(view(page).locator('[data-order]')).toContainText('20 min');
  chat.factory.orders = chat.factory.orders.map((one) => ({ ...one, movedAt: now + 1000 }));
  await page.clock.runFor(21_000);
  await expect(view(page).locator('[data-order]')).not.toContainText('20 min');
  const done = chat.factory.act({ act: 'retry', id: 'export' });
  /** The list, the order and what else is read again once it is done: none of them comes. */
  chat.factory.failure = 'timeout';
  const read = chat.factory.calls.length;
  held.release(done);
  await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(read);
  await page.clock.runFor(5000);
  await button(page, 'Relance…').press('Enter');
  await expect(button(page, 'Abandonner…')).toBeDisabled();
  await expect(line(page)).toBeHidden();
  chat.factory.failure = undefined;
  await page.clock.runFor(16_000);
  await expect(button(page, 'Abandonner…')).toBeEnabled();
  await expect(button(page, 'Relance…')).toHaveCount(0);
  expect(chat.factory.acted).toHaveLength(1);
});

test('The order that one acts on stays on the page, however the list ranks it since', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [stopped(), order('menu', 'reviewing', now + 60_000, { title: 'Ouvrir le menu', who: 'owner', hold: why, action: why })]);
  const [first, chosen] = [view(page).locator('[data-order]').first(), view(page).locator('[data-chosen]')];
  /** Back from another view, the page shows the first of its list, and nobody chose it. */
  const views = view(page).getByRole('navigation', { name: 'Vues de l’usine' });
  for (const name of [/^Lignes/, /^En cours/]) await views.getByRole('button', { name }).click();
  await expect(chosen).toContainText('Exporter');
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer').click();
  await expect.poll(held.calls).toBe(1);
  chat.factory.act({ act: 'retry', id: 'export' });
  await page.clock.runFor(21_000);
  await expect(first).toContainText('Ouvrir le menu');
  await expect(chosen).toContainText('Exporter');
  await expect(button(page, check)).toBeFocused();
  held.release({ version: 1, order: 'export', refused: null });
  await expect(button(page, 'Suspendre…')).toBeEnabled();
  await expect(chosen).toContainText('Exporter');
});

test('An order that one leaves and comes back to still waits for what it was asked', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page, [stopped(), order('menu', 'building', now, { title: 'Ouvrir le menu' })]);
  const goTo = (title: string) => view(page).locator('[data-order]').filter({ hasText: title }).click();
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer').click();
  await expect(button(page, 'Relance…')).toBeVisible();
  await goTo('Ouvrir le menu');
  await expect(button(page, 'Relance…')).toHaveCount(0);
  await expect(button(page, 'Abandonner…')).toBeEnabled();
  await page.clock.runFor(4000);
  await expect(line(page)).toBeHidden();
  await goTo('Exporter');
  await expect(line(page)).toHaveText(/^4 s ?Fleet relance cet ordre\. Tu peux aller ailleurs\.$/);
  await expect(button(page, 'Relance…')).toBeVisible();
  await expect(button(page, 'Abandonner…')).toBeDisabled();
  await button(page, 'Relance…').click({ force: true });
  expect(held.calls()).toBe(1);

  await goTo('Ouvrir le menu');
  held.release('rejected');
  await expect(button(page, 'Abandonner…')).toBeEnabled();
  await goTo('Exporter');
  await expect(line(page)).toHaveText('Pas parti : Fleet l’a refusé. Rien n’a changé.');
  await goTo('Ouvrir le menu');
  await goTo('Exporter');
  await expect(button(page, 'Relancer')).toBeEnabled();
  await expect(line(page), 'a failure is told once').toBeHidden();
  expect(chat.factory.acted).toEqual([]);
});

test('An act that takes the place of another one by itself lets a press fall for a moment', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Relancer').click();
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
  await expect(button(page, 'Relancer')).toBeEnabled();
  await button(page, 'Relancer').click();
  await page.clock.runFor(299);
  await button(page, 'Relancer').click();
  expect(chat.factory.acted, 'a press meant for the receipt sends nothing').toEqual([]);
  await button(page, 'Relancer').press('Enter');
  await expect.poll(() => chat.factory.acted.length, 'the keyboard is not concerned').toBe(1);
});

test('So does the one that comes once another is over', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page);
  await expect(button(page, 'Suspendre…')).toBeVisible();
  await stop(page);
  const held = holdRequest('order');
  await button(page, 'Suspendre…').press('Enter');
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Demain');
  await ask.getByRole('button', { name: 'Suspendre' }).press('Enter');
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
  const { chat } = await factory(page);
  await button(page, 'Abandonner…').click();
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Plus utile');
  await stop(page);
  chat.factory.orders = chat.factory.orders.map((one) => ({ ...one, acts: ['resume'] }));
  const read = chat.factory.calls.length;
  await expect.poll(async () => (await page.clock.runFor(250), chat.factory.calls.length), { intervals: [10] }).toBeGreaterThan(read);
  await expect(page.getByRole('button', { name: 'Reprendre', includeHidden: true })).toHaveCount(1);
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await expect.poll(() => chat.factory.acted).toEqual([{ act: 'abandon', id: 'export', reason: 'Plus utile' }]);
});

/** The browser has an image to show first: from here on, nothing that the window leaves to a task of its own is drawn. */
const behind = (page: Page) => page.evaluate(() => void (MessagePort.prototype.postMessage = () => {}));
for (const [how, says, lost] of [
  ['is refused', 'Cet ordre est déjà terminé.', false],
  ['did not leave', 'Pas parti : hors connexion. Ta raison est gardée.', true],
] as const)
  test(`An act that ${how} frees its button in the update that says so: the next press counts`, { tag: '@flow' }, async ({ page }) => {
    const { chat, holdRequest } = await factory(page);
    const again = button(page, 'Suspendre…');
    const ask = page.getByRole('alertdialog');
    await again.click();
    await ask.getByLabel('Pourquoi').fill('Après la livraison.');
    await stop(page);
    const held = holdRequest('order');
    await ask.getByRole('button', { name: 'Suspendre' }).click();
    await expect.poll(held.waiting).toBe(true);
    if (lost) {
      chat.factory.failure = 'offline';
      await lose(page, held, () => chat.factory.calls.length);
      await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
      chat.factory.failure = undefined;
    }
    await behind(page);
    if (lost) await button(page, check).press('Enter');
    else held.release({ version: 1, order: null, refused: 'order suspend refused: order export is closed' });
    await expect(line(page)).toHaveText(says);
    await again.press('Enter');
    await expect(ask).toHaveAttribute('data-open');
    await expect(ask.getByLabel('Pourquoi')).toHaveValue('Après la livraison.');
  });

test('A check ends with what it was about', { tag: '@flow' }, async ({ page }) => {
  const { chat, holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const first = holdRequest('order');
  await button(page, 'Relancer').press('Enter');
  await page.clock.runFor(15_000);
  const slow = holdRequest('orders');
  await button(page, check).press('Enter');
  await expect.poll(slow.calls).toBe(1);
  first.release('rejected');
  await expect(button(page, 'Relancer')).toBeEnabled();
  holdRequest('orders').release();
  chat.factory.failure = 'offline';
  const second = holdRequest('order');
  await button(page, 'Relancer').press('Enter');
  await expect.poll(second.calls).toBe(1);
  await lose(page, second, () => chat.factory.calls.length);
  await expect(line(page)).toHaveText(`Hors connexion. ${unsure}`);
  await page.clock.runFor(1000);
  const asked = chat.factory.calls.length;
  await button(page, check).press('Enter');
  await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(asked);
});

test('A clock that comes late counts no second too many', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  holdRequest('order');
  await button(page, 'Relancer').press('Enter');
  await page.clock.runFor(4000);
  await expect(line(page)).toHaveText(/^4 s/);
  await page.clock.fastForward(1600);
  await expect(line(page)).toHaveText(/^5 s/);
  await page.clock.runFor(400);
  await expect(line(page)).toHaveText(/^6 s/);
});

test('Each second changes the line alone', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  holdRequest('order');
  await button(page, 'Relancer').press('Enter');
  await page.clock.runFor(3000);
  await expect(line(page)).toHaveText(/^3 s/);
  await view(page).evaluate((factory) => {
    const seen = window as Window & { changed?: string[] };
    seen.changed = [];
    new MutationObserver((all) => {
      for (const { target } of all) {
        const el = target instanceof Element ? target : target.parentElement!;
        seen.changed!.push(el.closest('[data-part=waiting-line]') ? 'line' : el.outerHTML.slice(0, 120));
      }
    }).observe(factory, { subtree: true, childList: true, characterData: true, attributes: true });
  });
  await page.clock.runFor(4000);
  await expect(line(page)).toHaveText(/^7 s/);
  const changed = await page.evaluate(() => (window as Window & { changed?: string[] }).changed!);
  expect(changed.length).toBeGreaterThan(3);
  expect(new Set(changed)).toEqual(new Set(['line']));
});

test('On a desk the line comes without moving the act that waits, nor any other', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await factory(page);
  await expect(button(page, 'Relancer')).toBeVisible();
  await stop(page);
  const row = view(page).getByRole('button', { name: /^(En parler à Fleet|Relanc.*|Suspendre…|Abandonner…)$/ });
  const places = async () => Promise.all((await row.all()).map((one) => one.boundingBox()));
  const before = await places();
  expect(before).toHaveLength(4);
  holdRequest('order');
  await button(page, 'Relancer').click();
  await page.clock.runFor(4000);
  await expect(line(page)).toBeVisible();
  expect(await places()).toEqual(before);
  const [act, said] = [before[1]!, (await line(page).boundingBox())!];
  expect(said.x).toBe(act.x);
  expect(said.y).toBeGreaterThanOrEqual(act.y + act.height);

  await button(page, 'Nouveau travail').click();
  await form(page).getByLabel('Demande').fill(start.task);
  await page.clock.runFor(1000);
  await expect(form(page)).toContainText('Fichiers et dossiers réservés');
  const sends = form(page).locator('[type=submit]');
  const place = (await sends.boundingBox())!;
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
  await view(page).getByRole('button', { name: /^Améliorer/ }).click();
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
    await view(page).getByRole('button', { name: /^Améliorer/ }).click();
    const next = view(page).getByRole('listitem').filter({ hasText: 'Raccourcir' }).getByRole('button', { name: 'Lancer sur web' });
    await expect(next).toBeVisible();
    await stop(page);
    const held = holdRequest('order');
    const place = async (name: string) => (({ x, y }) => ({ x, y }))((await button(page, name).first().boundingBox())!);
    const before = await place(name);
    await button(page, name).first().press('Enter');
    await expect.poll(held.calls).toBe(1);
    chat.factory.act(act);
    const read = chat.factory.calls.length;
    await page.clock.runFor(21_000);
    await expect.poll(() => chat.factory.calls.length).toBeGreaterThan(read);
    if (act.act === 'improve') await expect(view(page).getByRole('button', { name: /^Améliorer/ })).not.toContainText('2');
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

type Day = Awaited<ReturnType<typeof day>>;
/** What this window keeps of what has left, until its receipt. */
const pending = (page: Page, of = '') =>
  page.evaluate((of) => Object.entries(localStorage).find(([key]) => key.includes(of) && key.endsWith(':pending'))![1], of);
const words = 'Quel test échoue ?';
/** Where a message is written, where it shows, how it leaves, and how Fleet has it when its reply is lost. */
const talks = {
  'the Chief': {
    field: 'Message à Fleet',
    shown: (page: Page) => page.locator('[data-part=message]').last(),
    sends: 'message',
    arrives: async (page: Page, { chat }: Day) => void chat.handle({ message: JSON.parse(await pending(page)) }),
  },
  'an agent': {
    field: 'Message direct à Nora',
    shown: (page: Page) => beside(page).getByRole('region', { name: 'Conversation de l’agent' }).getByRole('article').last(),
    sends: 'agent-message',
    arrives: async (page: Page, { chat }: Day) =>
      void chat.direct.push({
        ...{ mission: 'parent', thread: 't2', generation: createHash('sha256').update('t2').digest('hex'), seq: 1 },
        ...{ operation: (await pending(page)).replace('retry:', ''), message: words, sent: today, received: null, answered: null, reply: null },
      }),
  },
} as const;
for (const [who, { field, shown, sends, arrives }] of Object.entries(talks))
  test(`A message to ${who} says under itself what it waits for, and is never sent twice`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 944 });
    await page.clock.install({ time: today });
    const rig = await day(page, morning());
    if (who === 'an agent') {
      await find(page, 'Nora');
      await expect(name(page)).toBeFocused();
      await page.keyboard.press('Enter');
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

test('An answer says what it waits for in the place of what comes next, and is never sent twice', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: today });
  const rig = await day(page, { ...morning(), asks: [cause, place] });
  const acts = request(page).locator('[data-part=request-acts]');
  await request(page).getByRole('radio', { name: /^Retirer le test/ }).click();
  await expect(acts).toContainText('Ensuite');
  await page.clock.pauseAt(today + 60_000);
  const held = rig.holdRequest('answer');
  const sends = acts.getByRole('button', { name: 'Envoyer la réponse' });
  const before = await sends.boundingBox();
  await sends.click();
  await expect.poll(held.waiting).toBe(true);
  await page.clock.runFor(2999);
  await expect(acts).toContainText('Ensuite');
  await page.clock.runFor(1);
  await expect(acts.getByRole('status')).toHaveText(/^3 s ?Fleet n’a pas encore répondu\. Tu peux aller ailleurs, elle est en route\.$/);
  await expect(acts).not.toContainText('Ensuite');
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
  await expect(page.getByText('C’est transmis à l’agent.')).toBeVisible();
  held.release('timeout');
  await page.clock.runFor(1000);
  await expect(page.getByText('Réception à vérifier')).toHaveCount(0);
  expect(held.calls()).toBe(1);
  expect(rig.calls.filter((call) => call.answer)).toEqual([]);
});
