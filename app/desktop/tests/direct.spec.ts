import { expect, test, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import type { AgentMessage } from '../src/dialogue';
import { beside, day, morning, name, now, put } from './beside';
import { caretAt, climb, drag, faint, filled, lift, poll, raw, roll, shapes, tinted, unmarked, visit } from './rig';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

const text = 'Quel test échoue ?';
/** Nothing stops the owner, and nobody waits. */
const calm = '';
const working = 'En file · l’agent finit d’abord son travail';

/** The field for Nora, alive, then at rest. */
const field = (page: Page) => page.getByRole('textbox', { name: 'Message direct à Nora' });
const atRest = (page: Page) => beside(page).getByRole('button', { name: /^Écrire à l’agent/ });
const chief = (page: Page) => page.getByRole('button', { name: /^Message à Fleet/ });
const talk = (page: Page) => beside(page).getByRole('region', { name: 'Conversation de l’agent' });
/** Where each message of the owner is. */
const states = (page: Page) => talk(page).getByRole('article').getByRole('status');
/** The line above the field that shows. */
const line = (page: Page) => beside(page).locator('[data-part=line]:not([hidden] *)');
const says = (page: Page, words: string) => expect(line(page)).toHaveText(words, { useInnerText: true });
/** Where the discussion and the field are. */
const places = async (page: Page) =>
  Promise.all([talk(page), beside(page).locator('.composer-box:not([hidden] *)')].map((part) => part.boundingBox()));
const way = (page: Page, label: string) => line(page).getByRole('button', { name: label }).click();

/** Opens the page of Nora, by its name. */
async function opens(page: Page) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Nora');
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Nora');
  await expect(name(page)).toBeFocused();
}

/** Brings its field alive. On one page it is already. */
async function writes(page: Page) {
  await opens(page);
  if (await atRest(page).count()) await page.keyboard.press('Enter');
  await expect(field(page)).toBeVisible();
  await says(page, calm);
}

/** A message that Fleet has. */
function kept({ chat }: Day, more: Partial<AgentMessage> = {}) {
  const seq = chat.direct.length + 1;
  const message: AgentMessage = {
    ...{ mission: 'parent', thread: 't2', generation: createHash('sha256').update('t2').digest('hex') },
    ...{ seq, operation: 'op-' + seq, message: text, sent: now, received: null, answered: null, reply: null },
    ...more,
  };
  chat.direct.push(message);
  return message;
}

/** The operation that this device keeps until its receipt. */
const pending = (page: Page) =>
  page.evaluate(() => Object.entries(localStorage).find(([key]) => key.endsWith(':pending'))![1].replace('retry:', ''));

/** What Fleet was asked about messages, but for the requests that a flow held. Looking for a receipt has no text. */
const asked = ({ calls }: Day) =>
  calls.flatMap(({ 'agent-message': one }) => (one ? [{ operation: one.operation, message: one.message }] : []));

/** Acts, then answers in the place of Fleet. */
async function answers(rig: Day, reason: unknown, act: () => Promise<void>, meanwhile = async () => {}) {
  const held = rig.holdRequest('agent-message');
  await act();
  await expect.poll(held.waiting).toBe(true);
  await meanwhile();
  held.release(reason);
}

/** Acts, then answers one reading of the discussion in the place of Fleet, and holds the next one: what it says stays. */
async function reads(rig: Day, answer: unknown, act = async () => {}) {
  const held = rig.holdRequest('agent-history');
  await act();
  await expect.poll(held.waiting).toBe(true);
  held.release(answer);
  return rig.holdRequest('agent-history');
}

test('A message says where it is, once, from its sending to its answer, and nothing moves the field', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  let pane = { state: 'working', harness: 'codex' };
  const rig = await day(page, {
    ...morning(),
    adjust: (board) => void Object.assign(board.desktop.missions[2].members[0].pane!, pane),
  });
  await writes(page);
  const before = await places(page);
  /** One state for each message, one line above the field, and both in their place. */
  const shows = async (told: string[], stop = calm) => {
    await expect(states(page)).toHaveText(told);
    await says(page, stop);
    await expect(beside(page).getByText(text).filter({ visible: true })).toHaveCount(1);
    expect(await places(page)).toEqual(before);
  };

  await field(page).fill(text);
  const held = rig.holdRequest('agent-message');
  await field(page).press('Enter');
  await shows(['Envoi…']);
  await expect(field(page)).toHaveValue('');
  const place = await states(page).elementHandle();
  const message = kept(rig, { operation: await pending(page) });
  held.release({ version: 1, message });
  await shows([`${working} 08:45`]);
  expect(await place!.evaluate((el) => el.isConnected), 'its state changes in place').toBe(true);
  await expect(field(page)).toBeFocused();

  const heldBySomethingElse = [{ harness: 'claude' }, { state: 'idle' }];
  for (const next of heldBySomethingElse) {
    pane = { state: 'working', harness: 'pi' };
    await poll(page);
    await shows([`${working} 08:45`]);
    pane = { ...pane, ...next };
    await poll(page);
    await shows(['En file 08:45']);
  }
  message.received = now + 1000;
  await page.clock.runFor(2000);
  await shows(['Remis à l’agent 08:45']);
  Object.assign(message, { answered: now + 2000, reply: 'Celui du **formulaire**.' });
  await page.clock.runFor(2000);
  await shows(['Répondu 08:45']);
  await expect(talk(page).locator('strong').filter({ hasText: 'formulaire' })).toBeVisible();
});

test('A slash offers the skills of its own harness, and writes one as that harness reads it', { tag: '@flow' }, async ({ page }) => {
  await day(page, {
    ...morning(),
    adjust: ({ desktop }) => {
      desktop.skills = true;
      Object.assign(desktop.missions[2].members[0].pane!, { harness: 'codex' });
    },
  });
  await writes(page);
  await field(page).pressSequentially('Lance /p');
  const list = page.getByRole('listbox', { name: 'Commandes et skills' });
  await expect(list.getByRole('option')).toHaveCount(1);
  await expect(list).not.toContainText('Commandes');
  await page.keyboard.press('Tab');
  await expect(field(page)).toHaveValue('Lance $plan-implement ');
  await expect(field(page)).toBeFocused();
  await page.keyboard.press('ControlOrMeta+z');
  await page.keyboard.type('l');
  await expect(field(page), 'undone, the name goes on').toHaveValue('Lance /pl');
});

for (const width of [1512, 900])
  test(`A message sent leads down to the end, and its answer shows there unless the owner goes up, ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 720 });
    const passages = 'Un passage de plus.\n\n'.repeat(40);
    let at = now;
    const says = (words: string) => ({ thread: 't2', id: words, source: 'agent' as const, at: at++, text: words + '\n\n' + passages });
    const rig = await day(page, { ...morning(), prepare: (chat) => void chat.stream.push(says('Avant.')) });
    await writes(page);
    const view = (to?: number) =>
      talk(page).evaluate(async (el, to) => {
        if (to !== undefined) el.scrollTop = to;
        /** Sizes are told in a frame that the window draws, after its scroll. The clock of a test has frames of its own. */
        await new Promise<void>((done) => new ResizeObserver((_, sizes) => (sizes.disconnect(), done())).observe(el));
        return { top: el.scrollTop, left: Math.round(el.scrollHeight - el.clientHeight - el.scrollTop) };
      }, to);
    /** The agent says one thing more, and the page reads it. */
    const more = async (words: string) => {
      const { top } = await view();
      rig.chat.stream.push(says(words));
      await page.clock.runFor(2000);
      await expect(talk(page).getByText(words, { exact: true })).toBeAttached();
      return { before: top, ...(await view()) };
    };

    await expect(talk(page).getByText('Avant.', { exact: true })).toBeAttached();
    expect((await view(0)).left).toBeGreaterThan(200);
    await field(page).fill(text);
    const held = rig.holdRequest('agent-message');
    await field(page).press('Enter');
    await expect(states(page)).toHaveText(['Envoi…']);
    expect((await view()).left).toBeLessThan(2);
    const message = kept(rig, { operation: await pending(page) });
    held.release({ version: 1, message });
    Object.assign(message, { received: now, answered: now, reply: 'Celui du formulaire.\n\n' + passages });
    await page.clock.runFor(2000);
    await expect(states(page)).toHaveText(['Répondu 08:45']);
    expect((await view()).left).toBeLessThan(2);
    expect((await more('Je le corrige.')).left).toBeLessThan(2);

    /** A scroll begun before a message leaves ends after it. */
    await field(page).fill('Encore un point.');
    const rolls = roll(talk(page), -200, 40);
    await expect.poll(async () => (await view()).left).toBeGreaterThan(100);
    await field(page).press('Enter');
    await rolls;
    expect((await more('Je reprends.')).left).toBeLessThan(2);

    /** The scroll bar moves it at once. */
    await field(page).fill('Et un dernier.');
    const ends = roll(talk(page), -60, 20);
    await expect.poll(async () => (await view()).left).toBeGreaterThan(100);
    await field(page).press('Enter');
    await ends;
    await drag(talk(page), -40, 15);
    expect((await view()).left).toBeGreaterThan(300);
    await view(1e6);

    const { top } = await view();
    await view(top - 300);
    const stays = await more('Il passe.');
    expect(stays.top).toBe(stays.before);
    await view(1e6);
    expect((await more('Je pousse.')).left).toBeLessThan(2);

    /** Who goes up slowly as it writes is not taken back, even if a busy window tells of it once more has come. */
    for (const [rest, busy] of [[0, 0], [700, 0], [0, 600], [700, 600]]) {
      expect((await climb(talk(page), '[data-target]', [2, 1], { rest, busy })).by, `a rest of ${rest} ms, busy for ${busy} ms`).toBe(12);
      await roll(talk(page), 60, 5);
    }
    expect(await lift(talk(page), '[data-target]', [0])).toEqual({ by: -28, left: 0 });
    expect((await lift(talk(page), '[data-target]', [0, 1, 9, 30, 60])).by).toBe(100);
    await view(1e6);
    await talk(page).evaluate((el) => {
      addEventListener('scroll', (event) => event.stopImmediatePropagation(), { capture: true, once: true });
      el.dispatchEvent(new WheelEvent('wheel', { deltaY: -30 }));
      el.scrollTop -= 30;
      const content = el.lastElementChild as HTMLElement;
      content.style.minHeight = `${content.offsetHeight + 40}px`;
    });
    expect((await view()).left).toBe(70);
    await view(1e6);

    /** A busy window tells that they are back there after the agent went on. */
    await view((await view()).top - 300);
    await talk(page).evaluate((el) => {
      addEventListener('scroll', (event) => event.stopImmediatePropagation(), { capture: true, once: true });
      el.scrollTop = el.scrollHeight;
    });
    await more('Je relis.');
    await talk(page).dispatchEvent('scroll');
    expect((await view()).left).toBeLessThan(2);

    /** Past the end as it was, and still far from the new one, they read. */
    const { top: ended } = await view();
    await view(ended - 300);
    await talk(page).evaluate((el, to) => {
      addEventListener('scroll', (event) => event.stopImmediatePropagation(), { capture: true, once: true });
      (el.lastElementChild as HTMLElement).style.minHeight = `${el.scrollHeight + 4000}px`;
      el.scrollTop = to;
    }, ended + 1000);
    expect((await view()).top).toBe(ended + 1000);
  });

test('A message that cannot leave stays in the field, under the reason, until it is written again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  await field(page).fill(text);
  await answers(rig, 'rejected', () => page.keyboard.press('Enter'));
  await says(page, 'Envoi refusé. Vérifie le destinataire.');
  await expect(states(page)).toHaveCount(0);
  await expect(field(page)).toHaveValue(text);
  await expect(field(page)).toBeFocused();
  await expect.poll(() => filled(page)).toEqual(['Envoyer à Nora']);

  await page.keyboard.press('End');
  await page.keyboard.type(' Merci.');
  await says(page, calm);
  await field(page).fill('é'.repeat(4097));
  await expect(beside(page).getByText('1 caractère de trop, 8 Ko au plus')).toBeVisible();
  await page.keyboard.press('Enter');
  await expect(states(page)).toHaveCount(0);
  await field(page).fill('é'.repeat(4096));
  await says(page, calm);
  await page.keyboard.press('Enter');
  await expect(states(page)).toHaveText([`${working} 08:45`]);
  await expect(talk(page).getByText('é'.repeat(4096))).toHaveCount(1);
  expect(rig.chat.direct).toHaveLength(1);
});

test('A message that may have left is looked for, then sent again as the same one', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  const before = await places(page);
  const enter = () => page.keyboard.press('Enter');
  const check = () => way(page, 'Vérifier le reçu');
  const again = () => way(page, 'Réessayer le même envoi');
  const missing = 'Aucun reçu pour le moment. Vérifier le reçu Réessayer le même envoi';

  await field(page).fill(text);
  await answers(rig, 'timeout', enter);
  await says(page, 'Envoi à vérifier. Vérifier le reçu');
  const operation = await pending(page);
  await page.keyboard.type('Et ensuite ?');
  await enter();
  await expect(field(page), 'the next one waits for it').toHaveValue('Et ensuite ?');
  await expect(beside(page).getByRole('button', { name: 'Envoyer à Nora' })).toBeDisabled();
  await answers(rig, 'timeout', check, () => expect(states(page)).toHaveText(['À vérifier']));
  await says(page, 'Confirmation indisponible. Vérifier le reçu');
  await check();
  await says(page, missing);
  await answers(rig, 'rejected', again, () => expect(states(page)).toHaveText(['Envoi…']));
  await says(page, 'Nouvel essai refusé. Vérifie le reçu du premier envoi. Vérifier le reçu');
  await check();
  await says(page, missing);
  expect(await places(page)).toEqual(before);
  await expect.poll(() => filled(page)).toEqual([]);
  expect(asked(rig)).toEqual([{ operation }, { operation }]);
  expect(rig.chat.direct).toEqual([]);

  await again();
  await expect(states(page)).toHaveText([`${working} 08:45`]);
  await says(page, calm);
  expect(asked(rig).slice(2)).toEqual([{ operation, message: text }]);
  expect(rig.chat.direct).toHaveLength(1);
  await expect(field(page)).toHaveValue('Et ensuite ?');
  await expect(field(page)).toBeFocused();
});

for (const did of ['wrote', 'sent'])
  test(`A message sent again is the one that the discussion shows, whatever another window ${did} since`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 944 });
    const rig = await day(page, morning());
    await writes(page);
    await field(page).fill(text);
    await answers(rig, 'timeout', () => page.keyboard.press('Enter'));
    const operation = await pending(page);
    /** Even one that is too long to leave. */
    const other = did === 'sent' ? 'Et le tri ?' : 'Et le tri ? '.repeat(700);
    const changes: Record<string, string> = { [text]: other, ...(did === 'sent' && { [operation]: 'op-2' }) };
    await page.evaluate((changes) => {
      for (const [key, value] of Object.entries(localStorage)) if (changes[value]) localStorage.setItem(key, changes[value]);
    }, changes);
    for (const space of ['Mes PR', 'Fleet'] as const) await visit(page, space);
    await expect(states(page)).toHaveText(['À vérifier']);
    await way(page, 'Vérifier le reçu');
    await way(page, 'Réessayer le même envoi');
    await expect(states(page)).toHaveText([`${working} 08:45`]);
    expect(asked(rig).at(-1)).toEqual(did === 'sent' ? { operation: 'op-2', message: other } : { operation, message: text });
    await expect(field(page)).toHaveValue(did === 'sent' ? '' : other);
  });

test('A message in doubt is never sent again to an agent that has finished since', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  await field(page).fill(text);
  await answers(rig, 'timeout', () => page.keyboard.press('Enter'));
  put('merged', rig.subjects[2]);
  await poll(page);
  await expect(beside(page).getByRole('button', { name: 'Demander une suite au Chief…' })).toBeVisible();
  await way(page, 'Vérifier le reçu');
  await expect(line(page).getByRole('button', { name: 'Réessayer le même envoi' })).toBeDisabled();
  expect(asked(rig).filter((one) => one.message)).toEqual([]);
  expect(rig.chat.direct).toEqual([]);
});

test('A message whose text is lost can be given up, and is never sent again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  await field(page).fill(text);
  await answers(rig, 'timeout', () => page.keyboard.press('Enter'));
  await says(page, 'Envoi à vérifier. Vérifier le reçu');
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) if (key.endsWith(':draft')) localStorage.removeItem(key);
  });
  for (const _ of 'xx') await page.keyboard.press('Escape');
  await expect(name(page)).not.toHaveText('Nora');
  await opens(page);
  await page.keyboard.press('Enter');
  await says(page, 'Envoi à vérifier. Vérifier le reçu');
  await way(page, 'Vérifier le reçu');
  await says(
    page,
    'Aucun reçu pour le moment. Le brouillon a été effacé. Un envoi en cours peut encore arriver. Vérifier le reçu Quitter la vérification',
  );
  await way(page, 'Quitter la vérification');
  await says(page, calm);
  await expect(field(page)).toBeFocused();
  await page.keyboard.type('Montre-moi les filtres.');
  await expect(field(page)).toHaveValue('Montre-moi les filtres.');
  expect(asked(rig).filter((one) => one.message)).toEqual([]);
  expect(rig.chat.direct).toEqual([]);
});

test('At rest the field says that a message is not confirmed, and forgets the one that is', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  await field(page).fill(text);
  const held = rig.holdRequest('agent-message');
  await page.keyboard.press('Enter');
  await expect.poll(held.waiting).toBe(true);
  await chief(page).click();
  await expect(states(page)).toHaveText(['Envoi…']);
  await says(page, '');
  held.release('timeout');
  await says(page, 'Envoi à vérifier.');
  await expect(states(page)).toHaveText(['À vérifier']);
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');

  await atRest(page).click();
  const checked = rig.holdRequest('agent-message');
  await way(page, 'Vérifier le reçu');
  await expect.poll(checked.waiting).toBe(true);
  await chief(page).click();
  await says(page, '');
  checked.release({ version: 1, message: kept(rig, { operation: await pending(page) }) });
  await expect(atRest(page)).toHaveText('Écrire à l’agent…');
  await says(page, '');
});

test('A private message and its answer are on the page of their agent only', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 1440 });
  const rig = await day(page, morning());
  const texts = ['Le mot de passe est framboise.', 'Compris : cassis.'];
  kept(rig, { message: texts[0], received: now, answered: now + 1000, reply: texts[1] });
  /** Everything the window holds, its names and its tooltips too, but the page of Nora. */
  const elsewhere = () =>
    page.evaluate(() => {
      const copy = document.documentElement.cloneNode(true) as HTMLElement;
      copy.querySelector('[aria-label="Discussion · Nora"] [aria-label="Conversation de l’agent"]')?.remove();
      return copy.outerHTML;
    });
  const nowhere = async () => expect(await elsewhere()).not.toMatch(/framboise|cassis/);
  /** What shows of it. */
  const both = async (count: number) => {
    for (const text of texts) await expect(page.getByText(text).filter({ visible: true })).toHaveCount(count);
    await nowhere();
  };
  await page.clock.runFor(4000);
  await both(0);
  expect(rig.calls.filter((call) => call['agent-history']?.target?.thread === 't2')).toEqual([]);

  await opens(page);
  await both(1);
  await page.keyboard.press('Enter');
  await expect(field(page)).toBeFocused();
  await both(1);
  await chief(page).click();
  await page.clock.runFor(4000);
  await both(1);

  for (const word of ['framboise', 'cassis']) {
    await page.keyboard.press('Control+k');
    await page.getByRole('searchbox').fill(word);
    await expect(page.getByRole('dialog')).toContainText(`Aucun résultat pour « ${word} ».`);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Oscar');
  await page.keyboard.press('Enter');
  await expect(name(page)).toHaveText('Oscar');
  await both(0);
  await opens(page);
  await both(1);

  rig.subjects[2].state = 'resolved';
  await poll(page);
  await expect(field(page)).toHaveCount(0);
  await expect(atRest(page)).toHaveCount(0);
  await both(1);
  await beside(page).getByRole('button', { name: 'Demander une suite au Chief…' }).click();
  await expect(page.getByRole('textbox', { name: 'Message à Fleet' })).toBeFocused();
  await nowhere();
});

test('A message wakes an agent that sleeps, on a page that stays open until its session is replaced', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const { slug } = morning().subjects[2];
  /** Without a pane it has the name of its work. */
  const named = 'Filtres de recherche';
  /** Fleet sends a session and a pane only while the agent is awake. */
  const asleep = { state: 'sleeping', session: null, pane: null };
  const awake = (session: string) => ({ state: 'working', session, pane: { agent: 'Nora', state: 'working', harness: 'codex' } });
  let nora: object = asleep;
  const rig = await day(page, {
    ...morning(),
    prepare: ({ turns }) =>
      void turns.push({
        ...{ seq: 1, operation: 'names', conversation: 'global', previous: 0, recipient: 'chief-of-staff', profileIdentity: null },
        ...{ message: 'Où en est la recherche ?', sent: now - 60_000, state: 'answered', reply: `\`${slug}\` attend.`, finished: now - 50_000 },
      }),
    adjust: (board) => void Object.assign(board.desktop.missions[2].members[0], nora),
  });
  await page.getByRole('link', { name: 'Ouvrir le fil ' + slug }).click();
  await expect(name(page)).toHaveText(named);
  await page.keyboard.press('Enter');
  await page.keyboard.type(text);
  await page.keyboard.press('Enter');
  await expect(states(page)).toHaveText(['En file 08:45']);
  await page.keyboard.type('Et le tri ?');
  for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
  const [before, box] = [await places(page), await page.evaluateHandle(() => document.activeElement as HTMLTextAreaElement)];
  /** The same field, with the draft and the caret where the owner left them. */
  const stays = async () => {
    expect(await box.evaluate((el) => [el === document.activeElement, el.value, el.selectionStart])).toEqual([true, 'Et le tri ?', 7]);
    expect(await places(page)).toEqual(before);
  };
  /** The next reading, with this agent. */
  const next = async (told: object, title: string) => {
    nora = told;
    await poll(page);
    await expect(name(page)).toHaveText(title);
    await stays();
  };

  const [message] = rig.chat.direct;
  message.received = now + 1000;
  await next(awake('s1'), 'Nora');
  await page.clock.runFor(2000);
  await expect(states(page)).toHaveText(['Remis à l’agent 08:45']);
  Object.assign(message, { answered: now + 2000, reply: 'Celui du formulaire.' });
  await page.clock.runFor(2000);
  await expect(states(page)).toHaveText(['Répondu 08:45']);
  await expect(talk(page)).toContainText('Celui du formulaire.');
  await stays();

  await next(asleep, named);
  await next(awake('s2'), 'Nora');
  await page.keyboard.press('Enter');
  await expect(states(page)).toHaveText(['Répondu 08:45', `${working} 08:45`]);
  const sent = rig.calls.flatMap((call) => call['agent-message']?.target ?? []);
  expect(sent).toEqual(Array(2).fill({ thread: message.thread, generation: message.generation, root: message.mission }));

  await page.keyboard.type('Merci.');
  nora = awake('s3');
  await poll(page);
  await expect(line(page)).toContainText('Cette activité a changé ou ne figure plus dans le dernier relevé.');
  await expect(line(page)).toContainText('Ton brouillon est gardé.');
  await expect(field(page)).toHaveCount(0);
  await expect(atRest(page)).toHaveAttribute('aria-disabled', 'true');
  await expect(atRest(page)).toContainText('Merci.');
  await expect(atRest(page).locator('.lucide-arrow-up'), 'it sends nothing').toBeHidden();
  await expect(states(page)).toHaveText(['Répondu 08:45', `${working} 08:45`]);
  const read = () => rig.calls.filter((call) => call['agent-history'] || call['agent-stream']).length;
  const then = read();
  await page.clock.runFor(4000);
  expect(read()).toBe(then);
});

test('A private thread that cannot be read shows nothing of another one, keeps the draft and can be read again', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  const message = kept(rig, { received: now, answered: now + 1000, reply: 'La sienne.' });
  await writes(page);
  await expect(talk(page)).toContainText('La sienne.');
  await chief(page).click();
  const found = { version: 1, live: true, more: false, messages: [message] };
  const foreign = { ...message, thread: 't1', reply: 'Celle d’un autre.' };
  const next = await reads(rig, { ...found, messages: [foreign] }, async () => {
    await atRest(page).click();
    await field(page).fill('Et le tri ?');
  });
  await says(page, 'Lecture du fil privé impossible. Ton brouillon est gardé. Actualiser le fil');
  await expect(talk(page)).not.toContainText('Celle d’un autre.');
  await expect(beside(page).getByRole('button', { name: 'Envoyer à Nora' })).toBeDisabled();
  await expect.poll(next.calls, 'it reads again by itself').toBe(1);
  await way(page, 'Actualiser le fil');
  await expect.poll(next.calls, 'and at once for the owner').toBe(2);
  next.release(found);
  await expect(talk(page)).toContainText('La sienne.');
  await says(page, calm);
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toHaveValue('Et le tri ?');
});

test('The line names what stops a message, and says when a draft is kept', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  let host: object = { agentStream: false };
  const rig = await day(page, { ...morning(), adjust: (board) => void Object.assign(board.desktop, host) });
  const only = 'Seuls les messages directs sont disponibles sur cet hôte.';
  await opens(page);
  await expect(beside(page)).toContainText(only);
  await page.keyboard.press('Enter');
  await expect(beside(page)).toContainText(only);
  await says(page, calm);
  await field(page).fill('Et le tri ?');
  const stopped = async (words: string) => {
    await says(page, words);
    await expect(field(page)).toHaveValue('Et le tri ?');
    await expect(beside(page).getByRole('button', { name: 'Envoyer à Nora' })).toBeDisabled();
  };
  const nothing = { version: 1, live: true, messages: [], more: false };
  const over = await reads(rig, { ...nothing, live: false });
  await stopped('Travail terminé ou indisponible · Lecture seule. Ton brouillon est gardé.');
  await expect(field(page)).not.toBeEditable();
  over.release(nothing);
  await says(page, calm);

  host = { agentSend: false };
  await poll(page);
  await stopped('Envoi indisponible · Lecture seule. Ton brouillon est gardé.');
  await expect(field(page)).not.toBeEditable();
  const unread = await reads(rig, 'timeout');
  await stopped('Lecture du fil privé impossible. Ton brouillon est gardé. Actualiser le fil');
  unread.release(nothing);
  await stopped('Envoi indisponible · Lecture seule. Ton brouillon est gardé.');

  host = {};
  await poll(page);
  await says(page, calm);
  await page.evaluate(() => (Storage.prototype.setItem = () => { throw new Error('full'); }));
  await field(page).press('End');
  await page.keyboard.type(' Merci.');
  await says(page, 'Brouillon en mémoire uniquement.');
  await page.keyboard.press('Enter');
  await expect(field(page)).toHaveValue(/^Et le tri \? Merci\./);
  expect(asked(rig)).toEqual([]);
});

test('A pause of Fleet leaves the field with its text and its caret, and says why nothing leaves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 944 });
  let paused = false;
  const rig = await day(page, { ...morning(), adjust: (board) => void Object.assign(board, { paused }) });
  await writes(page);
  await field(page).fill(text);
  await caretAt(field(page), 1);
  paused = true;
  await poll(page);
  await expect(beside(page)).toContainText('Fleet en pause · Discussion suspendue.');
  await expect(beside(page).getByRole('button', { name: 'Envoyer à Nora' })).toBeDisabled();
  await page.keyboard.press('Enter');
  paused = false;
  await poll(page);
  await says(page, calm);
  await expect(field(page)).toHaveValue(text);
  await expect(field(page)).toBeFocused();
  await expect.poll(() => field(page).evaluate((el: HTMLTextAreaElement) => el.selectionStart)).toBe(1);
  expect(asked(rig)).toEqual([]);
});

for (const [width, height] of [
  [390, 844],
  [1512, 944],
  [2560, 1440],
])
  test(`Every state of a message is whole and calm at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const rig = await day(page, { ...morning(), asks: [] });
    const path = 'src/recherche/filtres/barre-de-filtres-avec-compteur-et-remise-a-zero-et-tri-par-date.test.tsx';
    kept(rig, { sent: now - 60_000, received: now - 50_000, answered: now - 40_000, reply: 'Oui. ' + path });
    kept(rig, { message: `${'Relis les trois cas du support. '.repeat(20)}\n\n${path}`, received: now });
    kept(rig);
    await writes(page);
    const looks = async () => {
      for (const check of [shapes, tinted, faint, unmarked, raw]) expect(await check(page), check.name).toEqual([]);
      expect(await faint(page, 'texts')).toEqual([]);
      expect((await filled(page)).length).toBeLessThanOrEqual(1);
      const cut = await beside(page).evaluate((page) => {
        const { left, right } = page.getBoundingClientRect();
        return [...page.querySelectorAll('article, article *, [data-part=line] *, .composer-box *')]
          .filter((el) => el.getClientRects().length && !el.closest('.sr-only'))
          .filter((el) => {
            const box = el.getBoundingClientRect();
            const inside = getComputedStyle(el).display === 'inline' || el.scrollWidth <= el.clientWidth + 1;
            return box.left < left - 1 || box.right > right + 1 || !inside;
          })
          .map((el) => el.tagName.toLowerCase() + ' · ' + el.textContent!.slice(0, 40));
      });
      expect(cut).toEqual([]);
      const heights = await beside(page)
        .locator('[data-part=line] button, .composer-box button')
        .filter({ visible: true })
        .evaluateAll((all) => all.map((el) => el.getBoundingClientRect().height));
      expect(Math.min(...heights), 'a finger needs 44 px').toBeGreaterThanOrEqual(width < 521 ? 44 : 20);
    };
    await expect(states(page)).toHaveText([/Répondu/, /Remis à l’agent/, /l’agent finit d’abord son travail/]);
    const written = (words: string) =>
      talk(page).locator('p').filter({ hasText: words }).last().evaluate((el) => {
        const { fontSize, lineHeight, color } = getComputedStyle(el);
        return [fontSize, lineHeight, color];
      });
    expect(await written('Relis les trois cas'), 'the owner reads as the agent').toEqual(await written('Oui.'));
    await looks();

    await field(page).fill(text);
    await answers(rig, 'timeout', () => field(page).press('Enter'), async () => {
      await expect(states(page).last()).toHaveText('Envoi…');
      await looks();
    });
    await says(page, 'Envoi à vérifier. Vérifier le reçu');
    await looks();
    await way(page, 'Vérifier le reçu');
    await expect(line(page)).toContainText('Aucun reçu pour le moment.');
    await looks();
  });

test('A refused send re-reads a draft written by another window while it was in flight', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const rig = await day(page, morning());
  await writes(page);
  await field(page).fill('Ancien message');
  await answers(
    rig,
    'rejected',
    () => field(page).press('Enter'),
    async () => {
      await expect(states(page).last()).toHaveText('Envoi…');
      await page.evaluate(() => {
        const key = Object.keys(localStorage).find((k) => k.endsWith(':draft') && !k.includes(':next:') && !k.includes(':about:') && !k.includes(':pasted:'))!;
        const oldValue = localStorage.getItem(key);
        localStorage.setItem(key, 'Brouillon autre fenêtre');
        window.dispatchEvent(new StorageEvent('storage', { key, oldValue, newValue: 'Brouillon autre fenêtre', storageArea: localStorage }));
      });
    },
  );
  await expect(field(page)).toHaveValue('Brouillon autre fenêtre');
  await field(page).focus();
  await page.keyboard.type(' suite');
  await expect(field(page)).toHaveValue('Brouillon autre fenêtre suite');
});
