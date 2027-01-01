import { expect, test, type Locator, type Page } from '@playwright/test';
import { order } from './factory';
import { small } from './phone';
import { entries } from './queue';
import { find, open, poll, stopped, projectPage, toProject } from './rig';
import { act, look, other, sheet, up } from './sheet';
import type { FullOrder, Improvement, Study } from '../src/factory';

test.use({ timezoneId: 'Europe/Paris' });

const now = Date.parse('2026-12-15T10:00:00Z');
const why = 'the logic review failed 2 times: no login. Mend it, then `fleet order retry export`';
const view = (page: Page) => page.locator('[data-part=day], [data-part=project], [data-part=new-work-page]');
/** The button whose own press is on its way. */
const waits = (page: Page) => page.locator('button[data-waiting]');
/** The mark on a button. What goes on has its own, beside its words, as a step of an order does. */
const turning = (page: Page) => page.locator('button:not([data-to]) [data-part=turning]');

async function factory(page: Page, orders: FullOrder[] = [order('export', 'reviewing', now, { title: 'Exporter', who: 'owner', hold: why, action: why })], study?: Study) {
  const rig = await open(page, undefined, true, true, {
    now,
    prepare: (chat) => {
      Object.assign(chat.factory, { enabled: true, acts: true, orders, study });
    },
  });
  return rig;
}

const found: Improvement = {
  id: 'i1-1', target: 'web', title: 'Dire comment lancer les tests', cause: 'Chaque agent cherche la commande.', request: 'Écris la commande dans le README.',
  proof: 'Le prochain ordre la lance du premier coup.', evidence: [], state: 'open', work: null,
};
/** The page of the study, whose acts lead nowhere: one starts it, one puts aside what it proposes. */
async function studied(page: Page) {
  const rig = await factory(page, [], { every: 10, unread: 3, last: null, improvements: [found] });
  await toProject(page);
  return rig;
}

test('What goes on turns beside its words, as long as Fleet can say so', { tag: '@flow' }, async ({ page }) => {
  await page.clock.install({ time: now });
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const { state } = await factory(page, [order('asks', 'reviewing', now, { who: 'owner', hold: why, action: why }), order('starts', 'admitted', now, { who: 'fleet', action: 'starts its agent' })]);
  const turns = async (mark: Locator) => {
    await expect(mark).toHaveCSS('animation-name', 'turn');
    await expect(mark).toHaveCSS('animation-duration', '3s');
  };
  await toProject(page);
  await expect(projectPage(page).locator('[data-work=starts] [data-part=ring]')).toHaveAttribute('data-tone', 'running');
  await expect(projectPage(page).locator('[data-work=asks] [data-part=ring]')).toHaveAttribute('data-tone', 'destructive');
  await look(page, 'Ordre asks');
  await expect(sheet(page)).toContainText('La relecture n’a pas pu se faire, deux fois');
  await expect(sheet(page).locator('[data-part=turning]')).toHaveCount(0);
  await up(page);
  await look(page, 'Ordre starts');
  await expect(act(page)).toContainText('Son agent démarre.');
  const own = sheet(page).getByRole('complementary').locator('[data-part=turning]');
  await turns(own);
  state.offline = true;
  await page.clock.runFor(61_000);
  await expect(sheet(page)).toContainText('Hors connexion');
  for (const mark of await sheet(page).locator('[data-part=turning]').all()) await expect(mark).toHaveCSS('animation-name', 'none');
  await up(page);
  await expect(projectPage(page).locator('[data-work=starts] [data-part=ring]')).toHaveAttribute('data-tone', 'resting');
});

/** Presses with the keyboard, then reads the page two frames later: long before an answer is late. */
const pressed = (page: Page, name: string, other: string) =>
  page.evaluate(
    async ([name, other]) => {
      const named = (text: string) => [...document.querySelectorAll('button')].find((one) => one.textContent === text)!;
      const [asked, beside] = [named(name), named(other)];
      const look = (one: Element) => {
        const { color, backgroundColor, borderColor, opacity } = getComputedStyle(one);
        return [color, backgroundColor, borderColor, opacity].join();
      };
      const before = [asked, beside].map(look);
      asked.focus();
      asked.click();
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      return {
        says: asked.textContent, waits: 'waiting' in asked.dataset, same: [asked, beside].map((one, i) => look(one) === before[i]),
        held: [asked, beside].map((one) => getComputedStyle(one).backgroundImage !== 'none'),
        off: beside.disabled, turns: !!document.querySelector('[data-part=turning]'),
      };
    },
    [name, other],
  );

test('A press shows on its own button once its answer is late, and moves nothing', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, chat } = await studied(page);
  const other = view(page).getByRole('button', { name: 'Lancer sur web' });
  const places = async () => [await view(page).getByRole('button', { name: 'Analyser maintenant' }).or(waits(page)).boundingBox(), await other.boundingBox()];
  await view(page).getByRole('button', { name: 'Analyser maintenant' }).scrollIntoViewIfNeeded();
  const before = await places();
  const ink = await other.evaluate((el) => getComputedStyle(el).color);
  const ground = await view(page).getByRole('button', { name: 'Analyser maintenant' }).evaluate((el) => getComputedStyle(el).backgroundColor);
  const held = holdRequest('order');
  // At once it takes no other press, and nothing blinks. It stays pressed until its mark says more.
  expect(await pressed(page, 'Analyser maintenant', 'Lancer sur web')).toEqual({ says: 'Analyser maintenant', waits: true, same: [true, true], held: [true, false], off: true, turns: false });
  await expect(turning(page)).toBeVisible();
  await expect(waits(page)).toHaveCSS('background-image', 'none');
  await expect(waits(page)).toHaveAccessibleName('Lancement…');
  await expect(waits(page)).toBeFocused();
  await expect(waits(page)).toHaveCSS('opacity', '1');
  await expect(other).not.toHaveCSS('color', ink);
  expect(await places()).toEqual(before);
  await page.keyboard.press('Enter');
  // The keyboard finds it again at once, whatever its words are written in.
  const ring = await waits(page).evaluate((el: HTMLElement) => {
    el.blur();
    el.focus();
    const { outlineStyle, outlineColor, color } = getComputedStyle(el);
    return { outlineStyle, stands: outlineColor !== color };
  });
  expect(ring).toEqual({ outlineStyle: 'solid', stands: true });
  await waits(page).hover();
  await expect(waits(page)).not.toHaveCSS('background-color', ground);
  await page.mouse.down();
  await expect(waits(page)).not.toHaveAttribute('data-press');
  await page.mouse.up();
  expect(held.calls()).toBe(1);
  // The pointer leaves it as it leaves any other. Only what it holds back waits.
  await page.mouse.move(0, 0);
  const left = await waits(page).evaluate(async (el) => {
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
    return getComputedStyle(el).backgroundColor;
  });
  expect(left).toBe(ground);
  // It turns, unless its owner asked for less motion, as the other tests do: then it goes from full to half.
  await expect(turning(page)).toHaveCSS('animation-name', 'half');
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await expect(turning(page)).toHaveCSS('animation-name', 'turn');

  held.release(chat.factory.act({ act: 'study' }));
  await expect(view(page).getByText('Analyse de 3 ordres en cours')).toBeVisible();
  await expect(turning(page)).toHaveCount(0);
  await expect(other).toHaveCSS('color', ink);
});

/** How the word of the wait stands in its button: whether it has room beside its mark, whether it shows, whole and in the middle with it. */
const seen = (page: Page) =>
  waits(page).evaluate((el) => {
    const line = el.querySelector('[data-part=waits]')!;
    const mark = line.querySelector('[data-part=turning]')!.getBoundingClientRect();
    const range = document.createRange();
    range.selectNode(line.lastChild!);
    const [box, word, own] = [line, range, el].map((one) => one.getBoundingClientRect());
    const fits = word.width + mark.width + parseFloat(getComputedStyle(line).columnGap) <= box.width;
    const shows = word.top < box.bottom - 1;
    const [left, right] = [mark.left - own.left, own.right - (shows ? word.right : mark.right)];
    return { fits, shows, inside: left > 0 && right > 0, centred: Math.abs(left - right) <= 2 };
  });

test('The word of a wait shows where it has room beside its mark, and nowhere else', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await studied(page);
  const held = holdRequest('order');
  await view(page).getByRole('button', { name: 'Écarter' }).click();
  await expect(turning(page)).toBeVisible();
  expect(await seen(page)).toEqual({ fits: false, shows: false, inside: true, centred: true });
  held.release('timeout');
  await expect(view(page).getByRole('alert')).toHaveText('Pas parti : Fleet ne répond pas. Rien n’a changé.');
  await expect(waits(page)).toHaveCount(0);

  await projectPage(page).getByRole('button', { name: 'Aujourd’hui' }).click();
  await page.getByRole('button', { name: 'Nouveau travail' }).click();
  const form = view(page).getByRole('form', { name: 'Nouveau travail' });
  await form.getByLabel('Demande').fill('Réparer la redirection après la connexion');
  holdRequest('order');
  await form.getByRole('button', { name: 'Lancer sur web' }).click();
  await expect(turning(page)).toBeVisible();
  await expect(waits(page)).toHaveAccessibleName('Lancement…');
  expect(await seen(page)).toEqual({ fits: true, shows: true, inside: true, centred: true });
});

const contested = '1 blocking objection that only its agent answered: `fleet order retry export` has the change checked again, or merge its PR on GitHub as it is';
for (const [where, screen] of [['a desk', {}], ['a phone', small]] as const)
  test.describe(where, () => {
    test.use(screen);
    for (const [name, word, own] of [
      ['Relancer la relecture', 'Relance…', { who: 'owner', hold: why, action: why }],
      ['Faire vérifier', 'Demande…', { who: 'owner', hold: contested, action: contested }],
      ['Reprendre', 'Reprise…', { acts: ['resume'] }],
    ] as [string, string, Partial<FullOrder>][])
      test(`An act that leads to a page says at once what goes on: ${name}`, { tag: '@flow' }, async ({ page }) => {
        const { holdRequest } = await factory(page, [order('export', 'reviewing', now, { title: 'Exporter', ...own })]);
        await look(page, 'Exporter');
        if (name === 'Faire vérifier') {
          const card = sheet(page).locator('[data-part=objection]');
          await card.getByRole('button', { name: /Faire vérifier par un autre modèle/ }).click();
          await expect(card.locator('.order-choice')).toHaveAttribute('data-awake', '');
        }
        holdRequest('order');
        await sheet(page).getByRole('button', { name, exact: true }).click();
        await expect(waits(page)).toHaveAccessibleName(word);
        const stands = await seen(page);
        /** The mark of a phone is larger, and this word then misses its room by a pixel or has it, as each system draws its letters. */
        const fits = where === 'a phone' && name === 'Faire vérifier' ? stands.fits : true;
        expect(stands).toEqual({ fits, shows: fits, inside: true, centred: true });
      });
  });

test('A button that asked first waits for what was confirmed, and has the focus back', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest, chat } = await factory(page);
  await look(page, 'Exporter');
  const held = holdRequest('order');
  await (await other(page, 'Abandonner…')).click();
  const ask = page.getByRole('alertdialog');
  await ask.getByLabel('Pourquoi').fill('Plus utile');
  await ask.getByRole('button', { name: 'Abandonner' }).click();
  await ask.getByRole('button', { name: 'Fermer' }).click();
  await expect(ask).toHaveCount(0);
  await expect(turning(page)).toBeVisible();
  await expect(waits(page)).toHaveAccessibleName('Abandon…');
  await expect(waits(page)).toBeFocused();
  await waits(page).click({ force: true });
  await expect(page.getByRole('menu').or(ask)).toHaveCount(0);
  expect(held.calls()).toBe(1);
  held.release(chat.factory.act({ act: 'abandon', id: 'export', reason: 'Plus utile' }));
  await expect(waits(page)).toHaveCount(0);
  await expect(await other(page, 'Temps et jetons')).toBeVisible();
  await expect(page.getByRole('menuitem', { name: 'Abandonner…' })).toHaveCount(0);
});

/** What could not be read, where that is said, and what Fleet is asked again. */
const failures = {
  'the conversation': { key: 'conversation', says: '[data-part=transcript] [role=alert]', name: 'Recharger' },
  'the requests that are followed': { key: 'conversation', says: '[data-part=requests]', name: 'Réessayer', goes: 'p' },
  'the return': { key: 'read', says: '[data-part=return-error]', name: 'Recharger' },
  'a decision': { key: 'decision', says: '[data-part=ask-decision]', name: 'Recharger' },
} as const;
for (const [what, { key, says, name, ...more }] of Object.entries(failures))
  test(`A reading that failed is asked for once more by the button that says so: ${what}`, { tag: '@flow' }, async ({ page }) => {
    let fails = true;
    const { holdRequest } = await open(page, undefined, true, true, {
      eligible: false,
      prepare: (chat) => {
        const { handle } = chat;
        chat.handle = (request) => (fails && request[key] ? 'timeout' : handle(request));
      },
    });
    if ('goes' in more) await page.keyboard.press(more.goes);
    const again = page.locator(says).getByRole('button', { name });
    await expect(again).toBeVisible();
    fails = false;
    const held = holdRequest(key);
    await again.click();
    await expect(waits(page)).toHaveAccessibleName('Lecture…');
    await expect(waits(page)).toBeFocused();
    await page.keyboard.press('Enter');
    expect(held.calls()).toBe(1);
    held.pass();
    await expect(waits(page)).toHaveCount(0);
    await expect(page.locator(says).getByRole('button', { name })).toHaveCount(0);
  });

test('A button that tries again turns for its own press, not for what the window reads by itself', { tag: '@flow' }, async ({ page }) => {
  const { state, holdRequest } = await open(page, undefined, true, true);
  state.offline = true;
  await poll(page);
  const again = stopped(page).getByRole('button', { name: 'Réessayer' });
  await expect(again).toBeVisible();
  state.offline = false;
  const held = holdRequest('snapshot');
  await poll(page);
  await expect(waits(page)).toHaveCount(0);
  await again.click();
  await expect(waits(page)).toHaveAccessibleName('Nouvel essai…');
  await expect(waits(page)).toBeFocused();
  held.pass();
  await expect(stopped(page)).toHaveCount(0);
});

test('A line of a list turns beside its words, and none of them moves', { tag: '@flow' }, async ({ page }) => {
  const { holdRequest } = await open(page, undefined, true, true, {
    now,
    eligible: false,
    prepare: (chat) => {
      chat.queue.enabled = true;
      chat.queue.items = entries('question', 4, now, 'n');
    },
  });
  await find(page, 'Toutes les demandes');
  const list = page.getByRole('dialog', { name: 'Toutes les demandes' });
  const rows = list.locator('[data-reference]');
  await expect(rows).toHaveCount(4);
  const words = () => rows.evaluateAll((all) => all.map((one) => [...one.querySelectorAll('span')].map((part) => JSON.stringify(part.getBoundingClientRect()))));
  const before = await words();
  const held = holdRequest('attention');
  await rows.nth(1).click();
  await expect(rows.nth(1).locator('[data-part=turning]')).toBeVisible();
  await expect(list.locator('button:not([data-to]) [data-part=turning]')).toHaveCount(1);
  expect(await words()).toEqual(before);
  // It keeps its own name: the words are still there.
  await expect(rows.nth(1)).not.toHaveAccessibleName('Un instant…');
  held.release('timeout');
  await expect(list.locator('button:not([data-to]) [data-part=turning]')).toHaveCount(0);
});
