import { expect, test, type Locator, type Page } from '@playwright/test';
import {
  afternoon,
  beside,
  cause,
  day,
  every,
  fold,
  guests,
  list,
  morning,
  name,
  night,
  now,
  place,
  portal,
  put,
  renders,
  rule,
  rush,
  says,
  search,
  subjects,
  texts,
} from './beside';
import { afterWorkspaceResize, awake, faint, filled, headline, here, inSight, poll, request, scrolls, seedMessages, sends, shapes, tinted, today, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

/** The field for the Chief, alive, then at rest. */
const chief = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' }).and(page.locator(':not([inert], [inert] *)'));
const chiefAtRest = (page: Page) => page.getByRole('button', { name: /^Message à Fleet/ });
/** The field for the agent beside, alive, then at rest. */
const live = (page: Page) => page.getByRole('textbox', { name: /^Message direct à / });
const atRest = (page: Page) => beside(page).getByRole('button', { name: /^Écrire à l’agent/ });
const why = (page: Page) => request(page).getByRole('button', { name: 'Lire pourquoi' });
const cross = (page: Page) => beside(page).getByRole('button', { name: /^Fermer / });
const choice = (page: Page, n: number) => request(page).getByRole('radio').nth(n - 1);
const send = (page: Page) => request(page).getByRole('button', { name: sends });
const picked = (page: Page) => request(page).locator('input:checked');

/** Opens an agent by its name, from the search. */
async function opens(page: Page, agent: string, title = agent) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toContainText(title);
  await expect(name(page)).toBeFocused();
}

/** Puts another request first, by its name in « Ensuite ». */
const first = (page: Page, asker: string) => request(page).getByRole('button', { name: asker, exact: true }).last().click();

/** Sends the first answer, from the headline. */
async function answers(page: Page) {
  await expect(headline(page)).toBeFocused();
  await expect(choice(page, 1)).toBeVisible();
  await awake(page);
  await page.keyboard.press('1');
  await page.keyboard.press('Enter');
}

/** Gives the first answer to two linked questions, reads both again and sends them. */
async function answersBoth(page: Page) {
  await awake(page);
  for (const next of ['Continuer', 'Relire']) {
    await choice(page, 1).check();
    await request(page).getByRole('button', { name: next }).click();
  }
  await request(page).getByRole('button', { name: 'Envoyer les 2 réponses' }).click();
}

/** A long message of an agent. */
const steps = Array.from({ length: 60 }, (_, i) => `Étape ${i + 1}, les filtres marchent.`).join('\n\n');

/** The threads whose session was read, in order. */
const reads = ({ calls }: Day) => calls.flatMap((call) => call['agent-stream']?.target.thread ?? []);

/** A question of an agent, of exactly this many characters. */
function long(length: number) {
  const end = 'On corrige la cause de la panne, ou on retire le test ?';
  const said = 'La CI casse au même endroit après deux relances, et je veux te montrer tout ce que j’ai vu avant ton choix. ';
  return said.repeat(99).slice(0, length - end.length - 2) + '. ' + end;
}

/** The owner leaves the window for a while. */
async function away(page: Page, minutes: number) {
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(minutes * 60_000);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
}

/** The longest line of a text, in characters. */
const widest = (text: Locator) =>
  text.evaluate((el) => {
    const lines = new Map<number, number>();
    const range = document.createRange();
    const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    while (texts.nextNode()) {
      const node = texts.currentNode as Text;
      for (let i = 0; i < node.length; i++) {
        range.setStart(node, i);
        range.setEnd(node, i + 1);
        const { bottom, width } = range.getBoundingClientRect();
        if (width) lines.set(Math.round(bottom), (lines.get(Math.round(bottom)) ?? 0) + 1);
      }
    }
    return Math.max(...lines.values());
  });

/** How far a box is scrolled, and how far it can be. */
const scroll = (box: Locator) =>
  box.evaluate((el) => ({ top: Math.round(el.scrollTop), end: el.scrollHeight - el.clientHeight }));

for (const [width, height] of [
  [1512, 944],
  [2560, 1440],
])
  test(`A question of 1,617 characters is whole beside its answers at ${width} px, a longer one scrolls alone`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await day(page, {
      ...morning(),
      asks: [{ ...cause, text: long(1617) }, { ...place, text: long(7355) }],
      prepare: (chat) => seedMessages(chat, 6),
    });
    const text = beside(page).locator('p').filter({ hasText: 'On corrige la cause' });
    const page2 = beside(page).locator('.scroller');
    await expect(text).toBeInViewport({ ratio: 1 });
    expect((await text.innerText()).length).toBe(1617);
    for (const n of [1, 2]) await expect(choice(page, n)).toBeInViewport({ ratio: 1 });
    await expect(why(page)).toHaveCount(0);
    expect((await scroll(page2)).end).toBe(0);
    const line = await widest(text);
    expect(line).toBeLessThanOrEqual(84);
    expect(line).toBeGreaterThan(70);

    await first(page, 'Filtres de recherche');
    await expect(name(page)).toHaveText('Filtres de recherche');
    expect((await text.innerText()).length).toBe(7355);
    expect((await scroll(page2)).top).toBe(0);
    const still = async () => [await choice(page, 1).boundingBox(), (await scroll(page.getByRole('main'))).top];
    const before = await still();
    await text.hover({ position: { x: 40, y: 40 } });
    for (let i = 0; i < 3; i++) await page.mouse.wheel(0, 9000);
    await expect.poll(async () => (await scroll(page2)).top).toBe((await scroll(page2)).end);
    expect(await still()).toEqual(before);
    await expect(atRest(page)).toBeInViewport({ ratio: 1 });
  });

test('The one that asks is beside its question: nothing to close, no state said twice, no focus taken', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect(fold(page)).toHaveText('Moins d’une minute de travail, jusqu’à 08:36');
  await expect(beside(page).locator('time')).toHaveCount(0);
  await expect(headline(page)).toBeFocused();
  await expect(cross(page)).toHaveCount(0);
  await expect(why(page)).toHaveCount(0);
  await expect(beside(page)).not.toContainText('Attend ta réponse');

  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  const details = beside(page).getByRole('button', { name: 'Détails' });
  await details.click();
  await expect(page.getByRole('dialog', { name: 'État et liens' })).toContainText('Bloqué');
  await page.keyboard.press('Escape');
  await expect(details).toBeFocused();

  await poll(page);
  await page.clock.runFor(6000);
  await expect(texts(page), 'its words are the ones of the request').toHaveText([cause.text]);
  expect(reads(rig), 'what it said before is read once').toEqual(['t0']);
});

test('The digits answer from the page of the one that asks, and from no other name', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [cause, rule] });
  const key = request(page).locator('[data-part=choice-key]').first();
  await expect(name(page)).toHaveText('Droits des invites');
  await name(page).focus();
  await expect(key).toBeVisible();
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
  await name(page).focus();
  await page.keyboard.press('1');
  await expect(choice(page, 1)).toBeChecked();

  await opens(page, 'Iris');
  await expect(key).toBeHidden();
  await page.keyboard.press('3');
  await page.keyboard.press('1');
  await expect(choice(page, 1), '1 goes back to the answer that they chose there').toBeFocused();
  await expect(name(page)).toHaveText('Iris');
  await expect(choice(page, 1)).toBeChecked();
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
});

test('In the page of the one that asks, a digit on a name or in the menu picks no answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), adjust: ({ desktop }) => void Object.assign(desktop, { jump: true }) });
  says(rig, 't0', 'Le même test casse dans `filtres-de-recherche`.', now - 1000);
  rig.subjects[0].note = 'Attend ta réponse';
  await poll(page);
  const free = request(page).getByRole('textbox');
  const link = beside(page).getByRole('link', { name: 'Ouvrir le fil filtres-de-recherche' });
  await link.focus();
  await page.keyboard.press('3');
  await expect(page.locator('nav [aria-current]'), '3 goes to its space').toHaveAccessibleName(/^Reviews/);
  await page.keyboard.press('1');
  await expect(free, '« Autre réponse »').toHaveCount(0);
  await link.focus();
  await page.keyboard.press('1');
  await expect(headline(page), '1 goes to the question').toBeFocused();
  await expect(picked(page)).toHaveCount(0);

  await beside(page).getByRole('button', { name: 'Détails' }).click();
  const tool = page.getByRole('menuitem', { name: 'Ouvrir son terminal' });
  await expect(tool).toBeVisible();
  for (const key of ['3', '2', '1']) await page.keyboard.press(key);
  await expect(tool).toBeVisible();
  await expect(free).toHaveCount(0);
  await expect(picked(page)).toHaveCount(0);
});

/** On one page, going to the question closes the page that covers it. It is the same page that opens again. */
for (const [where, width, height] of [
  ['on one page', 900, 944],
  ['in a low window', 1512, 460],
] as const)
  test(`The digits pick nothing from the page of the one that asks ${where}`, { tag: '@flow' }, async ({ page }) => {
    await day(page, morning());
    // The owner writes in its page, then the window has less room.
    await atRest(page).click();
    await page.setViewportSize({ width, height });
    await name(page).focus();
    await expect(name(page)).toHaveText('Reparer la ci');
    await expect(request(page).locator('[data-part=choice-key]').first()).toBeHidden();
    await name(page).evaluate((el) => el.setAttribute('data-first', ''));
    await page.keyboard.press('1');
    await expect(headline(page), '1 goes to the question').toBeFocused();
    await expect(choice(page, 1)).toBeVisible();
    await expect(choice(page, 1)).not.toBeChecked();
    if (width < 1200) await expect(name(page), 'the page over the question is closed').toBeHidden();
    await opens(page, 'Iris', 'Reparer la ci');
    expect(await name(page).getAttribute('data-first'), 'it is the same page').toBe('');
    await page.keyboard.press('3');
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName(/^Reviews/);
    await expect(request(page).getByRole('radio', { includeHidden: true }).nth(1)).not.toBeChecked();
  });

test('Without single-key shortcuts the page of the one that asks picks nothing, and the answers keep their digits', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  const key = request(page).locator('[data-part=choice-key]').first();
  await expect(name(page)).toHaveText('Reparer la ci');
  await page.keyboard.press('?');
  await page.getByRole('checkbox', { name: /Raccourcis à une touche/ }).uncheck();
  await page.keyboard.press('Escape');
  await name(page).focus();
  await expect(key).toBeHidden();
  await page.keyboard.press('2');
  await expect(name(page)).toBeFocused();
  await expect(picked(page)).toHaveCount(0);
  await choice(page, 1).focus();
  await expect(key).toBeVisible();
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
});

for (const [width, height] of [
  [1280, 720],
  [1512, 944],
])
  test(`An answer leaves at its first press at ${width} px, with its reason beside it`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { chat } = await day(page, { ...morning(), asks: [rule, cause, place] });
    const sent = () => expect.poll(() => chat.decisions.calls.map(({ id }) => id));
    await expect(name(page)).toHaveText('Droits des invites');
    await choice(page, 1).click();
    await send(page).click();
    await sent().toEqual(['rule']);

    await expect(name(page)).toHaveText('Reparer la ci');
    await expect(choice(page, 2)).toBeVisible();
    await awake(page);
    await name(page).focus();
    await page.keyboard.press('2');
    await expect(choice(page, 2)).toBeFocused();
    await page.keyboard.press('Enter');
    await sent().toEqual(['rule', 'cause']);

    await expect(name(page)).toHaveText('Filtres de recherche');
    await awake(page);
    await choice(page, 1).click();
    await send(page).press('Enter');
    await sent().toEqual(['rule', 'cause', 'place']);
  });

test('What arrives while the owner types or reads turns no page, and « Lire pourquoi » brings the reason', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  await chief(page).fill('Je termine ma phrase');
  rig.subjects[0].state = 'working';
  Object.assign(rig.subjects[2], { state: 'blocked', note: 'Tests rouges' });
  await poll(page);
  await expect(name(page)).toHaveText('Iris');
  rig.asks.push(rule);
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await expect(name(page)).toHaveText('Iris');
  await expect(chief(page)).toBeFocused();
  await expect(chief(page)).toHaveValue('Je termine ma phrase');

  await awake(page);
  await why(page).click();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(name(page)).toBeFocused();
  await expect(beside(page)).toContainText('et les deux branches attendent ta réponse.');
  await expect(cross(page)).toHaveCount(0);
  await expect(why(page)).toHaveCount(0);

  await opens(page, 'Nora');
  rig.asks.push(cause);
  rig.subjects[0].note = 'Nouvelle étape';
  await poll(page);
  await expect(request(page)).toContainText('Ensuite');
  await expect(name(page)).toHaveText('Nora');
  await expect(name(page)).toBeFocused();
  await expect(cross(page)).toBeVisible();
  await expect(why(page)).toBeVisible();
});

test('The one that asks is opened by its name over what is read, and Escape gives that back', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  rig.asks.push({ ...rule, minutes: 0 });
  await poll(page);
  const asker = request(page).getByRole('button', { name: 'Droits des invites', exact: true });
  await expect(asker).toBeVisible();
  await expect(name(page)).toHaveText('Iris');
  await awake(page);
  await asker.click();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(name(page)).toBeFocused();
  await expect(texts(page)).toHaveText([rule.text]);
  await expect(why(page)).toHaveCount(0);
  await expect(cross(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(name(page)).toHaveText('Iris');
  await expect(asker).toBeFocused();
});

test('The name of the subject at rest brings what it asks since', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(texts(page)).toHaveText([portal.said!]);
  rig.asks.push({ ...cause, minutes: 0 });
  await poll(page);
  const asker = request(page).getByRole('button', { name: 'Reparer la ci', exact: true });
  await expect(asker).toBeVisible();
  await expect(texts(page).first()).toHaveText(portal.said!);
  await awake(page);
  await asker.click();
  await expect(texts(page)).toHaveText([cause.text]);
  await expect(name(page)).toBeFocused();
  await expect(cross(page)).toHaveCount(0);
});

test('An answer turns the page to the next subject, and the last one stays for its reply', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [cause, rule] });
  await expect(name(page)).toHaveText('Droits des invites');
  await answers(page);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect(beside(page)).not.toContainText('Deux agents ont besoin');
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect(headline(page)).toBeFocused();
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect.poll(() => reads(rig), 'read again once its question is settled').toEqual(['t1', 't0', 't0']);
  await expect(beside(page), 'what it said before it asked').not.toContainText('après deux relances.');

  says(rig, 't0', 'Compris. Je corrige le serveur, puis je relance la CI.', now + 60_000);
  Object.assign(rig.subjects[0], { state: 'working', note: 'Reprise' });
  await poll(page);
  await expect(texts(page)).toHaveText([
    /On corrige la cause de la panne, ou on retire le test \?$/,
    'Compris. Je corrige le serveur, puis je relance la CI.',
  ]);
  const asked = (await texts(page).first().boundingBox())!;
  const reply = beside(page).getByRole('article').last();
  expect((await reply.boundingBox())!.y, '24 px under it').toBe(asked.y + asked.height + 24);
  await expect(beside(page).locator('[data-part=head]')).toContainText('En cours');
  await expect(headline(page)).toBeFocused();
  expect(reads(rig)).toEqual(['t1', 't0', 't0', 't0']);
});

test('A question that an agent asks again with the same words shows from its first line', { tag: '@flow' }, async ({ page }) => {
  const again = { ...cause, text: long(6000) };
  const rig = await day(page, { ...morning(), asks: [again] });
  const column = beside(page).locator('.column');
  await expect(texts(page)).toHaveText([again.text]);
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await column.evaluate((el) => (el.scrollTop = 400));
  expect((await scroll(column)).top).toBe(400);
  rig.asks.push({ ...again, id: 'again', minutes: 1 });
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await expect.poll(async () => (await scroll(column)).top).toBe(0);
});

test('The words of linked questions stay where they are read when their decision comes', { tag: '@flow' }, async ({ page }) => {
  const asks = [{ ...cause, text: long(6000), linked: [rule] }];
  const rig = await day(page, { ...morning(), asks });
  const held = rig.holdRequest('decision');
  await page.reload();
  await (await every(page)).getByRole('button', { name: /^Iris/ }).click();
  await expect(beside(page).getByRole('button', { name: 'Détails' })).toBeVisible();
  await expect(texts(page)).toHaveText([asks[0].text]);
  const column = beside(page).locator('.column');
  expect(await column.evaluate((el) => (el.scrollTop = 400))).toBe(400);
  held.release(rig.chat.handle({ decision: { epoch: 'test', id: 'cause' } }));
  await expect(choice(page, 1)).toBeVisible();
  expect((await scroll(column)).top).toBe(400);
});

test('Under a question whose time is not known, the words of before do not pass for the reply', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    ...morning(),
    adjust: ({ needsYou }) => needsYou.questions.items.forEach((one) => delete one.createdAt),
  });
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect.poll(() => reads(rig), 'at rest, then once its question is settled').toEqual(['t0', 't0']);
  await afterWorkspaceResize(page);
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect(beside(page)).not.toContainText('après deux relances.');
});

test('Under a question whose time is not known, what the owner writes to its agent shows, then the reply', { tag: '@flow' }, async ({ page }) => {
  let at = now;
  const rig = await day(page, {
    ...morning(),
    adjust(board) {
      board.at = new Date(at).toISOString();
      board.needsYou.questions.items.forEach((one) => delete one.createdAt);
    },
  });
  await atRest(page).click();
  await live(page).fill('Regarde aussi la page des tarifs.');
  await page.keyboard.press('Enter');
  const mine = beside(page).getByRole('article').filter({ hasText: 'Regarde aussi la page des tarifs.' });
  await expect(mine).toContainText('En file');
  rig.chat.direct[0].received = now + 1000;
  await page.clock.runFor(2000);
  await expect(mine).toContainText('Remis à l’agent');
  Object.assign(rig.chat.direct[0], { answered: now + 2000, reply: 'Je la regarde aussi.' });
  await page.clock.runFor(2000);
  await expect(mine).toContainText('Répondu');
  at = now + 5000;
  await poll(page);
  await afterWorkspaceResize(page);
  await expect(beside(page).getByText('Je la regarde aussi.')).toBeVisible();
  await expect(texts(page).first()).toHaveText(cause.text);
  await expect(beside(page), 'what it said before').not.toContainText('après deux relances.');
});

test('An agent that asks leaves its last words where the owner reads them, until « Lire pourquoi »', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { subjects: [{ ...portal, state: 'working', said: steps }, search] });
  await expect(name(page)).toHaveText('Iris');
  const column = beside(page).locator('.column');
  const key = request(page).locator('[data-part=choice-key]').first();
  await expect(texts(page)).toHaveCount(1);
  const text = await texts(page).innerText();
  const middle = await column.evaluate((el) => (el.scrollTop = Math.round((el.scrollHeight - el.clientHeight) / 2)));
  expect(middle).toBeGreaterThan(300);

  says(rig, 't0', 'J’ai besoin de toi pour la suite.', now - 1000);
  Object.assign(rig.subjects[0], { state: 'blocked', note: 'Attend ta réponse' });
  rig.asks.push({ ...cause, text: long(6000), minutes: 0 });
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await expect(texts(page), 'what it said since comes under').toHaveCount(2);
  expect(await texts(page).first().innerText()).toBe(text);
  await expect(name(page)).toHaveText('Iris');
  await name(page).focus();
  await expect(key).toBeHidden();
  await page.keyboard.press('1');
  await expect(headline(page), '1 goes to the question').toBeFocused();
  await expect(picked(page)).toHaveCount(0);
  expect((await scroll(column)).top).toBe(middle);

  await awake(page);
  await why(page).click();
  await expect(texts(page)).toHaveText([long(6000)]);
  expect((await scroll(column)).top).toBe(0);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(name(page)).toBeFocused();
  await expect(why(page)).toHaveCount(0);
  await expect(cross(page)).toHaveCount(0);
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
});

test('An agent that asks again has the words of its new question beside it, from their first line', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [{ ...cause, text: long(6000) }] });
  const column = beside(page).locator('.column');
  const toEnd = async () => {
    await column.evaluate((el) => (el.scrollTop = el.scrollHeight));
    expect((await scroll(column)).top).toBeGreaterThan(0);
  };
  await toEnd();
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect(texts(page)).toHaveText([long(6000)]);

  const again = 'Le serveur répond de nouveau. ' + long(6000);
  rig.asks.push({ ...rule, id: 'again', of: 't0', text: again, minutes: 1 });
  await poll(page);
  await expect(texts(page)).toHaveText([again]);
  expect((await scroll(column)).top).toBe(0);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(why(page)).toHaveCount(0);
  await expect(cross(page)).toHaveCount(0);
  await expect(headline(page)).toBeFocused();
  await name(page).focus();
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();

  await toEnd();
  await opens(page, 'Nora');
  await headline(page).focus();
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  rig.asks.push({ ...place, id: 'last', of: 't0', text: long(6000), minutes: 0 });
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await cross(page).click();
  await expect(texts(page)).toHaveText([long(6000)]);
  expect((await scroll(column)).top, 'the page was behind another one').toBe(0);

  await toEnd();
  await headline(page).focus();
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await page.keyboard.press('r');
  rig.asks.push({ ...rule, id: 'away', of: 't0', text: again, minutes: 0 });
  await poll(page);
  await expect(page.locator('[data-part=waiting-news]')).toHaveText('Une décision t’attend.');
  await page.keyboard.press('f');
  await expect(texts(page)).toHaveText([again]);
  expect((await scroll(column)).top, 'another space hid the page').toBe(0);
});

test('An agent that asks again has its new words beside it, even when they cannot be answered here', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    ...morning(),
    adjust: ({ needsYou }) => needsYou.questions.items.forEach((one) => (one.actionable = one.id === 'cause')),
  });
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect(texts(page)).toHaveText([cause.text]);
  rig.asks.push({ ...rule, id: 'again', of: 't0', minutes: 0 });
  await poll(page);
  await expect(request(page)).toContainText('Deux agents ont besoin de la même règle');
  await expect(texts(page)).toHaveText([rule.text]);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(why(page)).toHaveCount(0);
  await expect(choice(page, 1), 'nothing answers it here').toHaveCount(0);
  await expect(send(page)).toHaveCount(0);
});

test('A request shows its words at once, and its agent once its decision is read', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  const held = rig.holdRequest('decision');
  rig.asks.push({ ...rule, text: long(4000) });
  await poll(page);
  await page.keyboard.press('1');
  await awake(page);
  await page.getByRole('button', { name: 'Lire pourquoi' }).click();
  await expect(name(page)).toHaveText('Droits des invites');
  const text = beside(page).getByText('On corrige la cause de la panne');
  await expect(text).toBeVisible();
  await expect(beside(page).getByRole('button')).toHaveAccessibleName('Masquer la colonne');
  await text.hover({ position: { x: 40, y: 40 } });
  await page.mouse.wheel(0, 300);
  await expect.poll(async () => (await scroll(beside(page).locator('.scroller'))).top).toBe(300);
  const at = await text.boundingBox();
  held.release(rig.chat.handle({ decision: { epoch: 'test', id: 'rule' } }));
  await expect(atRest(page)).toBeVisible();
  await expect(beside(page).getByRole('button', { name: 'Détails' })).toBeVisible();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(name(page)).toBeFocused();
  expect(await text.boundingBox()).toEqual(at);
});

/** A group: the board gives it the label of Iris, and it starts with the question of Oscar. It cannot be read until `reads`. */
async function group(page: Page) {
  let refused = true;
  const rig = await day(page, {
    ...morning(),
    asks: [{ ...cause, linked: [rule] }],
    prepare({ decisions }) {
      const { handle } = decisions;
      decisions.handle = (q) => {
        const reply = refused ? 'rejected' : handle(q);
        if (typeof reply === 'object' && 'questions' in reply) reply.questions.reverse();
        return reply;
      };
    },
  });
  await expect(request(page)).toContainText('Lecture impossible.');
  await expect(name(page)).toHaveText('Reparer la ci');
  return {
    ...rig,
    async reads() {
      refused = false;
      await request(page).getByRole('button', { name: 'Recharger' }).click();
      await expect(request(page)).toContainText('Deux agents ont besoin de la même règle');
    },
  };
}

test('The page of a group goes to the agent whose question comes first, once its decision is read', { tag: '@flow' }, async ({ page }) => {
  const rig = await group(page);
  await rig.reads();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(texts(page)).toHaveText([rule.text]);
  await expect.poll(() => reads(rig).at(-1)).toBe('t1');
  await atRest(page).click();
  await live(page).fill('Je regarde.');
  await page.keyboard.press('Enter');
  await expect.poll(() => rig.chat.direct.map(({ thread }) => thread)).toEqual(['t1']);
});

test('A page where the owner writes to the label of a group keeps its agent, and takes no question of another', { tag: '@flow' }, async ({ page }) => {
  const rig = await group(page);
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  await rig.reads();
  await expect(why(page), 'its words are on another page').toBeVisible();
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(live(page)).toHaveValue('Corrige la cause.');
  await expect(beside(page)).not.toContainText('Deux agents ont besoin de la même règle');
  await name(page).focus();
  await page.keyboard.press('3');
  await expect(page.locator('nav [aria-current]'), '3 goes to its space').toHaveAccessibleName(/^Reviews/);
  await page.keyboard.press('1');
  await expect(request(page).getByRole('textbox'), '« Autre réponse »').toHaveCount(0);
  await expect(live(page)).toHaveValue('Corrige la cause.');

  await choice(page, 1).check();
  await request(page).getByRole('button', { name: 'Continuer' }).click();
  await expect(request(page)).toContainText('On corrige la cause de la panne');
  await expect(why(page), 'the next question is its own').toHaveCount(0);
  await expect(texts(page).first()).toHaveText(cause.text);
  await expect(live(page)).toHaveValue('Corrige la cause.');
});

test('A decision that is not in the reading has its words beside once it is read, never its label', { tag: '@flow' }, async ({ page }) => {
  let gone = false;
  const rig = await day(page, {
    ...morning(),
    adjust: ({ needsYou }) => {
      if (gone) needsYou.questions.items = [];
    },
  });
  rig.holdRequest('answer');
  await answers(page);
  gone = true;
  const held = rig.holdRequest('decision');
  await page.reload();
  await expect(request(page)).toContainText('Envoi en attente');
  await expect(beside(page)).toContainText('Chargement…');
  await expect(beside(page)).not.toContainText('Envoi en attente');
  held.release(rig.chat.handle({ decision: { epoch: 'test', id: 'cause' } }));
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
});

test('Linked questions have the page of each one that asks', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [{ ...cause, linked: [rule] }] });
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(choice(page, 1)).toBeVisible();
  await page.keyboard.press('1');
  await request(page).getByRole('button', { name: 'Continuer' }).click();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(beside(page)).toContainText('et les deux branches attendent ta réponse.');
  await expect(beside(page)).not.toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect(why(page)).toHaveCount(0);
  await request(page).getByRole('button', { name: 'Retour' }).click();
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
});

test('After linked answers the first agent is beside, and the next visit keeps another one of them that is there', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    ...morning(),
    asks: [{ ...cause, linked: [rule] }],
    adjust: ({ needsYou }) => needsYou.questions.items.forEach((one) => (one.actionable = one.id === 'cause')),
    prepare({ decisions }) {
      const { handle } = decisions;
      // The receipt is lost on its way: the app reads it again by its operation.
      decisions.handle = (q) => {
        const reply = handle(q);
        return q.answer ? 'timeout' : reply;
      };
    },
  });
  await answersBoth(page);
  await expect(request(page)).toContainText('Réception à vérifier.');
  await expect(request(page), 'nothing is read until it is pressed').not.toContainText('Vérification de l’envoi…');
  await poll(page);
  await expect(request(page)).toHaveCount(0);
  await expect(texts(page)).toHaveText([cause.text]);

  rig.asks.push({ ...rule, id: 'again', minutes: 1 });
  await poll(page);
  await why(page).click();
  await expect(name(page)).toBeFocused();
  rig.asks.pop();
  await poll(page);
  await expect(request(page)).toHaveCount(0);
  await away(page, 30);
  await expect(headline(page)).toBeFocused();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(texts(page)).toHaveText([rule.text]);
});

test('The subject at rest that is opened by its name stays at rest, while linked questions of others wait', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  rig.asks.push({ ...rule, linked: [place] });
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await opens(page, 'Iris');
  await expect(name(page)).toBeFocused();
  await expect(cross(page)).toHaveCount(0);
  await answersBoth(page);
  await expect(request(page)).toHaveCount(0);
  await expect(name(page), 'the answer turned the page').toHaveText('Droits des invites');
});

for (const [what, more, title, crosses] of [
  ['leaves with it when another agent waits', [place], 'Filtres de recherche', 0],
  ['stays for the reply when nothing waits', [], 'Droits des invites', 1],
] as const)
  test(`The page that the owner opened on the agent of a linked question ${what}`, { tag: '@flow' }, async ({ page }) => {
    const { chat } = await day(page, { ...morning(), asks: [{ ...cause, linked: [rule] }, ...more] });
    await opens(page, 'Oscar');
    await answersBoth(page);
    await expect.poll(() => chat.decisions.calls.length).toBe(1);
    await expect(request(page).getByText('Relis tes réponses')).toHaveCount(0);
    await expect(name(page)).toHaveText(title);
    await expect(cross(page)).toHaveCount(crosses);
  });

test('The page that the owner opened keeps its words when its agent asks, and is at rest once it has the answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { subjects: [portal, { ...search, said: steps }] });
  await opens(page, 'Nora');
  await expect(texts(page)).toContainText('Étape 60');
  const column = beside(page).locator('.column');
  const middle = await column.evaluate((el) => (el.scrollTop = Math.round((el.scrollHeight - el.clientHeight) / 2)));
  expect(middle).toBeGreaterThan(300);
  const stays = async () => {
    await expect(texts(page)).toContainText('Étape 60');
    expect((await scroll(column)).top).toBe(middle);
  };
  rig.asks.push(place);
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await stays();
  await expect(name(page)).toHaveText('Nora');
  await expect(name(page)).toBeFocused();
  await expect(cross(page)).toBeVisible();
  await page.keyboard.press('1');
  await expect(headline(page), '1 goes to the question').toBeFocused();
  await expect(picked(page)).toHaveCount(0);
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect(cross(page)).toHaveCount(0);
  await stays();

  rig.asks.push({ ...rule, id: 'again', of: 't2', minutes: 0 });
  await poll(page);
  await expect(choice(page, 1)).toBeVisible();
  await stays();
  await awake(page);
  await why(page).click();
  await expect(texts(page)).toHaveText([rule.text]);
  await expect(name(page)).toHaveText('Filtres de recherche');
  await expect(cross(page)).toHaveCount(0);
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
});

for (const [what, next, title] of [
  ['the next answer', answers, 'Oscar'],
  ['the next visit', (page: Page) => away(page, 30), 'Droits des invites'],
] as const)
  test(`The page that the owner opened leaves with ${what}, once its agent has its own`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, { ...morning(), asks: [] });
    await opens(page, 'Nora');
    rig.asks.push(place);
    await poll(page);
    await headline(page).focus();
    await answers(page);
    await expect(request(page)).toHaveCount(0);
    rig.asks.push(rule);
    await poll(page);
    await expect(choice(page, 1)).toBeVisible();
    await expect(name(page), 'it arrives').toHaveText('Nora');
    await expect(headline(page)).toBeFocused();
    await next(page);
    await expect(name(page)).toHaveText(title);
    await expect(cross(page)).toHaveCount(0);
  });

test('The agent at rest gives the space back when it was opened from there', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  await page.keyboard.press('p');
  await opens(page, 'Iris');
  await expect(cross(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.locator('nav [aria-current]')).toHaveAccessibleName(/^Mes PR/);
});

test('The page of an agent whose question waits is at rest on it, once it is its turn', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [rule, place] });
  await opens(page, 'Nora');
  const respond = beside(page).getByRole('button', { name: 'Y répondre' });
  await expect(texts(page)).toHaveText([place.text]);
  await expect(respond).toBeVisible();
  await expect(cross(page)).toBeVisible();
  const [answer, write] = [respond, beside(page).locator('.composer-box')].map((act) => act.locator('.lucide-corner-down-left'));
  await name(page).focus();
  await expect(answer).toBeVisible();
  await expect(write, 'Enter does one thing at a time').toBeHidden();
  await headline(page).focus();
  await expect(answer).toBeHidden();
  await expect(write).toBeVisible();
  await answers(page);
  await expect(request(page)).toContainText('On met les filtres au-dessus de la liste, ou à gauche ?');
  await expect(texts(page)).toHaveText([place.text]);
  for (const gone of [respond, why(page), cross(page)]) await expect(gone).toHaveCount(0);
});

test('Out of a message to an agent that asks, Enter answers it, and the box no longer names that key', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [rule, place] });
  await opens(page, 'Nora');
  const box = beside(page).locator('.composer-box');
  const key = box.locator('.lucide-corner-down-left');
  await box.click();
  await page.keyboard.type('Un mot');
  await expect(key).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(name(page)).toBeFocused();
  await expect(beside(page).getByRole('button', { name: 'Y répondre' }).locator('.lucide-corner-down-left')).toBeVisible();
  await expect(key).toBeHidden();
});

test('The page that the owner opened leaves with the question of its agent when another one waits', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [rule, place, { ...cause, minutes: 1 }] });
  await opens(page, 'Nora');
  await headline(page).focus();
  await answers(page);
  await expect(request(page)).toContainText('On met les filtres au-dessus de la liste, ou à gauche ?');
  await expect(name(page)).toHaveText('Filtres de recherche');
  await answers(page);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(cross(page)).toHaveCount(0);
});

test('The page that the owner opened leaves too when the same reading gives its agent another session', { tag: '@flow' }, async ({ page }) => {
  let nora: object = {};
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust({ desktop, needsYou }) {
      Object.assign(desktop.missions[2].members[0], nora);
      for (const one of needsYou.questions.items) one.actionable = false;
    },
    prepare: (chat) => void (chat.state.answers = []),
  });
  await opens(page, 'Nora');
  /** It sleeps while it waits for an answer that only a terminal can give, and the answer wakes it. */
  rig.asks.push(place);
  nora = { state: 'sleeping', session: null, pane: null };
  await poll(page);
  await expect(request(page)).toContainText('On met les filtres au-dessus de la liste, ou à gauche ?');
  await expect(name(page)).toHaveText('Filtres de recherche');
  await expect(cross(page)).toBeVisible();
  const { id, of: thread, text: question } = place;
  const at = new Date(now).toISOString();
  rig.chat.state.answers!.push({ id, decision: id, at, thread, asker: search.slug, question, answer: 'À gauche', state: 'delivered' });
  await poll(page);
  await expect(page.locator('[data-part=answered]')).toHaveCount(1);
  rig.asks.splice(0, 1, rule);
  nora = { session: 'two' };
  await poll(page);
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(cross(page)).toHaveCount(0);
});

test('The page that the owner opened says that its session changed until it is closed, even after an answer', { tag: '@flow' }, async ({ page }) => {
  let session = 'one';
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust: ({ desktop }) => (desktop.missions[2].members[0].session = session),
  });
  await opens(page, 'Nora');
  rig.asks.push(place);
  session = 'two';
  await poll(page);
  const changed = beside(page).getByText('Cette activité a changé');
  await expect(changed).toBeVisible();
  await expect(beside(page).locator('[data-part=head] [data-part=dot]'), 'the other session is the one that waits').toHaveClass(/border-input/);
  await headline(page).focus();
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await expect(changed).toBeVisible();
  await cross(page).click();
  await expect(texts(page)).toHaveText([search.said!]);
  await expect(cross(page)).toHaveCount(0);
});

test('An agent replaced while the owner writes to it keeps the text, and the new one has a page of its own', { tag: '@flow' }, async ({ page }) => {
  let generation: string | undefined;
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust({ desktop }) {
      const [portal] = desktop.missions[0].members;
      portal.generation = generation ?? portal.generation;
    },
  });
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  generation = 'f'.repeat(64);
  await poll(page);
  await expect(beside(page)).toContainText('Cette activité a changé');
  await expect(beside(page)).toContainText('Ton brouillon est gardé.');
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Corrige la cause.');
  await expect(atRest(page)).toBeDisabled();
  await name(page).focus();
  await page.keyboard.press('Enter');
  await expect(live(page)).toHaveCount(0);
  await cross(page).click();
  await expect(name(page)).toHaveText('Iris');
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');
  await atRest(page).click();
  await expect(live(page)).toHaveValue('');
  expect(rig.chat.direct).toEqual([]);
});

test('The page that the owner wrote in takes the words of the next question of its agent', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [cause, { ...rule, minutes: 2 }] });
  await atRest(page).click();
  await live(page).fill('Je regarde.');
  await choice(page, 1).check();
  await send(page).click();
  await expect(request(page)).toContainText('Deux agents ont besoin de la même règle');
  await chiefAtRest(page).click();
  await expect(texts(page)).toHaveText([cause.text]);
  await awake(page);
  await choice(page, 1).check();
  await send(page).click();
  await expect(request(page)).toHaveCount(0);
  await expect(name(page)).toHaveText('Reparer la ci');

  rig.asks.push({ ...place, id: 'again', of: 't0' });
  await poll(page);
  await expect(texts(page)).toHaveText([place.text]);
  await expect(cross(page)).toBeVisible();
  await name(page).focus();
  await page.keyboard.press('2');
  await expect(choice(page, 2)).toBeChecked();
});

test('A text being written to the one that asks keeps its page after the answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [cause, rule] });
  await expect(choice(page, 1)).toBeVisible();
  await opens(page, 'Oscar', 'Droits des invites');
  await expect(cross(page), 'the subject at rest, opened by its name').toHaveCount(0);
  await atRest(page).click();
  await live(page).fill('Et pour un lien partagé ?');
  await choice(page, 1).check();
  await send(page).click();
  await expect(request(page)).toContainText('On corrige la cause de la panne');
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(live(page)).toHaveValue('Et pour un lien partagé ?');
  await cross(page).click();
  await expect(name(page)).toHaveText('Reparer la ci');

  await opens(page, 'Oscar', 'Droits des invites');
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Et pour un lien partagé ?');
  rig.asks.push({ ...rule, id: 'again' });
  await poll(page);
  await awake(page);
  await first(page, 'Droits des invites');
  await expect(choice(page, 1)).toBeVisible();
  await opens(page, 'Oscar', 'Droits des invites');
  await expect(cross(page)).toHaveCount(0);
});

test('An agent that the owner writes to keeps its field alive when its name is chosen again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  let session = 'one';
  await day(page, {
    ...morning(),
    asks: [cause, rule],
    adjust: ({ desktop }) => (desktop.missions[2].members[0].session = session),
  });
  await every(page);
  const again = async (agent: string, text: string) => {
    await subjects(page).getByRole('button', { name: new RegExp('^' + agent) }).click();
    await expect(name(page)).toBeFocused();
    await expect(live(page), agent).toHaveValue(text);
    await expect(chief(page)).toHaveCount(0);
  };
  const writes = async (agent: string, text: string) => {
    await atRest(page).click();
    await live(page).fill(text);
    await again(agent, text);
  };
  await writes('Oscar', 'Et pour un lien partagé ?');
  await choice(page, 1).check();
  await send(page).click();
  await expect(request(page)).toContainText('On corrige la cause de la panne');
  await again('Oscar', 'Et pour un lien partagé ?');
  await expect(cross(page), 'another subject is at rest now').toBeVisible();

  await opens(page, 'Nora');
  await expect(chief(page), 'the name of another agent').toHaveCount(1);
  await writes('Nora', 'Montre-moi les filtres.');
  session = 'two';
  await poll(page);
  await expect(beside(page)).toContainText('Cette activité a changé');
  await again('Nora', 'Montre-moi les filtres.');
  await cross(page).click();
  await headline(page).focus();
  await answers(page);
  await expect(request(page)).toHaveCount(0);
  await writes('Iris', 'Relance la CI.');
});

test('Enter on the title of a column writes in its field, at rest or alive', { tag: '@flow' }, async ({ page }) => {
  const { chat, calls } = await day(page, morning());
  await expect(headline(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(chief(page)).toBeFocused();
  await page.keyboard.type('Un point ');
  await page.keyboard.press('Escape');
  await expect(headline(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await page.keyboard.type('ce soir.');
  await expect(chief(page)).toHaveValue('Un point ce soir.');

  await name(page).focus();
  for (const text of ['Corrige ', 'la cause.']) {
    await page.keyboard.press('Enter');
    await expect(live(page)).toBeFocused();
    await page.keyboard.type(text);
    await page.keyboard.press('Escape');
    await expect(name(page)).toBeFocused();
  }
  await expect(live(page)).toHaveValue('Corrige la cause.');
  for (const [title, field] of [[name(page), live(page)], [headline(page), chief(page)]]) {
    await title.focus();
    for (let i = 0; i < 3; i++) await page.keyboard.down('Enter');
    await page.keyboard.up('Enter');
    await expect(field).toBeFocused();
  }
  await expect(live(page)).toHaveCount(0);
  await expect(chief(page)).toHaveValue('Un point ce soir.');
  /** A message that left would be on its way before this reading, asked later, comes back. */
  calls.length = 0;
  await poll(page);
  await expect.poll(() => calls.length).toBeGreaterThan(0);
  expect([...chat.direct, ...chat.turns], 'the key is held, nothing leaves').toEqual([]);
});

test('One field is live, and each text goes to the one it was written for', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  const sent = () => rig.chat.direct.map(({ thread, message }) => [thread, message]);
  await chief(page).fill('Fais-moi un point ce soir.');
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');
  await atRest(page).click();
  await expect(live(page)).toBeFocused();
  await expect(chief(page)).toHaveCount(0);
  await expect(chiefAtRest(page)).toHaveAccessibleName('Message à Fleet : Fais-moi un point ce soir.');
  await live(page).fill('Corrige la cause.');

  await chiefAtRest(page).click();
  await expect(chief(page)).toBeFocused();
  await expect(chief(page)).toHaveValue('Fais-moi un point ce soir.');
  await expect(live(page)).toHaveCount(0);
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Corrige la cause.');

  await opens(page, 'Nora');
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');
  await expect(chief(page)).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(live(page)).toBeFocused();
  await expect(live(page)).toHaveValue('');
  await page.keyboard.type('Montre-moi les filtres.');
  await page.keyboard.press('Enter');
  await expect.poll(sent).toEqual([['t2', 'Montre-moi les filtres.']]);

  await cross(page).click();
  await expect(name(page)).toHaveText('Reparer la ci');
  await atRest(page).click();
  await expect(live(page)).toHaveValue('Corrige la cause.');
  await page.keyboard.press('Enter');
  await expect.poll(sent).toEqual([
    ['t2', 'Montre-moi les filtres.'],
    ['t0', 'Corrige la cause.'],
  ]);

  await headline(page).focus();
  await page.keyboard.press('Enter');
  await expect(chief(page)).toBeFocused();
  await name(page).focus();
  await page.keyboard.press('Enter');
  await expect(live(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await page.keyboard.press('/');
  await expect(chief(page)).toBeFocused();
  expect(rig.chat.turns).toHaveLength(0);
  await page.keyboard.press('Enter');
  await expect.poll(() => rig.chat.turns.map(({ message }) => message)).toEqual(['Fais-moi un point ce soir.']);
  expect(sent()).toHaveLength(2);
});

test('A message leaves before the thread of its agent is read, and stays in the field when it is refused', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  await chiefAtRest(page).click();
  const history = rig.holdRequest('agent-history');
  const message = rig.holdRequest('agent-message');
  await atRest(page).click();
  await expect.poll(history.waiting).toBe(true);
  await page.keyboard.press('Enter');
  await expect.poll(message.waiting).toBe(true);
  message.release('rejected');
  await expect(beside(page)).toContainText('Envoi refusé. Vérifie le destinataire.');
  await expect(live(page)).toHaveValue('Corrige la cause.');
  await page.keyboard.press('Enter');
  await expect(live(page)).toHaveValue('');
  await expect.poll(() => rig.chat.direct.map(({ thread, message }) => [thread, message])).toEqual([['t0', 'Corrige la cause.']]);
});

test('A text that this device refuses to keep stays in the field of its agent', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const { setItem } = Storage.prototype;
    Storage.prototype.setItem = function (key, value) {
      if (/:agent:.*:draft$/.test(key)) throw new DOMException('full', 'QuotaExceededError');
      setItem.call(this, key, value);
    };
  });
  await day(page, morning());
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  await expect(beside(page).getByText('Brouillon en mémoire uniquement.')).toBeVisible();
  await chiefAtRest(page).click();
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Corrige la cause.');
  await opens(page, 'Nora');
  await atRest(page).click();
  await expect(live(page), 'each agent has its own').toHaveValue('');
  await cross(page).click();
  await atRest(page).click();
  await expect(live(page)).toHaveValue('Corrige la cause.');
  await expect(beside(page).getByText('Brouillon en mémoire uniquement.')).toBeVisible();
  await live(page).fill('');
  await chiefAtRest(page).click();
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');
});

test('A file dropped on the column of the Chief brings its field alive, unless it cannot take one', { tag: '@flow' }, async ({ page }) => {
  let ready = true;
  await day(page, {
    ...morning(),
    adjust: ({ desktop }) => {
      if (!ready) desktop.messageCapability = { version: 2, available: false, reason: 'isolationUnverified' };
    },
  });
  const overlay = page.locator('[data-part=drop-overlay]');
  const files = page.locator('[data-part=attachment-chip]');
  const drag = (type: 'dragenter' | 'drop') =>
    headline(page).evaluate((el, type) => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File(['À lire'], 'notes.txt', { type: 'text/plain' }));
      el.dispatchEvent(new DragEvent(type, { bubbles: true, cancelable: true, dataTransfer }));
    }, type);
  await chief(page).fill('Fais-moi un point ce soir.');
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  const takes = page.locator('input[type=file]');
  ready = false;
  await poll(page);
  await expect(takes).toBeDisabled();
  await drag('dragenter');
  await drag('drop');
  await page.clock.runFor(1000);
  await expect(overlay).toHaveCount(0);
  await expect(live(page)).toBeFocused();
  await expect(chief(page)).toHaveCount(0);

  ready = true;
  await poll(page);
  await expect(takes).toBeEnabled();
  await drag('dragenter');
  await expect(overlay).toBeVisible();
  await expect(live(page), 'the file is not dropped yet').toBeFocused();
  await drag('drop');
  await expect(files).toHaveText(/^notes\.txt/);
  await expect(overlay).toHaveCount(0);
  await expect(chief(page)).toBeFocused();
  await expect(chief(page)).toHaveValue('Fais-moi un point ce soir.');
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Corrige la cause.');
});

test('Escape leaves one thing at a time, and keeps what was picked and written', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await day(page, morning());
  await expect(choice(page, 1)).toBeVisible();
  await page.keyboard.press('1');
  await every(page);
  const row = subjects(page).getByRole('button', { name: /^Nora/ });
  await row.focus();
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Nora');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(live(page)).toBeFocused();
  await page.keyboard.type('Tu as besoin de moi ?');
  await page.keyboard.press('Escape');
  await expect(name(page)).toBeFocused();
  await expect(name(page)).toHaveText('Nora');
  await expect(live(page)).toHaveValue('Tu as besoin de moi ?');
  await page.keyboard.press('Escape');
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(row).toBeFocused();
  await expect(chief(page)).toHaveCount(1);

  await name(page).focus();
  await page.keyboard.press('Escape');
  await expect(subjects(page), 'the list was opened before').toHaveCount(0);
  await name(page).focus();
  await page.keyboard.press('Escape');
  await expect(today(page), 'nothing is left to close').toHaveAttribute('aria-current', 'page');
  await page.keyboard.press('f');
  await expect(name(page), 'the subject at rest cannot be closed').toHaveText('Reparer la ci');
  await expect(choice(page, 1)).toBeChecked();
  await opens(page, 'Nora');
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Tu as besoin de moi ?');
});

test('The window goes from 2560 to 900 px and back, and keeps the drafts, the places and the focus', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1100 });
  const rig = await day(page, { ...afternoon(), prepare: (chat) => seedMessages(chat, 40) });
  says(rig, 't2', steps, now - 30_000);
  await chief(page).fill('Un message au Chief,\nsur deux lignes');
  const main = page.getByRole('main');
  await every(page);
  const rows = subjects(page).locator('.scroller');
  // Several lines of the first message show: the widths in between can move the text by one.
  await main.evaluate((el) => (el.scrollTop = 640));
  await rows.evaluate((el) => (el.scrollTop = 200));
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Étape 60');
  await atRest(page).click();
  await live(page).fill('Un message à Nora');
  await live(page).evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(3, 10));
  const kept = async () => ({
    chief: await page.locator('[data-part=composer] textarea').inputValue(),
    agent: await live(page).inputValue(),
    caret: await live(page).evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd, el === document.activeElement]),
    /** The first message that shows. */
    conversation: await main.evaluate((el) => {
      const { top } = el.getBoundingClientRect();
      return [...el.querySelectorAll('[data-part=message]')].findIndex((one) => one.getBoundingClientRect().bottom > top + 8);
    }),
    list: (await scroll(rows)).top,
    name: await name(page).innerText(),
  });
  const before = await kept();
  expect(before).toEqual({
    chief: 'Un message au Chief,\nsur deux lignes',
    agent: 'Un message à Nora',
    caret: [3, 10, true],
    conversation: 3,
    list: 200,
    name: 'Nora',
  });

  for (const width of [1512, 1199, 900]) {
    await page.setViewportSize({ width, height: 944 });
    await expect(name(page), 'what was opened last stays in view').toHaveText('Nora');
    await expect(live(page)).toHaveValue('Un message à Nora');
    await expect(live(page)).toBeFocused();
    await expect(live(page)).toBeInViewport({ ratio: 1 });
  }
  await expect(headline(page)).not.toBeInViewport();
  await page.setViewportSize({ width: 1512, height: 944 });
  await page.setViewportSize({ width: 2560, height: 1100 });
  await expect(headline(page)).toBeInViewport();
  await expect.poll(kept).toEqual(before);

  await cross(page).click();
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(chief(page)).toHaveValue('Un message au Chief,\nsur deux lignes');
});

test('A field is as high as its text when its column gets narrower, then wider', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await day(page, { ...morning(), prepare: (chat) => seedMessages(chat, 12) });
  const draft = 'Montre-moi la liste des membres que voit un invité, puis celle du partage d’un dossier. '.repeat(3);
  await request(page).getByRole('button', { name: 'Autre réponse' }).click();
  await request(page).getByRole('textbox').fill(draft);
  await chief(page).fill(draft);
  await atRest(page).click();
  await live(page).fill(draft);
  const fields = page.locator('[data-part=opening] textarea, [data-part=composer] textarea, #side-pane textarea');
  const sizes = () => fields.evaluateAll((all) => all.map((el) => ({ height: el.clientHeight, hidden: el.scrollHeight - el.clientHeight })));
  const wide = await sizes();
  expect(wide.map(({ hidden }) => hidden)).toEqual([0, 0, 0]);
  await page.setViewportSize({ width: 1280, height: 1440 });
  await expect.poll(async () => (await sizes()).map(({ hidden }) => hidden)).toEqual([0, 0, 0]);
  for (const [i, { height }] of (await sizes()).entries()) expect(height).toBeGreaterThan(wide[i].height);
  await page.setViewportSize({ width: 2560, height: 1440 });
  await expect.poll(sizes).toEqual(wide);
});

test('The focus goes to the page that covers the conversation, and back when both show', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await opens(page, 'Nora');
  await choice(page, 2).focus();
  await page.setViewportSize({ width: 900, height: 944 });
  await expect(name(page)).toBeFocused();
  await page.setViewportSize({ width: 1512, height: 944 });
  await expect(choice(page, 2)).toBeFocused();
});

for (const [what, from, to] of [
  ['Détails', 1512, 900],
  ['Écrire à l’agent', 1512, 900],
  ['Lu', 2560, 1512],
] as const)
  test(`« ${what} » leaves its focus to the conversation when ${to} px have no room for its column`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: from, height: 944 });
    await day(page, { ...morning(), asks: [], prepare: (chat) => seedMessages(chat, 40) });
    const read = page.locator('[data-part=message]').filter({ hasText: 'Tour 26' });
    await expect(read).toBeAttached();
    await page.getByRole('main').evaluate((el) => (el.scrollTop = 700));
    await expect(read).toBeInViewport();
    const held = page.locator('#side-pane, #list-pane').getByRole('button', { name: new RegExp('^' + what) });
    await held.focus();
    await page.setViewportSize({ width: to, height: 944 });
    await expect(held).toBeHidden();
    await expect(headline(page)).toBeFocused();
    await expect(read, 'what was read stays in view').toBeInViewport();

    await page.setViewportSize({ width: from, height: 944 });
    await afterWorkspaceResize(page);
    await held.focus();
    await held.evaluate((el: HTMLElement) => el.blur());
    await page.setViewportSize({ width: to, height: 944 });
    await expect(headline(page), 'the browser took it from the hidden column first').toBeFocused();
  });

test('What was read keeps its place when the focus comes as its column takes another width', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 944 });
  await day(page, { ...morning(), asks: [], prepare: (chat) => seedMessages(chat, 40) });
  const main = page.getByRole('main');
  const read = page.locator('[data-part=message]').filter({ hasText: 'Tour 26' });
  await expect(read).toBeAttached();
  // The other column is still there for a frame: the conversation is narrow, then as wide as the window.
  await main.evaluate((el) => (el.style.maxWidth = '446px'));
  await afterWorkspaceResize(page);
  // Its first line is the first one that shows: that one holds the view.
  await scrolls(main, await read.evaluate((el) => el.closest('main')!.scrollTop + el.getBoundingClientRect().top - el.closest('main')!.getBoundingClientRect().top));
  const top = () => read.evaluate((el) => el.getBoundingClientRect().top);
  const before = await top();
  await main.evaluate((el) => {
    (document.activeElement as HTMLElement).blur();
    el.style.maxWidth = '';
    document.querySelector<HTMLElement>('[data-part=opening] h1')!.focus({ preventScroll: true });
  });
  await afterWorkspaceResize(page);
  expect(Math.abs((await top()) - before), 'less than a line').toBeLessThan(24);
});

test('What was read keeps its place when a reply comes as the window takes another size', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await day(page, { ...morning(), asks: [], prepare: (chat) => seedMessages(chat, 40) });
  const read = page.locator('[data-part=message]').filter({ hasText: 'Tour 26' });
  await expect(read).toBeAttached();
  await scrolls(page.getByRole('main'), 700);
  await expect(read).toBeInViewport();
  await page.locator('[data-part=message]').last().evaluate((el) => addEventListener('resize', () => el.append(' Encore une ligne.')));
  for (const width of [900, 1512, 900]) {
    await page.setViewportSize({ width, height: 944 });
    await afterWorkspaceResize(page);
    await expect(read, `${width} px`).toBeInViewport();
  }
});

test('The session at rest is read once, then when it moved, and the one that is opened every 2 s', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await day(page, { ...morning(), asks: [] });
  await page.clock.pauseAt(now + 20_000);
  const text = beside(page).getByText('La CI casse au même endroit après deux relances.');
  await expect(text).toBeVisible();
  const at = await text.boundingBox();
  await poll(page);
  await page.clock.runFor(12_000);
  expect(reads(rig)).toEqual(['t0']);

  says(rig, 't0', 'Tests verts.', now - 1000);
  await page.clock.runFor(12_000);
  expect(reads(rig), 'nothing says that it moved').toEqual(['t0']);
  rig.subjects[0].note = 'Tests verts';
  await poll(page);
  await expect(beside(page)).toContainText('Tests verts.');
  expect(await text.boundingBox(), 'the words being read stay in their place').toEqual(at);
  expect(reads(rig)).toEqual(['t0', 't0']);

  rig.calls.length = 0;
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Les filtres sont faits.');
  for (let i = 1; i < 4; i++) {
    await page.clock.runFor(2000);
    await expect.poll(() => reads(rig)).toEqual(Array(i + 1).fill('t2'));
  }
  await page.keyboard.press('r');
  await expect(page.locator('nav [aria-current]')).toHaveAccessibleName(/^Reviews/);
  rig.calls.length = 0;
  await page.clock.runFor(6000);
  expect(reads(rig), 'another space hides it').toEqual([]);
  await page.keyboard.press('f');
  await expect(name(page)).toHaveText('Nora');
  rig.calls.length = 0;
  await cross(page).click();
  await expect(name(page)).toHaveText('Iris');
  await page.clock.runFor(12_000);
  expect(reads(rig), 'once, as its page shows again').toEqual(['t0']);

  rig.calls.length = 0;
  await page.setViewportSize({ width: 900, height: 944 });
  await expect(beside(page)).toHaveCount(0);
  await poll(page);
  await page.clock.runFor(12_000);
  expect(reads(rig), 'one page, where it does not show').toEqual([]);
});

test('A discussion that another space hides is not read, and is read again once Fleet is back', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Les filtres sont faits.');
  await page.clock.pauseAt(now + 60_000);
  const read = () => rig.calls.filter((call) => call['agent-stream'] ?? call['agent-history']).length;
  for (const [key, space] of [['p', 'Mes PR'], ['r', 'Reviews']]) {
    await page.keyboard.press(key);
    await expect(page.locator('nav [aria-current]')).toHaveAccessibleName(new RegExp('^' + space));
    await expect
      .poll(async () => {
        const before = read();
        await page.waitForTimeout(100);
        return read() - before;
      }, 'what was being read has come')
      .toBe(0);
    rig.calls.length = 0;
    await page.clock.runFor(10_000);
    expect(read(), space).toBe(0);
    says(rig, 't2', `Dit pendant que tu lisais ${space}.`, now);
    await page.keyboard.press('f');
    await expect(beside(page), 'at once').toContainText(`Dit pendant que tu lisais ${space}.`);
    expect(reads(rig)).toEqual(['t2']);
  }
});

test('A field that has left with its page is no longer followed', { tag: '@flow' }, async ({ page }) => {
  await page.addInitScript(() => {
    const followed = new Set<Element>();
    const { observe, unobserve } = ResizeObserver.prototype;
    ResizeObserver.prototype.observe = function (el, options) {
      if (el instanceof HTMLTextAreaElement) followed.add(el);
      return observe.call(this, el, options);
    };
    ResizeObserver.prototype.unobserve = function (el) {
      followed.delete(el);
      return unobserve.call(this, el);
    };
    Object.assign(window, { followed });
  });
  await day(page, { ...morning(), asks: [] });
  const followed = () =>
    page.evaluate(() => [...(window as unknown as { followed: Set<Element> }).followed].map((el) => el.isConnected));
  for (const agent of ['Nora', 'Oscar']) {
    await opens(page, agent);
    await atRest(page).click();
    await expect(live(page)).toBeFocused();
    await expect.poll(followed).toContain(true);
    await cross(page).click();
    await expect(live(page)).toHaveCount(0);
    await expect.poll(followed, 'the field of its page is let go').not.toContain(false);
  }
});

test('A late answer never shows under the name of another agent', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  // The words of Nora are the newest: under those of another agent they would show.
  const subjects = morning().subjects.map((one) => (one.id === 't2' ? { ...one, saidAgo: 1 } : one));
  const rig = await day(page, { ...morning(), subjects, asks: [] });
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  const { handle } = rig.chat;
  const late: (() => void)[] = [];
  rig.chat.handle = (q) =>
    q['agent-stream']?.target.thread === 't2' ? (new Promise((done) => late.push(() => done(handle(q)))) as never) : handle(q);
  await opens(page, 'Nora');
  await expect.poll(() => late.length).toBe(1);
  await expect(beside(page)).toContainText('Chargement…');
  await expect(beside(page)).not.toContainText('La CI casse');
  await opens(page, 'Oscar');
  await expect(beside(page)).toContainText('Je compare la page des membres');
  late[0]();
  await page.clock.runFor(2000);
  await expect.poll(() => reads(rig).slice(-2)).toEqual(['t2', 't1']);
  // Its answer left before this frame was asked for: by then the window has it, and has drawn.
  await afterWorkspaceResize(page);
  await expect(beside(page)).toContainText('Je compare la page des membres');
  await expect(beside(page)).not.toContainText('Les filtres sont faits');
});

test('A session that cannot be read says so and can be read again, and an outage is said over the field', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  await atRest(page).click();
  await live(page).fill('Je finis ma phrase');
  await chiefAtRest(page).click();

  const held = rig.holdRequest('agent-stream');
  rig.subjects[0].note = 'Reprise';
  await poll(page);
  await expect.poll(held.calls).toBe(1);
  held.release('timeout');
  await expect(beside(page).getByRole('status')).toContainText('Son dernier message n’a pas pu être lu.');
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  says(rig, 't0', 'Lu au second essai.', now - 1000);
  const again = rig.holdRequest('agent-stream');
  await beside(page).getByRole('button', { name: 'Réessayer' }).press('Enter');
  await expect(name(page)).toBeFocused();
  await expect(beside(page).getByRole('button', { name: 'Réessayer' }), 'while it is read again').toHaveCount(0);
  await expect.poll(again.calls).toBe(1);
  const lines = rig.chat.stream.filter(({ thread }) => thread === 't0');
  again.release({ version: 1, lines, more: false, matched: true, partial: false });
  await expect(beside(page)).toContainText('Lu au second essai.');
  await expect(beside(page).getByRole('status')).toHaveCount(0);

  rig.state.offline = true;
  await poll(page);
  const foot = beside(page).locator('.foot');
  await expect(foot).toContainText('Hors connexion · Discussion suspendue. Ton brouillon est gardé.');
  rig.state.offline = false;
  rig.options.failure = 'timeout';
  await poll(page);
  await expect(foot).toContainText('Fleet ne répond pas · Discussion suspendue. Ton brouillon est gardé.');
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Je finis ma phrase');
  await expect(beside(page)).toContainText('Lu au second essai.');
  await atRest(page).click();
  await page.keyboard.type(' sans attendre.');
  await page.keyboard.press('Enter');
  await expect(live(page), 'nothing leaves').toHaveValue('Je finis ma phrase sans attendre.');
  await expect(foot).toContainText('Discussion suspendue');
  await chiefAtRest(page).click();

  rig.calls.length = 0;
  says(rig, 't0', 'La connexion est revenue.', now - 500);
  rig.options.failure = '';
  await page.clock.runFor(12_000);
  await expect(beside(page)).toContainText('La connexion est revenue.');
  await expect(foot).not.toContainText('Discussion suspendue');
  await expect(atRest(page)).toBeVisible();
  expect(reads(rig)).toEqual(['t0']);
});

test('At rest too, messages to an agent that cannot be read say so, and can be read again', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  await atRest(page).click();
  await live(page).fill('Relance la CI.');
  await page.keyboard.press('Enter');
  await expect(beside(page)).toContainText('En file');
  await chiefAtRest(page).click();
  await expect(atRest(page)).toBeVisible();

  const held = rig.holdRequest('agent-history');
  Object.assign(rig.chat.direct[0], { received: now + 500, answered: now + 1000, reply: 'C’est relancé.' });
  rig.subjects[0].note = 'Reprise';
  await poll(page);
  await expect.poll(held.calls).toBe(1);
  held.release('timeout');
  const again = beside(page).getByRole('button', { name: 'Réessayer' });
  await expect(beside(page)).toContainText('Son dernier message n’a pas pu être lu.');
  await expect(beside(page), 'what was read stays').toContainText('La CI casse au même endroit');
  await expect(beside(page)).not.toContainText('C’est relancé.');
  await again.press('Enter');
  await expect(name(page)).toBeFocused();
  await expect(beside(page)).toContainText('C’est relancé.');
  await expect(again).toHaveCount(0);

  await atRest(page).click();
  const late = rig.holdRequest('agent-history');
  await expect.poll(late.calls).toBe(1);
  /** No other reading comes by itself. */
  await page.clock.pauseAt(now + 120_000);
  late.release('timeout');
  await expect(beside(page).locator('.foot')).toContainText('Lecture du fil privé impossible.');
  await expect(again, 'said once').toHaveCount(0);

  rig.chat.direct[0].reply = 'La CI passe.';
  await chiefAtRest(page).click();
  await again.click();
  await expect(beside(page), 'it had been read whole before').toContainText('La CI passe.');
  await expect(again).toHaveCount(0);
});

test('« Réessayer » reads the messages before when they are what could not be read', { tag: '@flow' }, async ({ page }) => {
  const start = { thread: 't0', id: 'start', source: 'agent' as const, at: now - 3_600_000, text: 'Je commence par les journaux.' };
  const typed = Array.from({ length: 60 }, (_, i) => ({ thread: 't0', id: 'typed-' + i, source: 'terminal' as const, at: now - 3_000_000 + i, text: 'Continue.' }));
  const rig = await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.unshift(start, ...typed) });
  await fold(page).click();
  const held = rig.holdRequest('agent-stream');
  await beside(page).getByRole('button', { name: 'Messages précédents' }).click();
  await expect.poll(held.calls).toBe(1);
  held.release('timeout');
  const failed = beside(page).getByRole('status');
  await expect(failed).toContainText('Les messages précédents n’ont pas pu être lus.');
  await expect(beside(page)).not.toContainText(start.text);
  await failed.getByRole('button', { name: 'Réessayer' }).click();
  await expect(beside(page)).toContainText(start.text);
  await expect(failed).toHaveCount(0);
});

test('At rest, what comes while the messages before are read is read after them', { tag: '@flow' }, async ({ page }) => {
  const typed = Array.from({ length: 61 }, (_, i) => ({ thread: 't0', id: 'typed-' + i, source: 'terminal' as const, at: now - 3_000_000 + i, text: 'Continue.' }));
  const rig = await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.unshift(...typed) });
  await fold(page).click();
  const held = rig.holdRequest('agent-stream');
  await beside(page).getByRole('button', { name: 'Messages précédents' }).click();
  await expect.poll(held.calls).toBe(1);
  rig.subjects[0].note = 'Reprise';
  says(rig, 't0', 'La CI passe.');
  await poll(page);
  await expect.poll(held.calls).toBe(2);
  held.release({ version: 1, lines: typed.slice(0, 2), more: false, matched: true, partial: false });
  await expect(beside(page)).toContainText('La CI passe.');
});

test('A session that goes further back than what was read does not say that its agent said nothing', { tag: '@flow' }, async ({ page }) => {
  const typed = Array.from({ length: 60 }, (_, i) => ({ thread: 't0', id: 'typed-' + i, source: 'terminal' as const, at: now - 60_000 + i, text: 'Continue.' }));
  await day(page, {
    subjects: [portal, guests, { ...search, said: undefined }],
    prepare: (chat) => chat.stream.push(...typed),
  });
  await expect(beside(page)).toContainText('Aucun message récent de l’agent.');
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Aucun message de l’agent pour le moment.');
});

test('Work that came after the only words of an agent folds too, and opens under them', { tag: '@flow' }, async ({ page }) => {
  const typed = { thread: 't0', id: 'typed', source: 'terminal' as const, at: now - 300_000, text: 'Relance le job.' };
  await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.push(typed) });
  await expect(texts(page)).toHaveText([portal.said!]);
  await expect(fold(page)).toHaveText('Travail depuis 08:33');
  await expect(beside(page)).not.toContainText(typed.text);
  await fold(page).click();
  await expect(beside(page).getByText(typed.text)).toBeVisible();
});

test('A host that does not give the sessions says so, not that the agent said nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [], adjust: ({ desktop }) => (desktop.agentStream = false) });
  await expect(beside(page)).toContainText('Seuls les messages directs sont disponibles sur cet hôte.');
  await opens(page, 'Nora');
  await page.clock.runFor(4000);
  await expect(beside(page)).toContainText('Seuls les messages directs sont disponibles sur cet hôte.');
  expect(reads(rig)).toEqual([]);
});

for (const [what, held, title, said] of [
  ['has the page of its agent, found by its name', true, 'Oscar', guests.said!],
  ['leaves the subject at rest when nothing says who it is about', false, 'Iris', portal.said!],
] as const)
  test(`A report that cannot be read ${what}`, { tag: '@flow' }, async ({ page }) => {
    const reason = 'It has not answered for an hour.';
    const report = `Watchdog: droits-des-invites (t1) needs attention. ${reason} Inspect its task and current session before deciding how to continue.`;
    await day(page, {
      ...morning(),
      asks: [{ id: 'report', of: 't1', text: report }],
      adjust: ({ desktop }) => (desktop.missions = desktop.missions.filter(({ id }) => held || id !== 'thread:t1')),
      prepare: (chat) => (chat.decisions.handle = () => 'rejected'),
    });
    await expect(request(page)).toContainText('Lecture impossible.');
    await expect(name(page)).toHaveText(title);
    await expect(texts(page)).toHaveText([said]);
  });

test('An agent put to sleep while it asks has its page, and keeps it once nothing else is there', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await day(page, { ...morning(), subjects: [{ ...portal, state: 'sleeping' }, guests, search] });
  await every(page);
  await expect(subjects(page).getByRole('button', { name: /^Oscar/ })).toBeVisible();
  await expect(subjects(page).getByRole('list', { name: 'À toi' }).getByRole('button').first()).toHaveText(/^Iris/);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await beside(page).getByRole('button', { name: 'Détails' }).click();
  await expect(page.getByRole('dialog', { name: 'État et liens' })).toContainText('En veille');
  await page.keyboard.press('Escape');
  await atRest(page).click();
  await expect(live(page)).toBeFocused();

  rig.asks.length = 0;
  rig.subjects.splice(1);
  await page.reload();
  await expect(name(page)).toHaveText('Iris');
  await expect(beside(page).locator('[data-part=head]')).toContainText('En veille');
});

for (const width of [1512, 900])
  test(`An outage leaves the field at ${width} px to go on, and says why nothing leaves`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 944 });
    const rig = await day(page, morning());
    await opens(page, 'Nora');
    if (width > 1200) await page.keyboard.press('Enter');
    await live(page).fill('Montre-moi ');
    rig.state.offline = true;
    await poll(page);
    await expect(beside(page)).toContainText('Discussion suspendue');
    await expect(live(page)).toBeFocused();
    await expect(chief(page), 'the other field stays at rest').toHaveCount(0);
    await expect(beside(page).getByRole('button', { name: /^Envoyer à/ })).toBeDisabled();
    await page.keyboard.type('les ');
    rig.state.offline = false;
    await poll(page);
    await expect(beside(page)).not.toContainText('Discussion suspendue');
    await page.keyboard.type('filtres.');
    await expect(live(page)).toHaveValue('Montre-moi les filtres.');
  });

test('A message to Fleet that is taken back has the next letter, even when the owner was writing to an agent', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  const { handle } = rig.chat;
  rig.chat.handle = (q) => (q.message ? 'timeout' : handle(q));
  await chief(page).fill('Classe le dossier.');
  await chief(page).press('Enter');
  await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
  await opens(page, 'Nora');
  await atRest(page).click();
  await expect(live(page)).toBeFocused();
  await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await page.getByRole('button', { name: 'Reprendre le brouillon' }).click();
  await expect(chief(page)).toBeFocused();
  await page.keyboard.type(' Merci.');
  await expect(chief(page)).toHaveValue('Classe le dossier. Merci.');
});

test('The field that the owner writes in stays alive when an outage ends', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  rig.state.offline = true;
  await poll(page);
  await expect(beside(page)).toContainText('Discussion suspendue');
  await chiefAtRest(page).click();
  await expect(chief(page)).toBeFocused();
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Corrige la cause.');
  await page.keyboard.type('Fais-moi ');
  rig.state.offline = false;
  await poll(page);
  await expect(beside(page)).not.toContainText('Discussion suspendue');
  await page.keyboard.type('un point.');
  await expect(chief(page)).toHaveValue('Fais-moi un point.');
  await expect(live(page)).toHaveCount(0);
});

for (const [width, height] of [
  [1512, 944],
  [2560, 1440],
])
  test(`Both images are whole beside the answers at ${width} px, at one scale, the recommended one first`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const images = await renders(page);
    const text = 'On met les filtres au-dessus de la liste, ou à gauche ?';
    const rig = await day(page, { ...morning(), asks: [{ ...place, text, renders: images, recommended: 'k1' }] });
    const shown = beside(page).getByRole('region', { name: 'Images de la question' });
    await expect(shown.getByRole('heading')).toHaveText(['À gauche de la liste', 'Au-dessus de la liste']);
    await expect(shown.locator('img').first()).toHaveAttribute('src', 'data:image/png;base64,' + images[1].png);
    for (const image of await shown.locator('img').all()) await expect(image).toBeInViewport({ ratio: 1 });
    const scales = await shown.locator('img').evaluateAll((all) =>
      all.map((el) => {
        const { naturalWidth, naturalHeight } = el as HTMLImageElement;
        const box = el.getBoundingClientRect();
        return [box.width / naturalWidth, box.height / naturalHeight];
      }),
    );
    expect(scales).toHaveLength(2);
    for (const scale of scales.flat()) expect(scale / scales[0][0]).toBeCloseTo(1, 2);
    await expect(request(page).locator('img')).toHaveCount(0);
    await expect(request(page)).toContainText('Tous les filtres restent visibles.');
    await expect(why(page)).toHaveCount(0);
    await shown.getByRole('button', { name: 'Agrandir · Au-dessus de la liste' }).click();
    await expect(page.getByRole('dialog', { name: 'Au-dessus de la liste' }).getByRole('img')).toBeVisible();
    await page.keyboard.press('Escape');

    await page.setViewportSize({ width: 900, height: 944 });
    await expect(request(page).locator('img'), 'on one page, each one over its choice').toHaveCount(2);
    await page.setViewportSize({ width, height });
    await expect(shown.locator('img')).toHaveCount(2);
    await opens(page, 'Atlas');
    await expect(why(page)).toBeVisible();

    const damaged = images.map((one, i) => (i ? one : { ...one, digest: '0'.repeat(64) }));
    rig.asks.push({ ...cause, minutes: 1, renders: damaged });
    await poll(page);
    await first(page, 'Reparer la ci');
    await expect(name(page)).toHaveText('Reparer la ci');
    await expect(choice(page, 2)).toBeVisible();
    // The app has had the time to check and to decode both.
    await page.evaluate(async (all) => {
      for (const png of all) {
        await crypto.subtle.digest('SHA-256', new TextEncoder().encode(png));
        await Object.assign(new Image(), { src: 'data:image/png;base64,' + png }).decode();
      }
    }, images.map(({ png }) => png));
    await afterWorkspaceResize(page);
    await expect(page.locator('main img, #side-pane img').filter({ visible: true })).toHaveCount(0);
  });

for (const [width, height] of [
  [1512, 944],
  [2560, 1440],
])
  test(`A question keeps its images in their place at ${width} px after its answer, until its agent asks again`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await day(page, {
      ...morning(),
      asks: [{ ...place, renders: await renders(page) }],
      adjust: ({ needsYou }) => needsYou.questions.items.forEach((one) => (one.actionable = one.id === 'place')),
    });
    const shown = beside(page).getByRole('region', { name: 'Images de la question' });
    await expect(shown.locator('img')).toHaveCount(2);
    await shown.evaluate((el) => el.setAttribute('data-first', ''));
    const kept = beside(page).locator('p').filter({ hasText: place.text }).or(beside(page).locator('[data-first] img'));
    const places = async () => Promise.all((await kept.all()).map((one) => one.boundingBox()));
    const before = await places();
    expect(before).toHaveLength(3);
    await answers(page);
    await expect(request(page)).toHaveCount(0);
    expect(await places()).toEqual(before);

    const reply = 'Compris. Je garde la liste entière.';
    says(rig, 't2', reply, now + 60_000);
    rig.subjects[2].note = 'Reprise';
    await poll(page);
    await expect(texts(page)).toHaveText([place.text, reply]);
    expect(await places()).toEqual(before);
    const { y, height: tall } = before[2]!;
    expect((await texts(page).last().boundingBox())!.y, 'under the images').toBeGreaterThan(y + tall);

    // Its decision cannot be read here: its words come alone.
    rig.asks.push({ ...rule, id: 'again', of: 't2', minutes: -2 });
    await poll(page);
    await expect(texts(page)).toHaveText([rule.text]);
    await expect(shown).toHaveCount(0);
  });

test('The reason is under its question on one page, and « Lire pourquoi » brings it back where it is beside', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 944 });
  await day(page, morning());
  const reason = request(page).getByText('J’ai vérifié que rien d’autre ne casse.');
  await expect(reason).toBeVisible();
  await expect(why(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1512, height: 944 });
  await expect(reason).toHaveCount(0);
  await expect(why(page)).toHaveCount(0);
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');

  await atRest(page).click();
  await expect(cross(page)).toHaveCount(0);
  await expect(beside(page).getByText('J’ai vérifié que rien d’autre ne casse.'), 'its field leaves them their place').toBeVisible();
  await expect(why(page)).toHaveCount(0);
  await opens(page, 'Nora');
  await why(page).click();
  await expect(name(page)).toBeFocused();
  await expect(beside(page).getByText('J’ai vérifié que rien d’autre ne casse.')).toBeVisible();
  await expect(chief(page)).toHaveCount(1);
  await expect(why(page)).toHaveCount(0);
});

/** The words of a text as `inSight` tells them: a sign alone is no word. */
const words = (text: string) => text.match(/\S*[\p{L}\p{N}]\S*/gu)!.join(' ');

for (const [title, today, ask, shown, told, line, apart] of [
  [
    ...['The usual morning', night, cause, 'On corrige la cause de la panne, ou on retire le test ?'],
    ...['Factures en double est en échec, son agent s’en occupe.', 'Factures en double 08:10 CI en échec, son agent s’en occupe'],
    ['deux questions'],
  ],
  [
    ...['The busy afternoon', rush, cause, 'On corrige la cause de la panne, ou on retire le test ?'],
    ...['douze sujets ont fini.', 'Douze ont fini Photo de profil, Notifications par mail et dix autres'],
    ['dix questions', 'Voir les huit autres'],
  ],
  [
    ...['A busy afternoon with a question that no sentence tells', () => rush(rule), rule, 'Deux agents ont besoin de la même règle avant de continuer.'],
    ...['douze sujets ont fini.', 'Douze ont fini Photo de profil, Notifications par mail et dix autres'],
    ['dix questions', 'Voir les huit autres'],
  ],
] as const)
  for (const [width, height, limit] of [
    [1280, 820, 34],
    [1512, 944, 34],
    [2560, 1440, 36],
  ])
    test(`${title} is calm at ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await day(page, { ...today(), prepare: (chat) => seedMessages(chat, 4) });
      await expect(choice(page, 2)).toBeVisible();
      await expect(atRest(page)).toBeVisible();
      await expect(chief(page)).toBeVisible();
      const three = width > 2200;
      await expect(three ? list(page).getByRole('listitem').first() : page.locator('[data-part=return]')).toBeVisible();
      const { bar, columns, clicks, inside, sizes, fields, under } = await inSight(page);

      const labels = ask.options!.map((option) => option.split('\n')[0]);
      for (const text of [shown, ...labels, 'Choisis une réponse']) expect(columns[0], 'the request is counted').toContain(words(text));
      for (const control of [...labels, 'Choisis une réponse', 'Message à Fleet'])
        expect(inside[0].filter((one) => one.startsWith(control)), 'its controls are counted').toHaveLength(1);
      expect(columns[1], 'the whole text beside is counted').toContain(words(ask.text));
      expect(fields).toEqual(['Message à Fleet']);
      expect(columns[three ? 2 : 0], 'what moved is counted').toContain(words(three ? line : told));
      if (!three) expect(columns[2]).toBe('');

      for (const text of columns) expect(text.split(' ').length, text).toBeLessThanOrEqual(125);
      expect(clicks.length, clicks.join(' | ')).toBeLessThanOrEqual(limit);
      const lines = await list(page).getByRole('listitem').getByRole('button').allTextContents();
      expect(inside[2].filter((one) => !lines.includes(one))).toEqual(three ? ['Tous les sujets', ...apart] : []);

      expect(bar).toBeGreaterThanOrEqual(48);
      expect(bar).toBeLessThanOrEqual(56);
      expect(under).toBe(0);
      expect(sizes.length).toBeLessThanOrEqual(4);
      for (const check of [shapes, tinted, faint, unmarked]) expect(await check(page), check.name).toEqual([]);
      expect(await faint(page, 'texts')).toEqual([]);
    });

for (const [title, today, asker] of [
  ['The usual morning', morning, 'Iris'],
  ['The busy afternoon', afternoon, 'Oscar'],
] as const)
  test(`${title} is calm on one page, in the page of a subject and in the lists`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await day(page, { ...today(), prepare: (chat) => seedMessages(chat, 4) });
    const calm = async (what: string) => {
      const { columns, clicks, sizes, fields } = await inSight(page);
      for (const text of columns) expect(text.split(' ').length, `${what}: ${text}`).toBeLessThanOrEqual(125);
      expect(clicks.length, `${what}: ${clicks.join(' | ')}`).toBeLessThanOrEqual(26);
      expect(sizes.length, what).toBeLessThanOrEqual(4);
      for (const check of [shapes, tinted, faint, unmarked]) expect(await check(page), `${what}, ${check.name}`).toEqual([]);
      expect(await faint(page, 'texts'), what).toEqual([]);
      return fields;
    };
    const all = await every(page);
    expect(await calm('every subject')).toEqual([]);
    await all.locator('[data-subject]', { hasText: asker }).first().click();
    await expect(name(page)).toBeFocused();
    expect(await calm('the subject that asks')).toHaveLength(1);
  });

test('With an older daemon the third column holds the return card, which j reaches', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  await day(page, { ...morning(), asks: [], prepare: (chat) => seedMessages(chat, 4) });
  const card = page.locator('[data-part=return]');
  const atWork = page.locator('[data-part=at-work]');
  await expect(card).toHaveCount(1);
  await expect(list(page).locator('[data-part=return]')).toBeVisible();
  await expect(atWork).toBeHidden();
  await page.getByRole('main').focus();
  await page.keyboard.press('j');
  await expect(card.locator('[data-item]')).toBeFocused();

  await page.setViewportSize({ width: 2100, height: 1440 });
  await expect(list(page)).toBeHidden();
  await expect(page.getByRole('main').locator('[data-part=return]')).toBeVisible();
  await expect(card).toHaveCount(1);
  await expect(atWork).toContainText('travaillent');
});

for (const [what, dialogue] of [['has nothing to sum up', true], ['has no conversation', false]] as const)
  test(`The third column lists every subject when an older daemon ${what}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 2560, height: 1440 });
    await day(page, {
      ...morning(),
      adjust: ({ desktop }) => void (desktop.dialogue = dialogue),
      prepare: (chat) => void chat.reads.set('feed', 1200),
    });
    const all = subjects(page);
    await expect(all.getByRole('listitem')).toHaveCount(7);
    await expect(all.getByRole('button', { name: /^Fermer/ }), 'there is nothing to close').toHaveCount(0);
    await expect(headline(page)).toBeFocused();
    await all.getByRole('button', { name: /^Nora/ }).click();
    await expect(name(page)).toHaveText('Nora');
    for (let i = 0; i < 2; i++) await page.keyboard.press('Escape');
    /** The second one has nothing left to close: it goes to the day. */
    await expect(here(page)).toHaveText(/^Aujourd’hui/);
    await page.keyboard.press('f');
    await expect(name(page)).toHaveText('Reparer la ci');
    await expect(all).toBeVisible();

    await page.setViewportSize({ width: 2100, height: 1440 });
    await expect(all).toHaveCount(0);
    await expect(name(page)).toHaveText('Reparer la ci');
  });

test('The recap that takes the place of a list with the focus gives it to the page beside', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const { chat } = await day(page, { ...morning(), prepare: (chat) => void chat.reads.set('feed', 1200) });
  await subjects(page).getByRole('button', { name: /^Nora/ }).focus();
  chat.reads.set('feed', 1100);
  await poll(page);
  await expect(list(page).locator('[data-part=return]')).toBeVisible();
  await expect(subjects(page)).toHaveCount(0);
  await expect(name(page)).toBeFocused();
});

test('One button is filled over the columns: the answer that is ready, before the message', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await atRest(page).click();
  await live(page).fill('Corrige la cause.');
  await expect.poll(() => filled(page)).toEqual(['Envoyer à Reparer la ci']);
  await choice(page, 1).check();
  await expect.poll(() => filled(page)).toEqual(['Envoyer «\u00a0Corriger la cause\u00a0»']);
  await page.setViewportSize({ width: 900, height: 944 });
  await expect.poll(() => filled(page), 'its page covers the answers').toEqual(['Envoyer à Reparer la ci']);
});

test('The second column says why it is empty, and the first subject that comes takes it', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { subjects: [] });
  await expect(name(page)).toHaveText('Discussion');
  await expect(beside(page)).toContainText('Aucun agent en cours dans ce relevé.');
  await expect(beside(page).getByRole('button')).toHaveAccessibleName('Masquer la colonne');
  rig.subjects.push({ ...search });
  await poll(page);
  await expect(name(page)).toHaveText('Nora');
  await expect(headline(page)).toBeFocused();
});

test('A request of a thread that this reading does not hold shows its words, without a field', { tag: '@flow' }, async ({ page }) => {
  await day(page, {
    ...morning(),
    adjust: ({ desktop }) => {
      desktop.missions = desktop.missions.filter(({ id }) => id !== 'thread:t0');
    },
  });
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(beside(page)).toContainText('J’ai vérifié que rien d’autre ne casse.');
  await expect(beside(page).getByRole('button')).toHaveAccessibleName('Masquer la colonne');
  await answers(page);
  await expect(request(page)).toHaveCount(0);
});

test('The app chooses the subject again when the owner is back after 30 minutes, not after 10', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveText('Iris');
  rig.asks.push(rule);
  await poll(page);
  await expect(why(page)).toBeVisible();
  await away(page, 10);
  await expect(name(page)).toHaveText('Iris');
  await expect(why(page)).toBeVisible();
  await away(page, 30);
  await expect(name(page)).toHaveText('Droits des invites');
  await expect(headline(page)).toBeFocused();

  rig.asks.push({ ...cause, minutes: 30 });
  await opens(page, 'Nora');
  await poll(page);
  await expect(request(page)).toContainText('Ensuite');
  await away(page, 30);
  await expect(name(page), 'the owner opened it').toHaveText('Nora');
  await expect(name(page)).toBeFocused();
  await expect(request(page)).toContainText('Deux agents ont besoin de la même règle');
  await cross(page).click();
  await away(page, 30);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(headline(page)).toBeFocused();
});

test('The subject beside stays for an owner who comes back to a draft, though a request came', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await chief(page).fill('Un point ce soir');
  rig.asks.push(rule);
  await poll(page);
  await expect(why(page)).toBeVisible();
  await away(page, 30);
  await poll(page);
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await expect(chief(page)).toHaveValue('Un point ce soir');
  await chief(page).fill('');
  await away(page, 30);
  await expect(name(page)).toHaveText('Droits des invites');
});

test('The subject beside stays for an owner who left words to its agent, with its field at rest', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await atRest(page).click();
  await beside(page).getByRole('textbox').fill('Et pour un lien partagé ?');
  await chiefAtRest(page).click();
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Et pour un lien partagé ?');
  rig.asks.push(rule);
  await poll(page);
  await expect(why(page)).toBeVisible();
  await away(page, 30);
  await poll(page);
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await atRest(page).click();
  await beside(page).getByRole('textbox').fill('');
  await chiefAtRest(page).click();
  await away(page, 30);
  await expect(name(page)).toHaveText('Droits des invites');
});

test('An agent that has finished gives its place to an owner who is back, though they left words to it', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await atRest(page).click();
  await live(page).fill('Et pour un lien partagé ?');
  await chiefAtRest(page).click();
  put('merged', rig.subjects[0]);
  rig.asks.push(rule);
  await poll(page);
  await expect(beside(page)).toContainText('Cet agent a fini. Ton brouillon est gardé.');
  await away(page, 30);
  await expect(name(page)).toHaveText('Droits des invites');
});

test('An agent that finishes while the owner writes to it leaves the field to the Chief, and its place to the next visit', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await atRest(page).click();
  await live(page).fill('Et pour un lien partagé ?');
  put('merged', rig.subjects[0]);
  rig.asks.push(rule);
  await poll(page);
  await expect(beside(page)).toContainText('Cet agent a fini. Ton brouillon est gardé.');
  await expect(chiefAtRest(page)).toHaveCount(0);
  await expect(name(page)).toBeFocused();
  await away(page, 30);
  await expect(name(page)).toHaveText('Droits des invites');
});

test('The agent at rest goes on once Fleet has started again, and the one that the owner writes to waits to be opened again', { tag: '@flow' }, async ({ page }) => {
  let pid = 1;
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust: (board) => void (board.daemon = { pid, startedAt: new Date(now).toISOString() }),
  });
  await expect(atRest(page)).toBeEnabled();
  /** Its session too is as it was. */
  const restarts = async (said: string) => {
    pid++;
    rig.subjects[0].note = said;
    says(rig, 't0', said);
    await poll(page);
  };
  await restarts('La CI passe.');
  await expect(beside(page).getByText('La CI passe.')).toBeVisible();
  await atRest(page).click();
  await live(page).fill('Et pour un lien partagé ?');
  await restarts('Je relis le tout.');
  await expect(beside(page)).toContainText('Cette activité a changé ou ne figure plus');
  await expect(live(page)).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(beside(page).getByText('Je relis le tout.')).toBeVisible();
  await expect(atRest(page)).toHaveAccessibleName('Écrire à l’agent : Et pour un lien partagé ?');
  await expect(atRest(page)).toBeEnabled();
});

test('A page that leaves with the focus gives it to the one that takes its place', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    subjects: [{ ...portal }, { ...guests }],
    asks: [cause, rule],
    adjust: ({ needsYou }) => needsYou.questions.items.forEach((question) => (question.actionable = false)),
  });
  await expect(name(page)).toHaveText('Droits des invites');
  await name(page).focus();
  rig.asks.pop();
  await poll(page);
  await expect(name(page)).toHaveText('Reparer la ci');
  await expect(name(page)).toBeFocused();
});
