import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Detail } from '../src/decisions';
import type { Reading } from '../src/desktop';
import {
  about,
  addFile,
  afterWorkspaceResize,
  appWindow,
  attention,
  awake,
  caretAt,
  clear,
  faint,
  filled,
  headline,
  holdFiles,
  inSight,
  journal,
  open,
  openCheck,
  plus,
  poll,
  readFiles,
  recall,
  request,
  reviewChoices,
  seedMessages,
  sends,
  shapes,
  tinted,
  unmarked,
  visit,
} from './rig';
import { bars, pocket } from './phone';

type Rig = Awaited<ReturnType<typeof open>>;
type Chat = Rig['chat'];

const main = (page: Page) => page.getByRole('main');
const composer = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
const card = (page: Page) => page.locator('[data-part=ask-decision]');
const words = (page: Page) => request(page).getByRole('heading', { level: 2 });
const option = (page: Page) => card(page).locator('[data-part=option]');
const name = (page: Page, who: string) => request(page).getByRole('button', { name: who, exact: true });
const line = (page: Page) => page.locator('[data-part=composer] [data-part=line]');
const told = (page: Page) => page.locator('[data-part=answered]');
const top = async (el: Locator) => (await el.boundingBox())!.y;
/** Puts the reader at a part of the conversation, from 0 to 1. */
const scroll = (page: Page, part: number) =>
  main(page).evaluate((el, part) => {
    el.scrollTop = part * (el.scrollHeight - el.clientHeight);
  }, part);
/** The owner leaves the window for a while, by a clock that the test moves. */
const away = async (page: Page, time: string) => {
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(time);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await page.clock.runFor(100);
};
/** Where the words of the headline end, from the right edge of its column. */
const headlineEnds = (page: Page) =>
  headline(page).evaluate((el) => {
    const words = document.createRange();
    words.selectNodeContents(el);
    return words.getBoundingClientRect().right - el.closest('[data-part=head]')!.getBoundingClientRect().right;
  });
/** The line under the headline is in ink, or grey as every other line. */
const inked = (page: Page) =>
  page
    .locator('[data-part=opening] [data-part=head]')
    .evaluate((el) => getComputedStyle(el).borderBottomColor === getComputedStyle(document.body).color);

const question = 'Sans droit d’export, on grise le bouton ?';
const reason =
  'Les droits changent ce soir pour les comptes invités. ' +
  question +
  ' Contacts et Dossiers font déjà ce choix, et la démo de 14 h montre cet écran.';

/** The decision of the fixture with its first question alone. Its peer still counts three answers. */
function alone(chat: Chat) {
  const handle = chat.handle;
  chat.handle = (q) => {
    if (q.answer?.id === 'group') {
      const answers = [...q.answer.answers, { id: 'hint', keys: [], text: null }, { id: 'screens', keys: [], text: null }];
      return handle({ ...q, answer: { ...q.answer, answers } });
    }
    const reply = handle(q);
    if (!q.decision || !('id' in q.decision) || !reply || typeof reply !== 'object') return reply;
    const detail = structuredClone(reply) as unknown as Detail;
    detail.questions = detail.questions.slice(0, 1);
    return detail as unknown as typeof reply;
  };
}

test('On one page the question and its reasons say every word of what is asked, with nothing to open', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 820 });
  await open(page, undefined, true, true, { prepare: (chat) => { chat.decisions.item.text = reason; } });
  await expect(words(page)).toHaveText(question);
  const why = request(page).locator('[data-part=request-why]');
  await expect(why).toBeVisible();
  const read = `${await words(page).innerText()} ${await why.innerText()}`;
  expect(read.split(/\s+/).sort()).toEqual(reason.split(/\s+/).sort());
  await expect(name(page, 'Lire pourquoi')).toHaveCount(0);
});

test('A text that holds two questions shows whole, and no title says half of it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 820 });
  const text = 'Les droits changent ce soir. On grise le bouton ? Et on garde le raccourci ?';
  const rig = await open(page, undefined, true, true, { prepare: (chat) => { chat.decisions.item.text = text; } });
  const whole = request(page).locator('[data-part=request-text]');
  await expect(words(page)).toHaveText('Interface attend ta décision.');
  await expect(whole).toHaveText(text);
  await expect(name(page, 'Lire pourquoi')).toHaveCount(0);

  const long = text + ' Voici ce que chaque choix change pour les comptes invités.'.repeat(24);
  rig.chat.decisions.item.text = long;
  await page.reload();
  await expect(whole).toHaveText(long);
  const lines = () =>
    whole.evaluate((el) => [el.clientHeight, el.scrollHeight].map((height) => Math.round(height / parseFloat(getComputedStyle(el).lineHeight))));
  const [shown, all] = await lines();
  expect(shown).toBe(all);
  for (const [height, cut] of [[820, 3], [780, 2]]) {
    await page.setViewportSize({ width: 1280, height });
    await expect.poll(async () => (await lines())[0]).toBe(cut);
  }
  await expect(page.locator('#side-pane').getByText(long, { exact: true })).toBeVisible();
});

test('A deadline is told in the sentence, and says once it has passed', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  const rig = await open(page, undefined, true, true, { now, due: now + 2 * 3_600_000 });
  const from = request(page).locator('[data-part=request-from]');
  await expect(from).toHaveText(/^Interface .*, à répondre avant .*\d\d:\d\d/);
  rig.chat.decisions.flags.context!.deadline = now - 3_600_000;
  await page.reload();
  await expect(from).toHaveText(/^Interface .*, échéance dépassée depuis .*\d\d:\d\d/);
  expect(await attention(page), 'the words are not orange, the dot of what waits is, and the one beside').toEqual(['pastille', 'pastille']);
});

test('What picks an answer never sends it, and neither does a message', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  const rig = await open(page, undefined, true, true, { prepare: alone });
  const { calls } = rig.chat.decisions;
  await expect(card(page).getByRole('button', { name: 'Choisis une réponse' })).toBeDisabled();
  expect(await filled(page)).toEqual([]);
  await option(page).first().dblclick();
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  expect(await filled(page)).toEqual(['Envoyer «\u00a0Griser le bouton Exporter\u00a0»']);
  await page.keyboard.press('2');
  await expect(option(page).last().getByRole('radio')).toBeChecked();
  await page.keyboard.press('ArrowUp');
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  await composer(page).fill('Attends la démo.');
  expect(await filled(page), 'the answer goes before the message').toEqual(['Envoyer «\u00a0Griser le bouton Exporter\u00a0»']);
  await composer(page).press('Enter');
  await expect(page.locator('[data-part=message]').last()).toContainText('Attends la démo.');
  expect(rig.chat.state.dispatches).toBe(1);
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await page.keyboard.type('Sans');
  await page.keyboard.press('Enter');
  await page.keyboard.type('raccourci');
  await expect(card(page).getByRole('textbox')).toHaveValue('Sans\nraccourci');
  await page.waitForTimeout(200);
  expect(calls).toEqual([]);
  await option(page).first().getByRole('radio').focus();
  await page.keyboard.press('Enter');
  await expect(told(page)).toContainText('Griser le bouton Exporter');
  expect(calls.map(({ answers }) => answers[0])).toEqual([{ id: 'q0', keys: ['grey'], text: 'Sans\nraccourci' }]);
});

test('The words written for one question never go to another', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const field = card(page).getByRole('textbox');
  await card(page).getByRole('button', { name: 'Autre réponse' }).click();
  await field.fill('Selon le rôle');
  await name(page, 'Navigation').click();
  await expect(words(page)).toHaveText('On garde les raccourcis du menu précédent ?');
  await awake(page);
  await expect(field).toHaveValue('');
  await field.fill('Oui, jusqu’en mars');
  // The other question is one that the block of « Ensuite » names: a press on its name opens it.
  await expect(name(page, 'MCP')).toBeInViewport();
  await name(page, 'MCP').click();
  await expect(field).toHaveValue('Selon le rôle');
  await awake(page);
  await name(page, 'Navigation').click();
  await expect(field).toHaveValue('Oui, jusqu’en mars');
  await awake(page);
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toContainText('Oui, jusqu’en mars');
  expect(rig.chat.decisions.calls.map(({ answers }) => answers)).toEqual([
    [{ id: 'q1', keys: [], text: 'Oui, jusqu’en mars' }],
  ]);
  await expect(field).toHaveValue('Selon le rôle');
});

for (const [where, width, height] of [
  // High enough for the line being written to show: the browser brings back one that is cut.
  ['on a phone with its keyboard open', 390, 680],
  ['on one page', 900, 480],
  ['with columns', 1280, 480],
] as const)
  test(`A key typed in the free answer moves nothing, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await open(page, undefined, true, true, { prepare: alone });
    const field = card(page).getByRole('textbox');
    await card(page).getByRole('button', { name: 'Autre réponse' }).click();
    await field.fill('Une ligne\nUne autre\nEncore une\nEt puis\nLa fin');
    // At the end of what scrolls, a field that gets shorter for a moment would pull the view back.
    for (const scroller of [main(page), request(page)]) await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
    await page.waitForTimeout(200);
    const before = await top(field);
    await page.keyboard.press('a');
    await expect(field).toHaveValue(/a$/);
    await page.waitForTimeout(200);
    expect(Math.abs((await top(field)) - before)).toBeLessThanOrEqual(1);
  });

test('Nothing more is said before the daemon has the answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: alone });
  const count = await headline(page).textContent();
  await option(page).first().click();
  const held = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: sends }).click();
  await expect(card(page).getByRole('button', { name: 'Envoi…' })).toBeVisible();
  await expect.poll(held.waiting).toBe(true);
  await page.keyboard.press('2');
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  // What takes no press shows none.
  await option(page).nth(1).getByRole('radio').focus();
  await page.keyboard.down('Space');
  await expect(option(page).nth(1)).not.toHaveAttribute('data-press');
  await page.keyboard.up('Space');
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  await rig.refresh();
  await expect(words(page)).toHaveText(question);
  await expect(headline(page)).toHaveText(count!);
  await expect(told(page)).toHaveCount(0);
  await expect(page.getByText('C’est transmis')).toHaveCount(0);
  const operation = await page.evaluate(() => {
    const kept = Object.keys(localStorage).find((key) => key.includes(':decision:') && key.endsWith(':pending'))!;
    return localStorage.getItem(kept);
  });
  held.release({
    state: 'committed',
    operation,
    id: 'group',
    committed: '2026-12-14T12:00:00Z',
    recipients: [{ thread: 't0', label: 'Interface', state: 'delivered' }],
  });
  await expect(told(page)).toContainText('C’est transmis à l’agent.');
  await expect(told(page)).toContainText(`Interface te demande : ${question}`);
  await expect(words(page)).toHaveText('On garde les raccourcis du menu précédent ?');
});

test('The button that sends stays full and as wide, and what follows the card moves once', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: alone });
  await option(page).first().click();
  const answer = rig.holdRequest('answer');
  const send = card(page).locator('button[data-variant=default]');
  const shown = () =>
    send.evaluate((el) => {
      const { backgroundColor, opacity } = getComputedStyle(el);
      return [el.getBoundingClientRect().width, backgroundColor, opacity];
    });
  const before = await shown();
  await send.click();
  await page.mouse.move(0, 0);
  await expect(send).toHaveText(/Envoi…/);
  await expect(send.locator('[data-part=turning]')).toBeVisible();
  await expect(send).toBeFocused();
  await expect.poll(shown).toEqual(before);
  await send.click({ force: true });
  expect(answer.calls()).toBe(1);
  const place = card(page).locator('..');
  const tall = (await place.boundingBox())!.height;
  const next = rig.holdRequest('decision');
  const operation = await page.evaluate(() => {
    const kept = Object.keys(localStorage).find((key) => key.includes(':decision:') && key.endsWith(':pending'))!;
    return localStorage.getItem(kept);
  });
  answer.release({
    state: 'committed',
    operation,
    id: 'group',
    committed: '2026-12-14T12:00:00Z',
    recipients: [{ thread: 't0', label: 'Interface', state: 'delivered' }],
  });
  await expect.poll(next.waiting).toBe(true);
  expect((await place.boundingBox())!.height).toBeGreaterThanOrEqual(tall - 1);
  await expect(words(page)).toHaveText('On garde les raccourcis du menu précédent ?');
  await expect.poll(async () => (await place.boundingBox())!.height, 'one that is never read gives the place back').toBeLessThan(tall);
});

test('A decision read again changes nothing on the screen, and its answer does not wait for that reading', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: alone });
  const send = card(page).getByRole('button', { name: sends });
  const failed = card(page).getByText('Lecture impossible. Ton brouillon est conservé.');
  const read = async () => {
    const held = rig.holdRequest('decision');
    await poll(page);
    await expect.poll(held.waiting).toBe(true);
    return held;
  };
  const ready = async () => {
    await expect(send).toHaveAttribute('data-variant', 'default');
    await expect(send).toBeEnabled();
    await expect(card(page)).toHaveAttribute('aria-busy', 'false');
  };
  await option(page).first().click();
  await ready();
  // One that fails says so, until another succeeds.
  const first = await read();
  await ready();
  first.release('timeout');
  await expect(failed).toBeVisible();
  // The owner can ask for another at once.
  const second = await read();
  await expect(failed).toBeVisible();
  await card(page).getByRole('button', { name: 'Recharger' }).click();
  await expect.poll(second.calls).toBe(2);
  second.release('timeout');
  await expect(failed).toBeVisible();
  const third = await read();
  await expect(failed).toBeVisible();
  third.release(rig.chat.handle({ decision: { epoch: 'test', id: 'group' } }));
  await expect(failed).toHaveCount(0);
  await ready();
  // The answer leaves at once, and that reading has nothing more to say.
  const last = await read();
  const answer = rig.holdRequest('answer');
  await send.click();
  await expect.poll(answer.waiting).toBe(true);
  last.release('timeout');
  await page.waitForTimeout(200);
  await expect(card(page).getByRole('button', { name: 'Envoi…' })).toBeVisible();
  await expect(failed).toHaveCount(0);
  answer.release('rejected');
  await expect(card(page).getByText(/^Envoi refusé/)).toBeVisible();
  await send.click();
  await expect(told(page)).toContainText('C’est transmis');
});

test('What surrounded a question stays one click away once it has its answer', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare: (chat) => {
      alone(chat);
      chat.decisions.item.text = reason;
    },
  });
  await option(page).first().click();
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toContainText(`Interface te demande : ${question}`);
  await awake(page);
  const whole = told(page).getByText(reason);
  await expect(whole).toBeHidden();
  await page.emulateMedia({ colorScheme: 'dark' });
  const more = told(page).getByText('Lire la demande');
  await more.focus();
  await expect(more).toBeInViewport({ ratio: 1 });
  await more.press('Enter');
  await expect(whole).toBeVisible();
  await expect.poll(() => faint(page, 'texts'), 'under the focus').toEqual([]);
  // The daemon does not say when the agent asked. The answer has its hour, on the day of the window.
  const signed = told(page).getByRole('heading', { level: 3 });
  await expect(signed.first()).toHaveText('f_Chief');
  await expect(signed.last().locator('time')).toHaveText(/^\d\d:\d\d$/);
  // Nothing surrounds the next one.
  await card(page).getByRole('textbox').fill('Oui, jusqu’en mars');
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toHaveCount(2);
  await expect(told(page).last()).toContainText('te demande : On garde les raccourcis du menu précédent ?');
  await expect(told(page).last().getByText('Lire la demande')).toHaveCount(0);
});

test('What becomes of an answer is no longer asked once the private access is refused', { tag: '@flow' }, async ({ page }) => {
  let closed = false;
  let refused = 0;
  await open(page, undefined, true, true, {
    prepare: (chat) => {
      alone(chat);
      const { handle } = chat;
      chat.handle = (q) => {
        const asks = !!q.decision && 'operation' in q.decision;
        if (asks && closed) return refused++, 'refused';
        const reply = handle(q);
        if (!(q.answer || asks) || !reply || typeof reply !== 'object') return reply;
        const recipients = [{ thread: 't0', label: 'Interface', state: 'pending' }];
        return { ...reply, recipients } as unknown as typeof reply;
      };
    },
  });
  await option(page).first().click();
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toContainText(question);
  closed = true;
  await poll(page);
  await expect.poll(() => refused).toBe(1);
  await expect(page.locator('[data-part=ask-decision] [data-part=option]')).toHaveCount(0);
  for (let i = 0; i < 3; i++) {
    await poll(page);
    await page.waitForTimeout(100);
  }
  expect(refused).toBe(1);
});

test('What the owner answered after a clear stays when a message follows it, on a page that has older ones', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true, {
    prepare: (chat) => {
      alone(chat);
      seedMessages(chat, 25);
      const handle = chat.handle;
      chat.handle = (q) => {
        const reply = handle(q);
        if (q.message) chat.turns.at(-1)!.sent = Date.now();
        return reply;
      };
    },
  });
  const said = page.locator('[data-part=message]');
  await expect(said).toHaveCount(20);
  await (await plus(page)).getByRole('menuitem', { name: 'Effacer l’affichage' }).click();
  await expect(said).toHaveCount(0);
  await option(page).first().click();
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toContainText(question);
  await composer(page).fill('Et la démo ?');
  await composer(page).press('Enter');
  await expect(said).toHaveCount(1);
  await expect(told(page)).toContainText(question);
  expect(await top(told(page))).toBeLessThan(await top(said));
});

test('A refused send keeps its place, and its answer, before what waits next', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: alone });
  const count = await headline(page).textContent();
  await option(page).last().click();
  const held = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: sends }).click();
  await expect.poll(held.waiting).toBe(true);
  held.release('rejected');
  await expect(card(page).getByRole('status')).toContainText('Envoi refusé.');
  await rig.refresh();
  await expect(words(page)).toHaveText(question);
  await expect(option(page).last().getByRole('radio')).toBeChecked();
  await expect(headline(page)).toHaveText(count!);
  await expect(told(page)).toHaveCount(0);
  await expect(card(page).getByRole('button', { name: sends })).toBeEnabled();
});

test('An answer on its way keeps its place when a reading gives its question as read-only', { tag: '@flow' }, async ({ page }) => {
  let failed = false;
  const rig = await open(page, (board) => {
    const one = board.needsYou.questions.items.find(({ id }) => id === 'group')!;
    one.deadline = Date.parse(board.at) + 3_600_000;
    if (failed) one.actionable = false;
  }, true, true, { prepare: alone });
  await option(page).first().click();
  const held = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: sends }).click();
  await expect.poll(held.waiting).toBe(true);
  failed = true;
  await rig.refresh();
  await expect(card(page).getByRole('button', { name: 'Envoi…' })).toBeVisible();
  await expect(request(page)).not.toContainText(/Tu ne peux (pas|plus) y répondre/);
  held.release('timeout');
  await card(page).getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await expect(card(page)).toContainText('Fleet n’a rien reçu.');
  await rig.refresh();
  await expect(request(page)).toContainText('Tu ne peux plus y répondre d’ici');
  await expect(request(page).locator('time').first()).toHaveText(/^à répondre avant /);
});

test('An answer found again without its words says who got it, and no more once the daemon lost its receipt', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true, { prepare: alone });
  await option(page).first().click();
  const sent = rig.holdRequest('answer');
  await card(page).getByRole('button', { name: sends }).click();
  await expect.poll(sent.waiting).toBe(true);
  sent.release('timeout');
  await expect(card(page).getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  const operation = await page.evaluate(() => {
    const [key, operation] = Object.entries(localStorage).find(([name]) => name.includes(':decision:') && name.endsWith(':pending'))!;
    localStorage.removeItem(key.replace(/:pending$/, ':draft'));
    return operation;
  });
  const held = rig.holdRequest('decision');
  await page.reload();
  await expect.poll(held.waiting).toBe(true);
  held.release({
    state: 'committed', operation, id: 'group', committed: '2026-12-14T12:00:00Z',
    recipients: [{ thread: 't0', label: 'Interface', state: 'pending' }],
  });
  await expect(told(page)).toContainText('Interface aura ta réponse à son réveil.');
  // Its peer has no such receipt.
  const calls = journal(rig.chat);
  const asked = () => calls.filter(({ decision }) => decision && 'operation' in decision).length;
  await poll(page);
  await expect(told(page)).toContainText('Ta réponse est enregistrée.');
  const once = asked();
  await poll(page);
  await poll(page);
  expect(asked(), 'nothing more to ask').toBe(once);
});

test('On one page the next request comes where the last one was, and what became of the answer right under it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 944 });
  await open(page, undefined, true, true, { prepare: alone });
  const y = await top(headline(page));
  await option(page).first().click();
  await card(page).getByRole('button', { name: sends }).click();
  await expect(words(page)).toHaveText('On garde les raccourcis du menu précédent ?');
  await expect(told(page)).toHaveCount(1);
  await expect.poll(async () => Math.abs((await top(headline(page))) - y)).toBeLessThan(2);
  const end = (await request(page).boundingBox())!;
  expect(await top(told(page))).toBeGreaterThanOrEqual(end.y + end.height);
});

/** The answer to a decision waits until it is let go. */
async function answerHeld(page: Page) {
  const rig = await open(page, undefined, true, true, {
    prepare: (chat) => {
      seedMessages(chat, 14);
      alone(chat);
    },
  });
  await expect(page.locator('[data-part=message]')).toHaveCount(14);
  await option(page).first().click();
  const { handle } = rig.chat;
  let arrive: (() => void) | undefined;
  const arrived = new Promise<void>((done) => {
    rig.chat.handle = ((q) => {
      if (!q.answer) return handle(q);
      arrive = done;
      return arrived.then(() => handle(q));
    }) as typeof handle;
  });
  await card(page).getByRole('button', { name: sends }).click();
  await expect.poll(() => !!arrive).toBe(true);
  return () => arrive!();
}

for (const at of ['the button', 'the page'])
  test(`An answer that arrives while the owner reads above leaves the page there, with the keyboard on ${at}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 900, height: 640 });
    const arrive = await answerHeld(page);
    if (at === 'the page') await main(page).focus();
    await scroll(page, 0.3);
    await expect(card(page)).not.toBeInViewport();
    await expect(recall(page)).toBeVisible();
    const from = await main(page).evaluate((el) => el.scrollTop);
    arrive();
    await expect(told(page)).toHaveCount(1);
    await expect(recall(page)).toBeVisible();
    expect(Math.abs((await main(page).evaluate((el) => el.scrollTop)) - from)).toBeLessThanOrEqual(1);
    await expect(at === 'the page' ? main(page) : headline(page)).toBeFocused();
  });

test('An answer that arrives while the owner is still on the request shows what waits next from its first line', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 640 });
  const arrive = await answerHeld(page);
  await main(page).focus();
  await headline(page).evaluate((el) => {
    const main = el.closest('main')!;
    main.scrollTop += el.getBoundingClientRect().bottom - main.getBoundingClientRect().top + 8;
  });
  await expect(headline(page)).not.toBeInViewport();
  await expect(card(page).getByRole('button', { name: 'Envoi…' })).toBeInViewport();
  arrive();
  await expect(told(page)).toHaveCount(1);
  await expect(headline(page)).toBeFocused();
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
});

test('A digit on the name of a subject answers nothing, and 1 goes to the question', { tag: '@flow' }, async ({ page }) => {
  await open(page, undefined, true, true);
  await expect(option(page).first()).toBeVisible();
  for (const who of ['Interface', 'Navigation', 'cinq autres']) {
    await name(page, who).focus();
    await page.keyboard.press('1');
    await expect(headline(page), who).toBeFocused();
    await expect(card(page).locator('input:checked'), who).toHaveCount(0);
  }
  await name(page, 'Navigation').focus();
  await page.keyboard.press('3');
  await expect(page.locator('nav [aria-current=page]')).toContainText('Reviews');
  await expect(card(page).locator('input:checked')).toHaveCount(0);
});

test('Escape leaves the page where it is, and a digit then shows the answer that it picks', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const rig = await open(page, undefined, true, true, { prepare: (chat) => { alone(chat); seedMessages(chat, 8); } });
  await expect(option(page).first()).toBeVisible();
  await composer(page).focus();
  await scroll(page, 0);
  await expect(recall(page)).toBeVisible();
  const read = page.locator('[data-part=message]').first();
  const y = await top(read);
  await page.keyboard.press('Escape');
  await expect(headline(page)).toBeFocused();
  await expect(headline(page)).not.toBeInViewport();
  expect(await top(read), 'what was being read stays').toBeCloseTo(y, 0);
  const calls = rig.chat.decisions.calls.length;
  await page.keyboard.press('1');
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  await expect(option(page).first()).toBeInViewport({ ratio: 1 });
  expect(rig.chat.decisions.calls, 'nothing leaves').toHaveLength(calls);
});

for (const on of [true, false])
  test(`${on ? 'With' : 'Without'} single-key shortcuts a digit on a heading picks ${on ? 'an answer' : 'nothing, and the answers keep theirs'}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, undefined, true, true);
    const picked = card(page).locator('input:checked');
    const digit = card(page).locator('[data-part=choice-key]').first();
    if (!on) {
      await page.keyboard.press('?');
      await page.getByRole('checkbox', { name: /Raccourcis à une touche/ }).uncheck();
      await page.keyboard.press('Escape');
    }
    const shows = () => (on ? expect(digit).toBeVisible() : expect(digit).toBeHidden());
    await headline(page).focus();
    await shows();
    await page.keyboard.press('2');
    await expect(picked).toHaveCount(on ? 1 : 0);
    if (!on) {
      await page.keyboard.press('Enter');
      await expect(composer(page)).toBeFocused();
    }
    // The focus goes to the words of the next question.
    const next = card(page).getByRole('button', { name: 'Continuer' });
    await option(page).first().click();
    await next.click();
    await card(page).getByRole('textbox').fill('Infobulle');
    await next.click();
    await expect(words(page)).toBeFocused();
    await shows();
    await page.keyboard.press('2');
    await expect(picked).toHaveCount(on ? 1 : 0);
    if (!on) await expect(words(page)).toBeFocused();
    await words(page).focus();
    await page.keyboard.press('ArrowDown');
    await expect(option(page).first().getByRole('checkbox')).toBeFocused();
    await expect(digit).toBeVisible();
    await page.keyboard.press('1');
    await expect(picked).toHaveCount(on ? 2 : 1);
    await page.waitForTimeout(200);
    expect(rig.chat.decisions.calls).toEqual([]);
  });

test('What the app proposes has its own draft, and the two never leave together', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const calls = journal(rig.chat);
  const sent = () => calls.flatMap(({ message }) => (message ? [message.message] : []));
  const proposed = 'Vérifie si cette action est allée au bout, et dis-moi quoi faire.';
  const mine = 'Où en est la démo ?';
  await composer(page).fill(mine);
  for (const leaves of [false, true]) {
    await request(page).getByRole('button', { name: 'M’en parler' }).click();
    await expect(about(page)).toHaveText('À propos de Slack');
    await expect(composer(page)).toHaveValue(proposed);
    await expect(composer(page)).toBeFocused();
    if (leaves) await composer(page).press('Enter');
    else await about(page).getByRole('button', { name: 'Retirer, et reprendre ton brouillon' }).click();
    await expect(about(page)).toHaveCount(0);
    await expect(composer(page)).toHaveValue(mine);
  }
  expect(sent()).toEqual([`Réf : check:unknown slack, Envoi Slack incertain\n\n${proposed}`]);
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('');
  expect(sent().slice(1)).toEqual([mine]);
});

for (const [end, reply] of [['refused', 'rejected'], ['without a receipt', 'timeout'], ['received', '']])
  test(`A proposal that is being sent waits under the next one, and is there again unless it arrives: ${end}`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.unknown = {
        items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }, { agent: 'depot', summary: 'Publication incertaine' }],
        more: 0,
      };
    }, true, true);
    await openCheck(page, 'Slack');
    const handle = rig.chat.handle;
    let answer = () => {};
    const answered = new Promise<void>((done) => (answer = done));
    rig.chat.handle = ((q) => (q.message ? answered.then(() => reply || handle(q)) : handle(q))) as typeof handle;
    const talk = request(page).getByRole('button', { name: 'M’en parler' });
    await composer(page).fill('Où en est la démo ?');
    await talk.click();
    await expect(about(page)).toHaveText('À propos de Slack');
    const proposed = await composer(page).inputValue();
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    await name(page, 'Depot').click();
    await talk.click();
    await expect(about(page)).toHaveText('À propos de Depot');
    answer();
    if (end === 'refused') await expect(page.getByText(/^Envoi refusé/)).toBeVisible();
    if (end === 'without a receipt') await page.getByRole('button', { name: 'Reprendre le brouillon' }).click();
    await expect(composer(page)).toBeEditable();
    await expect(about(page)).toHaveText('À propos de Depot');
    await about(page).getByRole('button').click();
    if (reply) {
      await expect(about(page)).toHaveText('À propos de Slack');
      await expect(composer(page)).toHaveValue(proposed);
    } else await expect(composer(page)).toHaveValue('Où en est la démo ?');
  });

for (const kind of ['of the owner', 'about a check'])
  test(`A message ${kind} arrives, and leaves what another window wrote meanwhile`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    }, true, true);
    await openCheck(page);
    if (kind === 'about a check') await request(page).getByRole('button', { name: 'M’en parler' }).click();
    else await composer(page).fill('Où en est la démo ?');
    const handle = rig.chat.handle;
    let answer = () => {};
    const answered = new Promise<void>((done) => (answer = done));
    rig.chat.handle = ((q) => (q.message ? answered.then(() => handle(q)) : handle(q))) as typeof handle;
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    const newer = 'Range la page d’accueil';
    const draft = await page.evaluate((newer) => {
      const key = Object.keys(localStorage).find((name) => name.endsWith(':pending'))!.replace(/:pending$/, ':draft');
      localStorage.setItem(key, newer);
      return key;
    }, newer);
    answer();
    await expect(composer(page)).toBeEditable();
    await expect(about(page)).toHaveCount(0);
    await expect(composer(page)).toHaveValue(newer);
    expect(await page.evaluate((key) => localStorage.getItem(key), draft)).toBe(newer);
  });

test('What is typed while a message about a check leaves is about nothing yet, and keeps its caret', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await expect(about(page)).toHaveCount(1);
  const { handle } = rig.chat;
  let answer = () => {};
  const answered = new Promise<void>((done) => (answer = done));
  rig.chat.handle = ((q) => (q.message ? answered.then(() => handle(q)) : handle(q))) as typeof handle;
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('');
  await expect(about(page)).toHaveCount(0);
  await composer(page).fill('a'.repeat(8192));
  await expect(composer(page)).not.toHaveAttribute('aria-invalid');
  await composer(page).fill('suite');
  await caretAt(composer(page), 0);
  answer();
  await expect(page.getByText('Envoi…')).toHaveCount(0);
  await page.keyboard.type('La ');
  await expect(composer(page)).toHaveValue('La suite');
});

test('What an older app sent about something leaves its one draft with the receipt', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true, {
    prepare: (chat) => seedMessages(chat, 1),
  });
  const { operation, previous, message } = rig.chat.turns[0];
  const kept = () => page.evaluate(() => Object.keys(localStorage).filter((key) => /:(pending|draft)$/.test(key)));
  await page.evaluate((sent) => {
    const key = `fleet:dialogue:local:${sent.epoch}:global`;
    localStorage.setItem(key + ':pending', JSON.stringify(sent));
    localStorage.setItem(key + ':draft', sent.draft);
  }, {
    epoch: rig.state.epoch, conversation: 'global', operation, previous, message,
    draft: 'Classe le dossier', reference: 'pr:atelier/portail#42',
  });
  await page.reload();
  await expect(composer(page)).toBeEditable();
  await expect.poll(kept).toEqual([]);
  await expect(composer(page)).toHaveValue('');
});

test('A message that left just before the app closed is not offered again', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const { handle } = rig.chat;
  // It arrives, and the app closes before it reads the receipt.
  rig.chat.handle = ((q) => (q.message ? (handle(q), new Promise(() => {})) : handle(q))) as typeof handle;
  await composer(page).fill('Où en est la démo ?');
  await composer(page).press('Enter');
  await expect.poll(() => rig.chat.turns.length).toBe(1);
  await page.evaluate(() => {
    const key = Object.keys(localStorage).find((name) => name.endsWith(':pending'))!.replace(/:pending$/, '');
    const proposal = { label: 'depot', canonical: 'check:depot', proposed: 'Et depot ?', text: 'Et depot, alors ?' };
    localStorage.setItem(key + ':about:draft', JSON.stringify([proposal]));
  });
  rig.chat.handle = handle;
  await page.reload();
  await expect(composer(page)).toBeEditable();
  await expect(composer(page)).toHaveValue('Et depot, alors ?');
  await about(page).getByRole('button').click();
  await expect(composer(page)).toHaveValue('');
  expect(rig.chat.turns).toHaveLength(1);
});

for (const [what, own] of [
  ['another window sent', { draft: 'D’accord', reference: 'pr:atelier/portail#42' }],
  ['an older window sent', {}],
] as const)
  test(`What ${what} about something leaves the same words that the owner wrote in this one`, { tag: '@flow' }, async ({ page }) => {
    const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true, {
      prepare: (chat) => seedMessages(chat, 1),
    });
    const [turn] = rig.chat.turns;
    turn.message = 'Réf : pr:atelier/portail#42\n\nD’accord';
    const { operation, previous, message } = turn;
    await composer(page).fill('D’accord');
    const pending = await page.evaluate((sent) => {
      const key = `fleet:dialogue:local:${sent.epoch}:global:pending`;
      localStorage.setItem(key, JSON.stringify(sent));
      return key;
    }, {
      epoch: rig.state.epoch, conversation: 'global', operation, previous, message, ...own,
    });
    await poll(page);
    await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), pending)).toBe(null);
    await expect(composer(page)).toHaveValue('D’accord');
  });

test('A draft that another window has sent leaves this one too, even once its receipt is gone', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true);
  const { handle } = rig.chat;
  let reads = 0;
  rig.chat.handle = ((q) => {
    if (q.conversation) reads++;
    return handle(q);
  }) as typeof handle;
  /** One more reading of the conversation, and what this window makes of it. */
  const reading = async () => {
    const before = reads;
    await poll(page);
    await expect.poll(() => reads).toBeGreaterThan(before);
    await afterWorkspaceResize(page);
  };
  const key = `fleet:dialogue:local:${rig.state.epoch}:global:draft`;
  await composer(page).fill('D’accord');
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), key)).toBe('D’accord');
  // This window opens again on the draft that both have.
  await page.reload();
  await expect(composer(page)).toHaveValue('D’accord');
  // An older window that writes over what the device keeps has sent nothing.
  await page.evaluate((key) => localStorage.removeItem(key), key);
  await reading();
  await expect(composer(page)).toHaveValue('D’accord');
  rig.chat.handle({ message: { message: 'D’accord', conversation: 'global', epoch: rig.state.epoch, operation: 'autre', previous: 0 } });
  await poll(page);
  await expect(composer(page)).toHaveValue('');
  // What is typed here is of this window.
  await composer(page).fill('D’accord');
  await page.evaluate((key) => localStorage.removeItem(key), key);
  await reading();
  await expect(composer(page)).toHaveValue('D’accord');
});

test('A proposal that another window has sent leaves this one too, unless the owner typed in it here', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ id: 'envoi', agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const talk = request(page).getByRole('button', { name: 'M’en parler' });
  const base = `fleet:dialogue:local:${rig.state.epoch}:global`;
  const field = () => page.evaluate((key) => JSON.parse(localStorage.getItem(key)!)[0] as { canonical: string; text: string }, base + ':about:draft');
  let previous = 0;
  /** The other window sends the proposal that both have. `told`: this one still finds its receipt. */
  const sends = async (told: boolean) => {
    const { canonical, text } = await field();
    const operation = `autre-${previous}`;
    const message = { epoch: rig.state.epoch, conversation: 'global', operation, previous, message: `Réf : ${canonical}\n\n${text}` };
    rig.chat.handle({ message });
    previous = rig.chat.turns.at(-1)!.seq;
    await page.evaluate(([base, sent]) => {
      localStorage.setItem(base + ':about:draft', '[]');
      if (sent) localStorage.setItem(base + ':pending', sent);
    }, [base, told ? JSON.stringify({ ...message, draft: text, reference: canonical }) : ''] as const);
    await poll(page);
    await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), base + ':pending')).toBe(null);
  };
  for (const told of [true, false]) {
    await talk.click();
    await expect(about(page)).toHaveText('À propos de Slack');
    await sends(told);
    await expect(about(page), told ? 'by its receipt' : 'by the conversation').toHaveCount(0);

    await talk.click();
    const { text } = await field();
    await composer(page).fill(text + ' Merci');
    await composer(page).fill(text);
    await sends(told);
    await expect(page.locator('[data-part=message]')).toHaveCount(rig.chat.turns.length);
    await expect(about(page), 'typed here').toHaveText('À propos de Slack');
    await expect(composer(page)).toHaveValue(text);
    await about(page).getByRole('button').click();
    await expect(about(page)).toHaveCount(0);
  }
});

test('A draft that this window opened with leaves when the window that sent it clears it, not by its receipt', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true);
  const base = `fleet:dialogue:local:${rig.state.epoch}:global`;
  const kept = (name: string) => page.evaluate((key) => localStorage.getItem(key), base + name);
  await composer(page).fill('D’accord');
  await expect.poll(() => kept(':draft')).toBe('D’accord');
  await page.reload();
  await expect(composer(page)).toHaveValue('D’accord');
  const message = { epoch: rig.state.epoch, conversation: 'global', operation: 'autre', previous: 0, message: 'D’accord' };
  rig.chat.handle({ message });
  await page.evaluate(([key, sent]) => localStorage.setItem(key, sent), [base + ':pending', JSON.stringify({ ...message, draft: 'D’accord' })] as const);
  await poll(page);
  await expect.poll(() => kept(':pending')).toBe(null);
  await expect(page.locator('[data-part=message]')).toHaveCount(1);
  await expect(composer(page)).toHaveValue('D’accord');
  expect(await kept(':draft')).toBe('D’accord');
  await page.evaluate((key) => localStorage.removeItem(key), base + ':draft');
  await poll(page);
  await expect(composer(page)).toHaveValue('');
});

test('What this window sent leaves its field, though another one has read the receipt first', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true);
  const { handle } = rig.chat;
  let answer = () => {};
  const answered = new Promise<void>((done) => (answer = done));
  rig.chat.handle = ((q) => (q.message ? answered.then(() => handle(q)) : handle(q))) as typeof handle;
  await composer(page).fill('D’accord');
  await composer(page).press('Enter');
  await expect(composer(page)).toHaveValue('');
  await page.evaluate((key) => localStorage.removeItem(key), `fleet:dialogue:local:${rig.state.epoch}:global:pending`);
  answer();
  await expect(composer(page)).toBeEditable();
  await expect(composer(page)).toHaveValue('');
  await expect(page.locator('[data-part=message]')).toHaveCount(1);
});

test('What the owner typed here stays when another window sends the same words', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true, {
    prepare: (chat) => seedMessages(chat, 1),
  });
  const [turn] = rig.chat.turns;
  turn.message = 'D’accord';
  const { operation, previous, message } = turn;
  await composer(page).fill('D’accord');
  const kept = () => page.evaluate(() => Object.entries(localStorage).filter(([key]) => /:(pending|draft)$/.test(key) && !key.includes(':about:')).map(([key, text]) => [key.split(':').at(-1), text]));
  await page.evaluate((sent) => {
    const key = `fleet:dialogue:local:${sent.epoch}:global`;
    localStorage.setItem(key + ':pending', JSON.stringify(sent));
    // The other window has cleared the draft that both had, with its message.
    localStorage.removeItem(key + ':draft');
  }, { epoch: rig.state.epoch, conversation: 'global', operation, previous, message, draft: message });
  await poll(page);
  await expect.poll(kept, 'the message has arrived, and the draft is kept').toEqual([['draft', 'D’accord']]);
  await expect(composer(page)).toHaveValue('D’accord');
});

test('A message that arrives after its proposal was put away leaves the same words of the owner', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const { handle } = rig.chat;
  let arrives = () => {};
  rig.chat.handle = (q) => {
    if (q.message) arrives = () => void handle(q);
    return q.message || q.operation ? 'timeout' : handle(q);
  };
  await composer(page).fill('Laisse tomber.');
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await composer(page).fill('Laisse tomber.');
  await composer(page).press('Enter');
  const check = page.getByRole('button', { name: 'Vérifier l’envoi' });
  await expect(check).toBeVisible();
  const kept = await page.evaluate(() => {
    const [key, sent] = Object.entries(localStorage).find(([name]) => name.endsWith(':pending'))!;
    localStorage.removeItem(key);
    return [key, sent];
  });
  rig.chat.handle = handle;
  await poll(page);
  await about(page).getByRole('button').click();
  await expect(about(page)).toHaveCount(0);
  arrives();
  await page.evaluate(([key, sent]) => localStorage.setItem(key, sent), kept);
  await poll(page);
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), kept[0])).toBe(null);
  await expect(composer(page)).toHaveValue('Laisse tomber.');
});

test('A message arrives whole when the device could not keep its last words', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true);
  const kept = () => page.evaluate(() => Object.entries(localStorage).filter(([key]) => key.endsWith(':draft')));
  await composer(page).fill('Où en est');
  await expect.poll(kept).toHaveLength(2);
  await page.evaluate(() => {
    const write = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (key.endsWith(':draft')) throw new Error('full');
      write.call(this, key, value);
    };
  });
  await composer(page).fill('Où en est la démo ?');
  await composer(page).press('Enter');
  await expect(page.locator('[data-part=message]')).toContainText('Où en est la démo ?');
  await expect(composer(page)).toHaveValue('');
  expect(await kept()).toEqual([]);
});

test('A file that is still being read leaves with the proposal it was for', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const talk = request(page).getByRole('button', { name: 'M’en parler' });
  const files = page.locator('[data-part=attachment-chip]');
  await addFile(page, 'à moi.txt');
  await talk.click();
  await addFile(page, 'avant.txt');
  await about(page).getByRole('button').click();
  await expect(about(page)).toHaveCount(0);
  await talk.click();
  await expect(about(page)).toHaveText('À propos de Slack');
  await addFile(page, 'après.txt');
  await readFiles(page);
  await expect(files).toHaveText(/après\.txt/);
  await about(page).getByRole('button').click();
  await expect(files).toHaveText(/à moi\.txt/);
});

test('A file that is still being read keeps the proposal that another window sent', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true, { prepare: (chat) => seedMessages(chat, 1) });
  await openCheck(page);
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await addFile(page, 'à lire.txt');
  const [turn] = rig.chat.turns;
  const kept = await page.evaluate(({ epoch, operation, previous }) => {
    const key = `fleet:dialogue:local:${epoch}:global`;
    const { canonical, text } = JSON.parse(localStorage.getItem(key + ':about:draft')!)[0];
    const message = `Réf : ${canonical}\n\n${text}`;
    localStorage.setItem(key + ':pending', JSON.stringify({ epoch, conversation: 'global', operation, previous, message, draft: text, reference: canonical }));
    return { message, pending: key + ':pending' };
  }, { epoch: rig.state.epoch, operation: turn.operation, previous: turn.previous });
  turn.message = kept.message;
  await poll(page);
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), kept.pending)).toBe(null);
  await readFiles(page);
  await expect(page.locator('[data-part=attachment-chip]')).toHaveText(/à lire\.txt/);
  await expect(about(page)).toHaveText('À propos de Slack');
});

test('What another window wrote stays when this one sends something else', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  await composer(page).fill('Avant');
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await page.evaluate((epoch) => localStorage.setItem(`fleet:dialogue:local:${epoch}:global:draft`, 'Écrit ailleurs'), rig.state.epoch);
  await composer(page).fill('Tu peux vérifier ?');
  await page.evaluate((epoch) => localStorage.setItem(`fleet:dialogue:local:${epoch}:global:draft`, 'Écrit ailleurs'), rig.state.epoch);
  await composer(page).press('Enter');
  await expect(page.locator('[data-part=message]')).toContainText('Tu peux vérifier ?');
  await expect(about(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('Écrit ailleurs');
});

for (const when of ['once it arrived', 'while it is on its way'])
  test(`A file read too late for its message, ${when}, stays in the field, to send`, { tag: '@flow' }, async ({ page }) => {
    await holdFiles(page);
    const rig = await open(page, (board) => {
      board.needsYou.questions = { items: [], more: 0 };
      board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    }, true, true);
    await openCheck(page);
    const { handle } = rig.chat;
    let answer = () => {};
    const answered = new Promise<void>((done) => (answer = done));
    rig.chat.handle = ((q) => (q.message ? answered.then(() => handle(q)) : handle(q))) as typeof handle;
    const file = page.locator('[data-part=attachment-chip]');
    await request(page).getByRole('button', { name: 'M’en parler' }).click();
    await addFile(page, 'tard.txt');
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
    if (when === 'while it is on its way') {
      await readFiles(page);
      await expect(file).toHaveText(/tard\.txt/);
    }
    answer();
    await expect(page.locator('[data-part=message]')).toHaveCount(1);
    await expect(about(page)).toHaveCount(0);
    await expect(composer(page)).toHaveValue('');
    if (when === 'once it arrived') await readFiles(page);
    await expect(file).toHaveText(/tard\.txt/);
  });

test('A subject brought while a message is to verify has the field with its own words, and keeps them once it is settled, even on a full device', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  const { handle } = rig.chat;
  rig.chat.handle = ((q) => (q.message ? handle(q) && 'timeout' : q.operation ? 'timeout' : handle(q))) as typeof handle;
  await composer(page).fill('Bonjour');
  await composer(page).press('Enter');
  await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
  await openCheck(page);
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await expect(about(page)).toHaveText('À propos de Slack');
  await expect(composer(page)).toHaveValue('Vérifie si cette action est allée au bout, et dis-moi quoi faire.');
  await expect(composer(page)).toBeFocused();
  let answer = () => {};
  const answered = new Promise<void>((done) => (answer = done));
  let asked = false;
  rig.chat.handle = ((q) => (q.operation && (asked = true) ? answered.then(() => handle(q)) : handle(q))) as typeof handle;
  await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await expect.poll(() => asked).toBe(true);
  await page.evaluate(() => {
    Storage.prototype.setItem = () => {
      throw new DOMException('full', 'QuotaExceededError');
    };
  });
  await composer(page).focus();
  await page.keyboard.type(' Merci.');
  answer();
  await expect(page.getByText(/^Envoi à vérifier/)).toHaveCount(0);
  await expect(about(page)).toHaveText('À propos de Slack');
  await expect(composer(page)).toHaveValue('Vérifie si cette action est allée au bout, et dis-moi quoi faire. Merci.');
});

test('What is typed after « /clear » and its file waits for them, and takes neither away', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, undefined, true, true);
  const { handle } = rig.chat;
  rig.chat.handle = (q) => (q.message ? 'timeout' : handle(q));
  await addFile(page, 'mars.txt');
  await composer(page).fill('/clear');
  await composer(page).press('Enter');
  await expect(page.getByText(/^Envoi à vérifier/)).toBeVisible();
  await page.keyboard.type('Suite');
  await page.keyboard.press('Enter');
  await expect(composer(page)).toHaveValue('Suite');
  await page.getByRole('button', { name: 'Vérifier l’envoi' }).click();
  await page.getByRole('button', { name: 'Reprendre le brouillon' }).click();
  await expect(composer(page)).toHaveValue('/clear\n\nSuite');
  await expect(page.locator('[data-part=attachment-chip]')).toHaveText(/mars\.txt/);
});

test('A file read while its message goes to the queue stays in the field, to send', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true, {
    prepare: (chat) => {
      seedMessages(chat, 1);
      Object.assign(chat.turns.at(-1)!, { state: 'pending', reply: null, finished: null });
    },
  });
  const files = page.locator('[data-part=attachment-chip]');
  await openCheck(page);
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  await addFile(page, 'premier.txt');
  await readFiles(page);
  await expect(files).toHaveText([/premier\.txt/]);
  await addFile(page, 'tard.txt');
  const saving = rig.holdRequest('save_attachments');
  await page.getByRole('button', { name: 'Mettre en file' }).click();
  await expect.poll(saving.waiting).toBe(true);
  await readFiles(page);
  await expect(files).toHaveText([/premier\.txt/, /tard\.txt/]);
  saving.release([{ name: 'premier.txt', mime: 'text/plain', size: 6, path: '/tmp/fleet-test-attachments/premier.txt' }]);
  await expect(about(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('');
  await expect(files).toHaveText([/tard\.txt/]);
});

test('A message that another window sent leaves the file of this one with what it is for', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = { items: [{ id: 'envoi', agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await openCheck(page);
  const messages = page.locator('[data-part=message]');
  const files = page.locator('[data-part=attachment-chip]');
  await composer(page).fill('Bonjour');
  await composer(page).press('Enter');
  await expect(messages).toHaveCount(1);
  await request(page).getByRole('button', { name: 'M’en parler' }).click();
  const text = await composer(page).inputValue();
  await addFile(page, 'ici.txt');

  // The other window sent the same text without a file, and has no answer yet.
  const { handle } = rig.chat;
  handle({ message: { message: 'Bonsoir', conversation: 'global', epoch: rig.state.epoch, operation: 'autre', previous: 1 } });
  const { operation, previous, message } = rig.chat.turns.at(-1)!;
  let answer: (() => void) | undefined;
  const answered = new Promise<void>((done) => {
    rig.chat.handle = ((q) => {
      if (!q.operation) return handle(q);
      answer = done;
      return answered.then(() => handle(q));
    }) as typeof handle;
  });
  const pending = await page.evaluate((sent) => {
    const key = `fleet:dialogue:local:${sent.epoch}:global`;
    const proposals = JSON.parse(localStorage.getItem(key + ':about:draft')!);
    localStorage.setItem(key + ':about:draft', JSON.stringify(proposals.map((one: object) => ({ ...one, sent: true }))));
    localStorage.setItem(key + ':pending', JSON.stringify({ ...sent, reference: proposals[0].canonical }));
    return key + ':pending';
  }, { epoch: rig.state.epoch, conversation: 'global', operation, previous, message, draft: text });
  await poll(page);
  await expect.poll(() => !!answer).toBe(true);
  await readFiles(page);
  await expect(files).toHaveText([/ici\.txt/]);
  answer!();
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), pending)).toBe(null);
  await expect(about(page)).toHaveText('À propos de Slack');
  await expect(composer(page)).toHaveValue(text);
  await expect(files).toHaveText([/ici\.txt/]);

  // Its own message takes both.
  await composer(page).press('Enter');
  await expect(messages).toHaveCount(3);
  await expect(messages.last()).toContainText('ici.txt');
  await expect(about(page)).toHaveCount(0);
  await expect(files).toHaveCount(0);
  await expect(composer(page)).toHaveValue('');
});

test('A file whose message did not leave stays when another window has its message', { tag: '@flow' }, async ({ page }) => {
  const rig = await open(page, (board) => { board.needsYou.questions = { items: [], more: 0 }; }, true, true);
  const files = page.locator('[data-part=attachment-chip]');
  const { handle } = rig.chat;
  let lost = true;
  rig.chat.handle = (q) => (lost && q.message ? 'timeout' : handle(q));
  await composer(page).fill('Lis ce fichier');
  await addFile(page, 'ici.txt');
  await expect(files).toHaveText([/ici\.txt/]);
  await composer(page).press('Enter');
  await page.getByRole('button', { name: 'Reprendre le brouillon' }).click();
  await expect(page.getByRole('button', { name: 'Reprendre le brouillon' })).toHaveCount(0);
  lost = false;

  handle({ message: { message: 'Bonsoir', conversation: 'global', epoch: rig.state.epoch, operation: 'autre', previous: 0 } });
  const { operation, previous, message } = rig.chat.turns.at(-1)!;
  const pending = await page.evaluate((sent) => {
    const key = `fleet:dialogue:local:${sent.epoch}:global:pending`;
    localStorage.setItem(key, JSON.stringify(sent));
    return key;
  }, { epoch: rig.state.epoch, conversation: 'global', operation, previous, message, draft: 'Bonsoir' });
  await poll(page);
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), pending)).toBe(null);
  await expect(composer(page)).toHaveValue('Lis ce fichier');
  await expect(files).toHaveText([/ici\.txt/]);
});

test('A proposal with a file that is still being read waits under the next one, with its file', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = {
      items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }, { agent: 'depot', summary: 'Publication incertaine' }],
      more: 0,
    };
  }, true, true);
  await openCheck(page, 'Slack');
  const talk = request(page).getByRole('button', { name: 'M’en parler' });
  const files = page.locator('[data-part=attachment-chip]');
  await talk.click();
  await addFile(page, 'pour slack.txt');
  await name(page, 'Depot').click();
  await talk.click();
  await expect(about(page)).toHaveText('À propos de Depot');
  await readFiles(page);
  await expect(files).toHaveCount(0);
  await about(page).getByRole('button').click();
  await expect(about(page)).toHaveText('À propos de Slack');
  await expect(files).toHaveText(/pour slack\.txt/);
});

test('A file read once its message is sent, under another proposal, waits in the field of the owner', { tag: '@flow' }, async ({ page }) => {
  await holdFiles(page);
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = {
      items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }, { agent: 'depot', summary: 'Publication incertaine' }],
      more: 0,
    };
  }, true, true);
  await openCheck(page, 'Slack');
  const { handle } = rig.chat;
  let silent = true;
  rig.chat.handle = (q) => {
    const reply = handle(q);
    return silent && (q.message || q.operation) ? 'timeout' : reply;
  };
  const talk = request(page).getByRole('button', { name: 'M’en parler' });
  const files = page.locator('[data-part=attachment-chip]');
  await talk.click();
  await addFile(page, 'tard.txt');
  await composer(page).press('Enter');
  await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  await name(page, 'Depot').click();
  await talk.click();
  await expect(about(page)).toHaveText('À propos de Depot');
  await readFiles(page);
  await expect(files).toHaveCount(0);
  silent = false;
  await poll(page);
  await expect(page.locator('[data-part=message]')).toHaveCount(1);
  await expect(about(page)).toHaveText('À propos de Depot');
  await about(page).getByRole('button').click();
  await expect(about(page)).toHaveCount(0);
  await expect(files).toHaveText(/tard\.txt/);
});

test('The cross of a proposal promises the draft of the owner only when it comes back', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.needsYou.unknown = {
      items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }, { agent: 'depot', summary: 'Publication incertaine' }],
      more: 0,
    };
  }, true, true);
  await openCheck(page, 'Slack');
  const talk = request(page).getByRole('button', { name: 'M’en parler' });
  const cross = about(page).getByRole('button');
  await composer(page).fill('Où en est la démo ?');
  await talk.click();
  await composer(page).fill('Renvoie-le demain.');
  await name(page, 'Depot').click();
  await talk.click();
  await expect(about(page)).toHaveText('À propos de Depot');
  await expect(cross).toHaveAccessibleName('Retirer');
  await cross.click();
  await expect(about(page)).toHaveText('À propos de Slack');
  await expect(composer(page)).toHaveValue('Renvoie-le demain.');
  await expect(cross).toHaveAccessibleName('Retirer, et reprendre ton brouillon');
  await cross.click();
  await expect(about(page)).toHaveCount(0);
  await expect(composer(page)).toHaveValue('Où en est la démo ?');
});

for (const [width, height] of [[900, 720], [1512, 944]])
  test(`Nothing that comes moves the question, at ${width} × ${height}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    let urgent = false;
    const rig = await open(page, (board) => {
      if (urgent) board.needsYou.questions.items.unshift({ asker: 'Comptes', text: 'Bloquer les accès ce soir ?', createdAt: '2020-01-01T00:00:00Z' });
    }, true, true, {
      prepare: (chat) => {
        seedMessages(chat, 8);
        Object.assign(chat.turns.at(-1)!, { state: 'pending', reply: null, finished: null, live: { text: 'Début', steps: [] } });
      },
    });
    const pending = rig.chat.turns.at(-1)!;
    const said = page.locator('[data-part=message]');
    await expect(said).toHaveCount(8);
    await expect(words(page)).toBeInViewport({ ratio: 1 });
    const y = await top(words(page));
    const still = async (what: string) => {
      await afterWorkspaceResize(page);
      expect(await top(words(page)), what).toBeCloseTo(y, 0);
    };
    pending.live!.text = 'Un passage de plus.\n\n'.repeat(30);
    await rig.refresh();
    await expect(said.last()).toContainText('Un passage de plus.');
    await still('a reply that grows');
    Object.assign(pending, { state: 'answered', reply: 'C’est fait.', finished: Date.now() });
    await rig.refresh();
    await expect(said.last()).toContainText('C’est fait.');
    await still('a reply that ends');
    seedMessages(rig.chat, 10);
    await rig.refresh();
    await expect(said).toHaveCount(10);
    await still('new messages');
    await composer(page).pressSequentially('Une\nDeux\nTrois\nQuatre'.replaceAll('\n', ' '));
    await composer(page).fill('Une\nDeux\nTrois\nQuatre');
    await still('a text typed in the field');
    urgent = true;
    await rig.refresh();
    await expect(headline(page)).toContainText('Neuf décisions');
    await still('another request');
    await expect(words(page)).toHaveText(question);
  });

test('The conversation keeps its place where the question leaves only a blank of it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 640 });
  let asked = true;
  const rig = await open(page, (b) => { if (!asked) b.needsYou.questions.items = []; }, true, true, {
    prepare: (chat) => seedMessages(chat, 12),
  });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  const read = page.locator('[data-part=message]').nth(6);
  await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  await afterWorkspaceResize(page);
  // At this height the opening leaves the conversation from 496 to 640 px, and the composer covers it from 520 px on:
  // a message scrolled to the top of the conversation, 24 px under its edge, starts where the composer does.
  const before = await top(read);
  expect(before, 'the message starts under the field').toBeGreaterThanOrEqual(await top(page.locator('[data-part=composer]')));
  asked = false;
  await rig.refresh();
  await expect(request(page)).toContainText('Cette question n’attend plus ta réponse');
  await afterWorkspaceResize(page);
  await expect(read).toBeInViewport();
  expect(Math.abs((await top(read)) - before)).toBeLessThanOrEqual(1);
});

test('On one page the owner finds what waits after 30 minutes away, not before, and never over a draft', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  await open(page, undefined, true, true, { now, prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  const above = async () => (await top(headline(page))) - (await top(main(page)));
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  expect(await above()).toBeLessThan(24);
  await main(page).focus();
  await scroll(page, 0);
  await expect(recall(page)).toBeVisible();
  await away(page, '29:00');
  await expect(headline(page)).not.toBeInViewport();
  await expect(main(page)).toBeFocused();
  await away(page, '30:00');
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  expect(await above()).toBeLessThan(24);
  await expect(headline(page)).toBeFocused();
  await composer(page).fill('À finir');
  await scroll(page, 0);
  await away(page, '45:00');
  await expect(headline(page)).not.toBeInViewport();
  await expect(composer(page)).toHaveValue('À finir');
});

test('On one page Fleet shows what waits after 30 minutes away on another space, and keeps its place before', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  await open(page, undefined, true, true, { now, prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await scroll(page, 0);
  for (const [time, back] of [['29:00', false], ['30:00', true]] as const) {
    await visit(page, 'Mes PR');
    await away(page, time);
    await visit(page, 'Fleet');
    await expect(main(page)).toBeVisible();
    await page.clock.runFor(500);
    if (back) {
      await expect(headline(page)).toBeInViewport({ ratio: 1 });
      await expect(headline(page)).toBeFocused();
    } else await expect(headline(page)).not.toBeInViewport();
  }
  await scroll(page, 0);
  await visit(page, 'Mes PR');
  await visit(page, 'Fleet');
  await page.clock.runFor(500);
  await expect(headline(page), 'once').not.toBeInViewport();
});

test('On one page an answer given before the visit goes above what waits, from another space too', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  await open(page, undefined, true, true, { now, prepare: alone });
  const under = async () => (await top(told(page))) > (await top(headline(page)));
  await option(page).first().getByRole('radio').check();
  await card(page).getByRole('button', { name: sends }).click();
  await expect(told(page)).toContainText('Griser le bouton Exporter');
  await expect.poll(under, 'it was just given').toBe(true);
  await visit(page, 'Mes PR');
  await away(page, '30:00');
  await visit(page, 'Fleet');
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
  await expect.poll(under, 'it is of the visit before').toBe(false);
});

for (const space of ['Fleet', 'Mes PR'] as const)
  test(`A check that was chosen keeps its place under a decision that comes, until the owner is back on ${space} after 30 minutes`, { tag: '@flow' }, async ({ page }) => {
    const now = Date.parse('2026-12-15T10:00:00Z');
    await page.clock.install({ time: now });
    let decided = false;
    await open(page, (board) => {
      board.needsYou.questions = { items: decided ? board.needsYou.questions.items.slice(0, 1) : [], more: 0 };
      board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    }, true, true, { now });
    const stays = async () => {
      await expect(request(page)).toHaveAccessibleName('À vérifier');
      await expect(request(page)).toContainText('Ensuite : MCP.');
    };
    await openCheck(page);
    decided = true;
    await poll(page);
    await stays();
    // Nothing is chosen again over what is half written, nor inside one visit.
    await composer(page).fill('À finir');
    await away(page, '30:00');
    await stays();
    await composer(page).fill('');
    await away(page, '29:00');
    await stays();
    const elsewhere = space !== 'Fleet';
    if (elsewhere) await visit(page, space);
    await away(page, '30:00');
    if (elsewhere) await visit(page, 'Fleet');
    else await expect(headline(page)).toBeFocused();
    await expect(request(page)).toHaveAccessibleName('À décider');
    await expect(request(page)).toContainText('Ensuite : Slack.');
  });

test('A decision that can no longer be answered keeps its place on the next visit', { tag: '@flow' }, async ({ page }) => {
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  let asked = true;
  await open(page, (board) => { if (!asked) board.needsYou.questions.items.shift(); }, true, true, { now });
  await expect(option(page)).toHaveCount(2);
  asked = false;
  await poll(page);
  await expect(request(page)).toContainText('Cette question n’attend plus ta réponse');
  await away(page, '30:00');
  await expect(headline(page)).toBeFocused();
  await expect(request(page)).toContainText('Cette question n’attend plus ta réponse');
});

test('A lost decision names what its button leads to when a check alone is left', { tag: '@flow' }, async ({ page }) => {
  let asked = true;
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: asked ? board.needsYou.questions.items.slice(0, 1) : [], more: 0 };
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  }, true, true);
  await expect(option(page)).toHaveCount(2);
  asked = false;
  await rig.refresh();
  await expect(request(page)).toContainText('Cette question n’attend plus ta réponse');
  await awake(page);
  await card(page).getByRole('button', { name: 'Suivant : Slack' }).click();
  await expect(request(page)).toContainText('Slack');
  await expect(request(page)).not.toContainText('Cette question n’attend plus ta réponse');
});

test('The line above the field leads to what waits, not to the decision that left', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 620 });
  let asked = true;
  const rig = await open(page, (board) => {
    board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
    board.needsYou.questions = { items: asked ? board.needsYou.questions.items.slice(0, 1) : [], more: 0 };
  }, true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(option(page)).toHaveCount(2);
  await scroll(page, 0);
  await recall(page).click();
  await expect(request(page)).toHaveAccessibleName('À décider');
  asked = false;
  await rig.refresh();
  await expect(request(page)).toContainText('Cette question n’attend plus ta réponse');
  await scroll(page, 0);
  await expect(recall(page)).toHaveText('Une vérification t’attend.');
  await recall(page).click();
  await expect(request(page)).toHaveAccessibleName('À vérifier');
  await expect(headline(page)).toBeFocused();
});

test('The line above the field leads to the request in one move', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 1000 });
  await open(page, undefined, true, true, {
    prepare: (chat) => {
      alone(chat);
      seedMessages(chat, 12);
    },
  });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await scroll(page, 0);
  await expect(recall(page)).toBeVisible();
  /** Where the opening is at each frame, from the top of its page. */
  const places = await recall(page).evaluate(
    (line: HTMLElement) =>
      new Promise<number[]>((done) => {
        const seen: number[] = [];
        const look = () => {
          const page = document.querySelector('main')!.getBoundingClientRect();
          const opening = document.querySelector('[data-part=opening]')!.getBoundingClientRect();
          seen.push(Math.round(opening.top - page.top));
          if (seen.length < 20) requestAnimationFrame(look);
          else done(seen);
        };
        line.click();
        requestAnimationFrame(look);
      }),
  );
  expect(places).toEqual(places.map(() => 0));
  await expect(recall(page)).toHaveCount(0);
});

test('One line at most stands over the field, the first that applies', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 650 });
  let [paused, waits] = [false, true];
  const rig = await open(page, (board) => {
    board.paused = paused;
    board.desktop.missions = [];
    board.desktop.agents = ['Iris', 'Oscar'].map((name) => ({ name, project: 'Portail', state: 'running', fact: 'Analyse CI' }));
    if (!waits) board.needsYou.questions = { items: [], more: 0 };
  }, true, true, {
    prepare: (chat) => {
      seedMessages(chat, 8);
      Object.assign(chat.turns.at(-1)!, { state: 'pending', reply: null, finished: null });
    },
  });
  await expect(line(page)).toBeEmpty();
  for (const text of ['Vérifie la CI', 'Puis le changelog']) {
    await composer(page).fill(text);
    await composer(page).press('Enter');
    await expect(composer(page)).toHaveValue('');
  }
  await expect(line(page)).toHaveText('Deux messages partiront ensuite.Voir');
  await scroll(page, 0);
  await expect(line(page)).toHaveText('Huit décisions t’attendent.');
  paused = true;
  await rig.refresh();
  await expect(page.locator('[data-part=recall]')).toHaveCount(0);
  await expect(line(page)).toHaveText('Fleet est en pause, rien ne part.Deux messages attendent.Voir');
  paused = false;
  waits = false;
  await rig.refresh();
  await expect(line(page)).toHaveText('Deux messages partiront ensuite.Voir');
  await line(page).getByRole('button', { name: 'Voir' }).click();
  for (const left of [1, 0]) {
    await line(page).getByRole('button', { name: 'Retirer le message 1' }).click();
    await expect(line(page).getByRole('listitem')).toHaveCount(left);
  }
  /** The decision that left the reading stays until it is closed. */
  await expect(line(page)).toBeEmpty();
  await page.reload();
  await expect(line(page)).toHaveText('Iris et Oscar travaillent.');
});

test('Who works is named when nothing waits, and the number opens them alone', { tag: '@flow' }, async ({ page }) => {
  let names = ['Atlas', 'Iris', 'Oscar'];
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.desktop.missions = [];
    board.desktop.agents = [
      ...names.map((name) => ({ name, project: 'Portail', state: 'running' as const, fact: 'Analyse CI' })),
      { name: 'Brume', project: 'Docs', state: 'error' as const, fact: 'CI en échec' },
    ];
  }, true, true);
  await expect(line(page)).toHaveText('Atlas, Iris et Oscar travaillent.');
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(line(page)).toHaveText('Trois agents travaillent, dont Atlas.');
  await page.setViewportSize({ width: 1280, height: 820 });
  names = [...names, 'Sirocco'];
  await rig.refresh();
  await expect(line(page)).toHaveText('Quatre agents travaillent, dont Atlas et Iris.');
  await line(page).getByRole('button', { name: 'Quatre agents' }).click();
  const list = page.getByRole('complementary', { name: 'Au travail' });
  await expect(list.getByRole('listitem')).toHaveText(names.map((name) => new RegExp('^' + name)));
});

test('The number of who works opens as many, told apart as in its line', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    /** The catalogue has the one of the mission too. */
    board.desktop.agents = [['Iris', 'Portail'], ['Iris', 'Docs'], ['Atlas', 'Portail'], ['Oscar', 'Portail']].map(
      ([name, project]) => ({ name, project, state: 'running' as const, fact: 'Analyse CI' }),
    );
    const [mission] = board.desktop.missions;
    const [first] = mission.members;
    const pane = { ...first.pane!, agent: 'Iris', state: 'working' };
    board.desktop.missions = [{ ...mission, members: [{ ...first, project: 'Portail', state: 'working', work: null, activity: null, pane } as typeof first] }];
  }, true, true);
  await expect(line(page)).toHaveText('Quatre agents travaillent, dont Iris · Portail et Atlas.');
  await line(page).getByRole('button', { name: 'Quatre agents' }).click();
  const rows = page.getByRole('complementary', { name: 'Au travail' }).getByRole('listitem');
  await expect(rows).toHaveText([/^Iris · Portail/, /^Atlas/, /^Iris · Docs/, /^Oscar/]);
});

test('The list of who works holds them alone, and keeps one when another of its name leaves', { tag: '@flow' }, async ({ page }) => {
  let both = true;
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.desktop.missions = [];
    board.desktop.agents = [];
    board.desktop.others = [
      ...(both ? [{ session: 's0', name: 'Iris', state: 'idle' }] : []),
      ...['Iris', 'Atlas', 'Oscar', 'Sirocco'].map((name, i) => ({ session: `s${i + 1}`, name, state: 'working' })),
    ];
  }, true, true);
  await line(page).getByRole('button', { name: 'Quatre agents' }).click();
  const rows = page.getByRole('complementary', { name: 'Au travail' }).getByRole('listitem');
  const working = async () => {
    await expect(rows).toHaveCount(4);
    await expect(rows.filter({ hasText: 'Iris' })).toHaveText('Iris en cours');
  };
  await working();
  both = false;
  await poll(page);
  await working();
});

test('Two that work under one name are two, and one that is read twice is one', { tag: '@flow' }, async ({ page }) => {
  let alike = false;
  const rig = await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    /** The catalogue has the one of the mission too, and one of another project. */
    board.desktop.agents = alike ? [] : ['Portail', 'Docs'].map((project) => ({ name: 'Iris', project, state: 'running' as const, fact: 'Analyse CI' }));
    const [mission] = board.desktop.missions;
    const [first] = mission.members;
    const iris = { ...first, state: 'working', work: null, activity: null, pane: { ...first.pane!, agent: 'Iris', state: 'working' }, project: 'Portail' } as typeof first;
    board.desktop.missions = alike ? [] : ['m1', 'm2'].map((id) => ({ ...mission, id, members: [iris] }));
    board.desktop.others = alike ? ['s1', 's2'].map((session) => ({ session, name: 'Iris', state: 'working' })) : [];
  }, true, true);
  await expect(line(page)).toHaveText('Iris · Portail et Iris · Docs travaillent.');
  alike = true;
  await rig.refresh();
  await expect(line(page)).toHaveText('Iris · activité 1 sur 2 et Iris · activité 2 sur 2 travaillent.');
});

test('A pane outside the missions is not the agent of its name in one', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    board.desktop.agents = [];
    const [mission] = board.desktop.missions;
    const [first] = mission.members;
    const iris = { ...first, state: 'working', work: null, activity: null, pane: { ...first.pane!, agent: 'Iris', state: 'working' }, project: null } as unknown as typeof first;
    board.desktop.missions = [{ ...mission, members: [iris] }];
    board.desktop.others = [{ session: 's1', name: 'Iris', state: 'working' }];
  }, true, true);
  await expect(line(page)).toHaveText('Iris · Mission et Iris · Panneau hors mission travaillent.');
});

test('One of a mission hides none of two that the catalogue has under its name', { tag: '@flow' }, async ({ page }) => {
  await open(page, (board) => {
    board.needsYou.questions = { items: [], more: 0 };
    /** Two names for the daemon, one once cleaned: nothing says which of them the mission has. */
    board.desktop.agents = ['Iris', 'Iris '].map((name) => ({ name, project: 'Portail', state: 'running' as const, fact: 'Analyse CI' }));
    const [mission] = board.desktop.missions;
    const [first] = mission.members;
    const iris = { ...first, state: 'working', work: null, activity: null, pane: { ...first.pane!, agent: 'Iris', state: 'working' }, project: 'Portail' } as typeof first;
    board.desktop.missions = [{ ...mission, members: [iris] }];
    board.desktop.others = [];
  }, true, true);
  await expect(line(page).getByRole('button', { name: /^Iris/ })).toHaveCount(3);
});

test('Escape leaves one thing at a time, and nothing picked or written is lost', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, (board) => {
    Object.assign(board.desktop, { agentDialogue: true, agentSend: true });
    Object.assign(board.desktop.missions[2].members[0], {
      generation: '1'.repeat(64),
      privateRoot: 'parent',
      pane: { agent: 'Iris', state: 'working', harness: 'Codex' },
    });
  }, true, true);
  const agent = page.getByRole('complementary', { name: 'Discussion · Iris' });
  await option(page).first().click();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  await card(page).getByRole('textbox').fill('Même présentation');
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Iris');
  await page.keyboard.press('Enter');
  await expect(agent.getByRole('heading', { level: 2 })).toBeFocused();
  await composer(page).fill('À finir');
  await page.keyboard.press('Escape');
  await expect(headline(page), 'the message').toBeFocused();
  await expect(agent).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(agent, 'the page opened last').toHaveCount(0);
  await card(page).getByRole('textbox').focus();
  await page.keyboard.press('Escape');
  await expect(headline(page), 'the text of the answer').toBeFocused();
  await option(page).first().getByRole('radio').focus();
  await page.keyboard.press('Escape');
  await expect(headline(page), 'the answers').toBeFocused();
  await expect(option(page).first().getByRole('radio')).toBeChecked();
  await expect(card(page).getByRole('textbox')).toHaveValue('Même présentation');
  await expect(composer(page)).toHaveValue('À finir');
});

test('A window resized keeps the place, the focus and what is written', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await option(page).first().click();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  const field = card(page).getByRole('textbox');
  await field.fill('Même présentation');
  await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(2, 6));
  await composer(page).evaluate((el: HTMLTextAreaElement) => el.blur());
  // The window tells its size before its columns take their place: a font can come in between.
  await page.evaluate(() => addEventListener('resize', () => document.fonts.dispatchEvent(new Event('loading'))));
  for (const [width, height] of [[900, 720], [390, 844], [1280, 410], [2560, 1440], [1280, 820]]) {
    await page.setViewportSize({ width, height });
    await afterWorkspaceResize(page);
    const at = `${width} × ${height}`;
    await expect(field, at).toBeFocused();
    await expect(field, at).toHaveValue('Même présentation');
    expect(await field.evaluate((el: HTMLTextAreaElement) => [el.selectionStart, el.selectionEnd]), at).toEqual([2, 6]);
    await expect.poll(() => clear(field), at).toBe(true);
    await expect(option(page).first().getByRole('radio'), at).toBeChecked();
  }
  await main(page).focus();
  const read = page.locator('[data-part=message]').nth(4);
  await read.evaluate((el) => el.scrollIntoView({ block: 'start' }));
  await afterWorkspaceResize(page);
  for (const width of [900, 1512]) {
    await page.setViewportSize({ width, height: 820 });
    await afterWorkspaceResize(page);
    await expect(read, `${width}`).toBeInViewport();
  }
});

test('A reply that comes as the window takes another size does not hide the answer being written', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await open(page, undefined, true, true, { prepare: (chat) => seedMessages(chat, 12) });
  await expect(page.locator('[data-part=message]')).toHaveCount(12);
  await option(page).first().click();
  await card(page).getByRole('button', { name: 'Ajouter une précision' }).click();
  const field = card(page).getByRole('textbox');
  await field.fill('Même présentation');
  // The window tells its size before its columns take their place.
  await page.locator('[data-part=message]').last().evaluate((el) => addEventListener('resize', () => el.append(' Encore une ligne.')));
  for (const [width, height] of [[900, 720], [1512, 944], [900, 720]]) {
    await page.setViewportSize({ width, height });
    await afterWorkspaceResize(page);
    await expect(field, `${width} × ${height}`).toBeFocused();
    await expect(field, `${width} × ${height}`).toBeInViewport({ ratio: 1 });
  }
});

test('The line under the headline stays grey at the opening, after a click and on the return', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 720 });
  const now = Date.parse('2026-12-15T10:00:00Z');
  await page.clock.install({ time: now });
  await open(page, undefined, true, true, { now });
  await expect(option(page).first()).toBeVisible();
  await expect(headline(page)).toBeFocused();
  expect(await inked(page), 'the app opens').toBe(false);
  await page.keyboard.press('ArrowDown');
  await name(page, 'Navigation').click();
  await expect(headline(page)).toBeFocused();
  expect(await inked(page), 'a click').toBe(false);
  await page.keyboard.press('Tab');
  await page.keyboard.press('Shift+Tab');
  await expect(headline(page)).not.toBeFocused();
  await away(page, '30:00');
  await expect(headline(page)).toBeFocused();
  expect(await inked(page), 'the owner is back').toBe(false);
});

test('The line under the headline is in ink when a key gives it the focus back', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(appWindow);
  await open(page, undefined, true, true);
  const review = await reviewChoices(page);
  expect(await inked(page)).toBe(false);
  await composer(page).click();
  await page.keyboard.press('Escape');
  await expect(headline(page)).toBeFocused();
  expect(await inked(page), 'Escape').toBe(true);
  await composer(page).click();
  expect(await inked(page)).toBe(false);
  await review.getByRole('button', { name: 'Envoyer les 3 réponses' }).focus();
  await page.keyboard.press('Enter');
  await expect(told(page)).toHaveCount(3);
  await expect(headline(page)).toBeFocused();
  expect(await inked(page), 'Enter that sends').toBe(true);
});

test('The lines and the grounds of the opening reach both edges of the column', { tag: '@flow' }, async ({ page }) => {
  let left = 0;
  const rig = await open(page, (board) => { board.needsYou.questions.more = left; }, true, true, {
    prepare: (chat) => seedMessages(chat, 12),
  });
  const edges = () =>
    page.evaluate(() => {
      const side = (el: Element) => {
        const { left, width } = el.getBoundingClientRect();
        return [left, left + width].map((x) => Math.round(x * 10) / 10);
      };
      const main = document.querySelector('main')!;
      const [from, to] = side(document.querySelector('[data-part=split] > :first-child')!);
      const lane = main.offsetWidth - main.clientWidth;
      const parts = [...document.querySelectorAll('[data-part=opening], [data-part=opening] > *')];
      return { column: [from, to], lane, parts: parts.map(side) };
    });
  for (const partial of [0, 2]) {
    left = partial;
    await rig.refresh();
    for (const [width, height] of [[390, 844], [900, 720], [1200, 480], [1280, 820], [1512, 944], [2560, 1440]]) {
      await page.setViewportSize({ width, height });
      await expect(option(page).first()).toBeAttached();
      await afterWorkspaceResize(page);
      const { column, lane, parts } = await edges();
      const at = `${width} × ${height}, ${partial} left out`;
      expect(parts.length, at).toBe(partial ? 4 : 3);
      /** Between the two, the page keeps a lane for its scroll bar, as every space does. */
      const wanted = width === 900 ? [column[0], column[1] - lane] : column;
      expect(parts, at).toEqual(parts.map(() => wanted));
    }
  }
});

/** The usual morning: one decision, six subjects at work, two exchanges with the Chief. */
function morning(board: Reading) {
  board.needsYou.questions = { items: board.needsYou.questions.items.slice(0, 1), more: 0 };
  subjects(board, 6);
}
/** The busy afternoon: every request of the fixture, four checks, 25 subjects, ten exchanges. */
function afternoon(board: Reading) {
  board.needsYou.unknown = { items: [{ agent: 'slack', summary: 'Envoi Slack incertain' }], more: 0 };
  board.needsYou.blocked = { items: [{ name: 'worker-paiement' }], more: 0 };
  board.needsYou.trust = { items: [{ project: 'api' }, { project: 'docs' }], more: 0 };
  subjects(board, 25);
}
function subjects(board: Reading, count: number) {
  board.desktop.missions = [];
  board.desktop.agents = Array.from({ length: count }, (_, i) => ({
    name: `Sujet ${i + 1}`,
    project: 'Portail',
    state: i % 5 === 4 ? 'failed' : i % 3 === 2 ? 'ok' : 'running',
    fact: 'Vérifie les droits sur les dossiers partagés',
  }));
}

for (const [moment, adjust, exchanges] of [['usual morning', morning, 2], ['busy afternoon', afternoon, 10]] as const)
  test(`AC-1 · the window stays calm on the ${moment}`, { tag: '@flow' }, async ({ page }) => {
    await open(page, adjust, true, true, { prepare: (chat) => seedMessages(chat, exchanges) });
    for (const [width, height, clicks, bar] of [[390, 844, 26, 89], [1280, 820, 34, 56], [1512, 944, 34, 56], [2560, 1440, 36, 56]]) {
      await page.setViewportSize({ width, height });
      await page.reload();
      await expect(option(page).first()).toBeVisible();
      await expect(page.locator('[data-part=message]')).toHaveCount(exchanges);
      await afterWorkspaceResize(page);
      const at = `${width} × ${height}`;
      const seen = await inSight(page);
      expect(seen.bar, at).toBeGreaterThanOrEqual(48);
      expect(seen.bar, at).toBeLessThanOrEqual(bar);
      expect(seen.under, at).toBe(0);
      for (const text of seen.columns) expect(text.split(' ').length, `${at}: ${text}`).toBeLessThanOrEqual(125);
      expect(seen.clicks.length, `${at}: ${seen.clicks.join(' | ')}`).toBeLessThanOrEqual(clicks);
      expect(seen.sizes.length, `${at}: ${seen.sizes}`).toBeLessThanOrEqual(4);
      expect(seen.fields, at).toEqual(['Message à Fleet']);
      expect(await headlineEnds(page), `${at}: the headline`).toBeLessThan(0);
      for (const measure of [shapes, tinted, unmarked]) expect(await measure(page), at).toEqual([]);
      expect((await attention(page)).filter((what) => what.startsWith('mots')), at).toEqual([]);
      expect(await faint(page, 'texts'), at).toEqual([]);
      expect(await filled(page), at).toEqual([]);
    }
  });

const facts = 'Voici ce que chaque choix change pour les comptes invités, et ce que la démo montre. ';
for (const [what, options] of [
  ['a plain decision', { prepare: alone }],
  ['a text of 1,617 characters', { prepare: (chat: Chat) => {
    alone(chat);
    chat.decisions.item.text = ('On grise le bouton ? Ou on le masque ? ' + facts.repeat(20)).slice(0, 1617);
  } }],
  ['a linked decision with two images', { compare: true }],
  ['an uncertain send', {}],
] as const)
  test(`AC-2 · ${what} is in view or one click away, wherever the owner reads`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(appWindow);
    const rig = await open(page, undefined, true, true, options);
    if (what === 'an uncertain send') {
      const review = await reviewChoices(page);
      const held = rig.holdRequest('answer');
      await review.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
      await expect.poll(held.waiting).toBe(true);
      held.release('timeout');
      await expect(card(page).getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
      rig.holdRequest('decision');
    }
    seedMessages(rig.chat, 12);
    await rig.refresh();
    await expect(page.locator('[data-part=message]')).toHaveCount(12);
    /** What the question is asked with: its title, or the whole text when no sentence can be the title. */
    const asked = async () => {
      const whole = request(page).locator('[data-part=request-text]');
      if (!(await whole.count())) return words(page);
      await expect(whole, 'one question at a time').toHaveCount(1);
      return whole;
    };
    for (const [width, height] of [[390, 844], [1280, 820], [1512, 944], [2560, 1440], [1280, 410]]) {
      await page.setViewportSize({ width, height });
      await afterWorkspaceResize(page);
      for (const part of [0, 0.3, 0.6, 1]) {
        await scroll(page, part);
        const at = `${width} × ${height} at ${part}`;
        if (width >= 1200 && height >= 480) {
          const button = what === 'an uncertain send'
            ? card(page).getByRole('button', { name: 'Vérifier l’envoi' })
            : card(page).getByRole('button', { name: /^(Choisis une réponse|Continuer)$/ });
          const parts = [await asked(), ...(await option(page).all()), button, composer(page)];
          for (const el of parts) await expect(el, at).toBeInViewport({ ratio: 1 });
          expect((await button.boundingBox())!.y + (await button.boundingBox())!.height, at)
            .toBeLessThan(await top(page.locator('[data-part=composer]')));
          await expect(recall(page), at).toHaveCount(0);
          continue;
        }
        await expect.poll(async () => {
          const box = (await (await asked()).boundingBox())!;
          const from = Math.max(box.y, await top(main(page)));
          const foot = height > 480 ? await top(page.locator('[data-part=composer]')) : height;
          const acts = card(page).locator('[data-part=request-acts]');
          const to = Math.min(box.y + box.height, foot, (await acts.count()) ? await top(acts) : foot);
          const shows = to - from >= Math.min(box.height, 40);
          return shows !== (await recall(page).isVisible());
        }, at).toBe(true);
        if (!(await recall(page).isVisible())) continue;
        /** Where the field goes with the page, its line is further down, and leaves for the one of the button on the way there. */
        await recall(page).scrollIntoViewIfNeeded();
        await recall(page).click();
        await expect(await asked(), at).toBeInViewport({ ratio: 0.1 });
        /** By the line of its button the question has the keyboard, by the one over the field the headline does. */
        await expect(page.locator('[data-part=opening] :is(h1, h2):focus'), at).toHaveCount(1);
        await expect(recall(page), at).toHaveCount(0);
      }
    }
    expect(rig.chat.decisions.calls).toEqual([]);
  });

test('In a window where the field scrolls with the page, what waits comes over it without moving it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 410 });
  await open(page, undefined, true, true);
  const place = async () => (await top(composer(page))) + (await main(page).evaluate((el) => el.scrollTop));
  await expect(words(page)).toBeInViewport();
  await expect(recall(page)).toHaveCount(0);
  const before = await place();
  await scroll(page, 1);
  await expect(recall(page)).toBeVisible();
  expect(await place()).toBe(before);
});

/**
 * The window is low enough for the question to leave by the top while its answers show. With columns it never is:
 * what is under the answers is one sentence.
 */
for (const [where, width, height, text, ratio] of [
  ['on one page', 900, 600, reason, 1],
  // Its last lines and its button show together, so each press brings them back: none is the second one that sends.
  ['under a text longer than the window', 900, 600, 'On grise le bouton ? Ou on le masque ? ' + facts.repeat(16), 0.1],
] as const)
  test(`AC-2 · an answer never leaves without its question, however often it is sent, ${where}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await open(page, undefined, true, true, {
      prepare: (chat) => {
        alone(chat);
        chat.decisions.item.text = text;
      },
    });
    const asked = text === reason ? words(page) : request(page).locator('[data-part=request-text]');
    await expect(asked).toHaveCount(1);
    const send = card(page).getByRole('button', { name: /^Envoyer/ });
    const from = option(page).last().getByRole('radio');
    await headline(page).focus();
    await page.keyboard.press('2');
    await expect(from).toBeChecked();
    /** The question has just left by the top. What answers it still shows. */
    const away = async () => {
      await asked.evaluate((el) => {
        const page = el.closest('main')!;
        page.scrollTop += Math.ceil(el.getBoundingClientRect().bottom - page.getBoundingClientRect().top);
      });
      await expect(asked).not.toBeInViewport();
      for (const el of [from, send]) await expect(el).toBeInViewport({ ratio: 1 });
    };
    for (const act of [
      () => page.keyboard.press('Enter'),
      () => from.press('Enter'),
      () => send.press('Enter'),
      () => send.click(),
      () => send.click(),
    ]) {
      await away();
      await act();
      await expect(asked).toBeInViewport({ ratio });
      await expect(send).toBeInViewport({ ratio: 1 });
      const { y, height } = (await send.boundingBox())!;
      expect(y + height).toBeLessThan(await top(page.locator('[data-part=composer]')));
    }
    await page.waitForTimeout(200);
    expect(rig.chat.decisions.calls).toEqual([]);
    await send.click();
    await expect(told(page).last()).toContainText('C’est transmis');
  });

test.describe('over the keyboard of a phone held sideways', () => {
  test.use({ viewport: { width: 780, height: 360 }, isMobile: true, hasTouch: true });

  const whole =
    'On livre ce soir, avant que toute l’équipe ait relu les écrans des tarifs et des exports ? Ou on reporte à lundi, le temps de relire, de mesurer la charge et de prévenir ceux qui attendent la suite ?';
  /** What is read is above the window, or right behind the button, which stays at its foot. */
  for (const [what, text, height] of [
    ['its title', reason, 160],
    ['what it asks, that no title tells,', whole, 160],
    ['what it asks, that would be cut under its first line,', whole, 200],
  ] as const)
    for (const behind of [false, true])
      test(`AC-2 · an answer leaves once ${what} shows whole over the button${behind ? ' that hid it' : ''}`, { tag: '@flow' }, async ({ page }) => {
        await pocket(page);
        await bars(page, { top: 32, bottom: 0 });
        const rig = await open(page, undefined, true, true, {
          prepare: (chat) => {
            alone(chat);
            chat.decisions.item.text = text;
          },
        });
        const asked = text === reason ? words(page) : request(page).locator('[data-part=request-text]');
        await card(page).locator('[data-option-other]').tap();
        /** The keyboard comes with the field. */
        await page.setViewportSize({ width: 780, height });
        await page.keyboard.insertText('Ni l’un ni l’autre');
        await awake(page);
        const send = card(page).getByRole('button', { name: /^Envoyer/ });
        /** However often it leaves, it comes back first. */
        for (let i = 0; i < 2; i++) {
          await asked.evaluate((el, behind) => {
            el.closest('main')!.scrollTop += el.getBoundingClientRect().bottom - (behind ? innerHeight - 4 : 0);
          }, behind);
          await send.click();
          await expect.poll(async () => {
            const { y, height } = (await asked.boundingBox())!;
            return y >= 32 && y + height <= (await top(send));
          }).toBe(true);
        }
        expect(rig.chat.decisions.calls).toEqual([]);
        await send.click();
        await expect(told(page).last()).toContainText('C’est transmis');
        expect(rig.chat.decisions.calls).toHaveLength(1);
      });
});

/** On one page, its last answers and its button show without the question. */
const long = (chat: Chat) => {
  alone(chat);
  chat.decisions.item.options = Array.from({ length: 8 }, (_, i) => ({ key: `o${i}`, label: `Choix ${i + 1}\nUne ligne de plus` }));
};

for (const [what, width, height] of [
  ['an answer too far from its question to show with it', 390, 700],
  ['the review of linked answers in a window that holds its first question and its button, not its title', 1280, 700],
  ['an answer in columns too low to hold it with its question', 1280, 570],
  ['the review of linked answers in a window too low for it', 1280, 640],
  ['the review of linked answers in a window that shows one at a time', 1280, 500],
] as const)
  test(`AC-2 · ${what} leaves once every question has shown again`, { tag: '@flow' }, async ({ page }) => {
    const linked = what.startsWith('the review');
    await page.setViewportSize({ width, height });
    const rig = await open(page, undefined, true, true, {
      prepare: (chat) => {
        if (!linked) return long(chat);
        // Keep the first question out of sight at the foot of the compact review.
        if (height >= 640) chat.decisions.item.options[0].label += '\nContacts\nDossiers\nÉquipes\nProjets\nMessages';
      },
    });
    if (linked) await reviewChoices(page);
    else await option(page).last().click();
    await awake(page);
    const questions = linked ? card(page).locator('[data-part=request-text]') : words(page);
    const total = linked ? 3 : 1;
    const read = new Set<number>();
    const look = async () => {
      await expect(questions).toHaveCount(total);
      const shown = await questions.evaluateAll(
        (all) =>
          new Promise<number[]>((done) => {
            /** The field covers what is under it. */
            const under = innerHeight - document.querySelector('[data-part=composer]')!.getBoundingClientRect().top;
            const watch = new IntersectionObserver((entries) => {
              watch.disconnect();
              done(entries.filter((one) => one.intersectionRatio > 0.99).map(({ target }) => all.indexOf(target as HTMLElement)));
            }, { rootMargin: `0px 0px -${Math.ceil(under)}px` });
            for (const one of all) watch.observe(one);
          }),
      );
      for (const one of shown) read.add(one);
    };
    const send = card(page).getByRole('button', { name: /^Envoyer/ });
    await (linked ? card(page) : send).evaluate((el) => el.scrollIntoView({ block: 'end' }));
    await expect(questions.first()).not.toBeInViewport();
    await send.click();
    await expect(questions.first()).toBeInViewport({ ratio: 1 });
    await look();
    /** The owner goes back down to the button, and presses it again. */
    for (let press = 1; press <= total; press++) {
      await send.scrollIntoViewIfNeeded();
      await look();
      if (read.size === total) break;
      await send.click();
      await look();
    }
    expect([...read].sort()).toEqual([...Array(total).keys()]);
    await page.waitForTimeout(200);
    expect(rig.chat.decisions.calls).toEqual([]);
    await send.click();
    await expect(told(page).last()).toContainText('C’est transmis');
  });

test('AC-2 · an answer changed since its question came back brings it back again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 700 });
  const rig = await open(page, undefined, true, true, { prepare: long });
  const send = card(page).getByRole('button', { name: /^Envoyer/ });
  for (const answer of [option(page).nth(7), option(page).nth(6)]) {
    await answer.click();
    await awake(page);
    await send.evaluate((el) => el.scrollIntoView({ block: 'end' }));
    await expect(words(page)).not.toBeInViewport();
    await send.click();
    await expect(words(page)).toBeInViewport({ ratio: 1 });
  }
  await page.waitForTimeout(200);
  expect(rig.chat.decisions.calls).toEqual([]);
  await send.click();
  await expect(told(page).last()).toContainText('C’est transmis');
});
