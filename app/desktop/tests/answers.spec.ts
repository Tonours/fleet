import { expect, test, type Locator, type Page } from '@playwright/test';
import type { Receipt } from '../src/decisions';
import type { Answered } from '../src/dialogue';
import { beside, cause, day, guests, morning, name, now, place, portal, rule, search } from './beside';
import { awake, faint, headline, hide, open, plus, poll, request, reviewChoices, seedMessages, sends, shapes, tinted, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris' });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Chat = Awaited<ReturnType<typeof day>>['chat'];

const told = (page: Page) => page.locator('[data-part=answered]');
/** The line that asks, under the first name of an exchange. */
const asking = (page: Page) => told(page).locator(':scope > h3 + p');
const turns = (page: Page) => page.locator('[data-part=message]');
const older = (page: Page) => page.getByRole('button', { name: 'Messages précédents' });
const newer = (page: Page) => page.getByRole('button', { name: 'Messages suivants' });
const top = async (el: Locator) => (await el.boundingBox())!.y;
const ink = (el: Locator) => el.evaluate((one) => getComputedStyle(one).color);

/** A moment of the day of the fixture, in Paris. */
const at = (time: string, date = '2026-12-16') => Date.parse(`${date}T${time}:00+01:00`);
const every = (minutes: number, count: number, from: number) =>
  Array.from({ length: count }, (_, i) => from + i * minutes * 60_000);

/** Messages to the Chief, sent at these times. */
function say(chat: Chat, ...times: number[]) {
  const before = chat.turns.length;
  seedMessages(chat, before + times.length);
  times.forEach((sent, i) => Object.assign(chat.turns[before + i], { sent, finished: sent }));
}

/** What the owner answered in a terminal. The daemon keeps it with its question. */
const given = (id: string, time: number, more?: Partial<Answered>): Answered => ({
  id,
  decision: id,
  at: new Date(time).toISOString(),
  thread: search.id,
  asker: search.slug,
  question: `Question ${id} ?`,
  answer: `Réponse ${id}.`,
  state: 'delivered',
  ...more,
});

/** The conversation from its first line: « Tour n » for a message, the question of an exchange, and what waits. */
const lived = (page: Page) =>
  page.locator('[data-part=transcript]').evaluate((list) =>
    [...list.querySelectorAll(':scope > article, :scope > [data-part=opening]')].map((el) =>
      el.matches('article') ? (/Tour \d+|(?<=demande\u00a0: ).*?\?/.exec(el.textContent!)?.[0] ?? '…') : 'opening',
    ),
  );
const past = async (page: Page) => (await lived(page)).filter((one) => one !== 'opening');

/** Sends the first answer to what waits. */
async function answers(page: Page) {
  await awake(page);
  await request(page).getByRole('radio').first().check();
  await awake(page);
  await request(page).getByRole('button', { name: sends }).click();
}
const asked = 'On corrige la cause de la panne, ou on retire le test ?';
const askedNext = 'On met les filtres au-dessus de la liste, ou à gauche ?';

/** The reply to the answer is lost, and its draft too: only the operation is left when the app opens again. */
async function forget(page: Page) {
  await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
  await page.evaluate(() => {
    for (const key of Object.keys(localStorage)) if (key.endsWith(':draft')) localStorage.removeItem(key);
  });
}

const clear = async (page: Page) =>
  (await plus(page)).getByRole('menuitem', { name: 'Effacer l’affichage' }).click();

for (const [width, height] of [[390, 844], [1512, 944], [2560, 1440]])
  test(`AC-19 · what the owner answered is there once the app opens again, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { chat } = await day(page, { ...morning(), prepare: (chat) => say(chat, at('08:00'), at('08:30')) });
    await answers(page);
    await expect(told(page)).toHaveCount(1);
    chat.state.answers!.push(given('terminal', at('08:10')));
    say(chat, at('08:50'));
    await poll(page);
    await expect(told(page)).toHaveCount(2);
    await expect(turns(page)).toHaveCount(3);
    const drawn = await told(page).allInnerTexts();
    const lines = drawn.map((text) => text.split('\n').filter((line) => line.trim()));
    expect(lines).toEqual([
      [
        ...['f_', 'Chief', 'Filtres de recherche te demande\u00a0: Question terminal ?', 'Réponse terminal.'],
        ...['f_', 'Chief', '08:10', 'C’est transmis à l’agent.'],
      ],
      [
        ...['f_', 'Chief', `Reparer la ci te demande\u00a0: ${asked}`, 'Lire la demande', 'Corriger la cause'],
        ...['f_', 'Chief', '08:45', 'C’est transmis à l’agent.'],
      ],
    ]);
    await page.reload();
    await expect(turns(page)).toHaveCount(3);
    expect(await told(page).allInnerTexts()).toEqual(drawn);
    const all = ['Tour 0', 'Question terminal ?', 'Tour 1', asked, 'Tour 2'];
    expect(await lived(page)).toEqual(width >= 1200 ? ['opening', ...all] : [...all, 'opening']);
  });

for (const [width, height] of [[900, 720], [1512, 944]])
  test(`The copy of the daemon changes nothing in the exchange that shows, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { chat, calls } = await day(page, {
      subjects: [portal, guests, search],
      asks: [cause, place],
      prepare: (chat) => {
        say(chat, ...every(1, 12, at('08:20')));
        chat.state.answers = undefined;
      },
    });
    await answers(page);
    await expect(told(page)).toContainText('C’est transmis à l’agent.');
    await expect(request(page).getByRole('heading', { level: 2 })).toHaveText(askedNext);
    await expect(request(page).getByRole('radio').first()).toBeVisible();
    const exchange = (await told(page).elementHandle())!;
    await exchange.evaluate((el) => Promise.all(el.getAnimations({ subtree: true }).map((one) => one.finished)));
    const seen = () =>
      told(page).evaluate((el) => {
        const { top, height } = el.getBoundingClientRect();
        const order = [...el.parentElement!.children].indexOf(el);
        return { text: el.textContent, top, height, order, moves: el.getAnimations().length };
      });
    const before = await seen();
    const { id, of: thread, text } = cause;
    const copy = given(id, now, { thread, asker: portal.slug, question: text.slice(0, 60) + '…', answer: 'Corriger la cause' });
    chat.state.answers = [copy];
    const read = () => calls.filter((call) => call.conversation).length;
    for (let n = 0; n < 2; n++) {
      const count = read();
      await poll(page);
      await expect.poll(read).toBeGreaterThan(count);
    }
    expect(await seen()).toEqual(before);
    expect(await exchange.evaluate((el) => el.isConnected)).toBe(true);
    await expect(told(page)).toHaveCount(1);
  });

test('An answer has the time of the daemon, so it shows on one page only', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await day(page, {
    subjects: [portal, guests, search],
    asks: [cause, place],
    prepare: (chat) => say(chat, at('08:00'), at('08:30')),
  });
  await page.clock.setSystemTime(now + 3_600_000);
  await answers(page);
  await expect(told(page)).toHaveCount(1);
  await expect(request(page).getByRole('heading', { level: 2 })).toHaveText(askedNext);
  chat.decisions.flags.committed = now + 1_800_000;
  await answers(page);
  await expect(told(page)).toHaveCount(2);
  say(chat, ...every(1, 21, now + 60_000));
  await poll(page);
  await expect(turns(page)).toHaveCount(20);
  const newest = await past(page);
  expect(newest.slice(-2)).toEqual(['Tour 22', askedNext]);
  await expect(told(page)).toHaveCount(1);
  await older(page).click();
  await expect(turns(page)).toHaveCount(3);
  expect(await past(page)).toEqual(['Tour 0', 'Tour 1', asked, 'Tour 2']);
  await newer(page).click();
  await expect(turns(page)).toHaveCount(20);
  expect(await past(page)).toEqual(newest);
});

for (const [width, height] of [[900, 720], [1512, 944]])
  test(`An answer of last week is on its own page, and one before every message on the oldest, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const { chat } = await day(page, {
      subjects: [portal, search],
      prepare(chat) {
        say(chat, ...every(24 * 60, 5, at('10:00', '2026-12-05')), ...every(1, 20, at('08:00')));
        chat.state.answers = [
          given('ancienne', at('09:00', '2026-12-01')),
          given('semaine', at('18:00', '2026-12-08')),
          given('jour', at('08:01') + 30_000),
        ];
      },
    });
    await expect(turns(page)).toHaveCount(20);
    expect((await past(page)).slice(0, 4)).toEqual(['Tour 5', 'Tour 6', 'Question jour ?', 'Tour 7']);
    await expect(told(page)).toHaveCount(1);
    await older(page).click();
    await expect(turns(page)).toHaveCount(5);
    expect(await past(page)).toEqual([
      ...['Question ancienne ?', 'Tour 0', 'Tour 1', 'Tour 2', 'Tour 3', 'Question semaine ?', 'Tour 4'],
    ]);
    await expect(told(page).last()).toContainText('Chief8 déc.');
    chat.state.answers!.push(given('neuve', now));
    await newer(page).click();
    await expect(turns(page)).toHaveCount(20);
    await expect(told(page)).toHaveCount(2);
    expect((await past(page)).at(-1)).toBe('Question neuve ?');
  });

test('A page tells 200 answers at most, the latest, and says so once it holds as many', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await day(page, {
    subjects: [portal, search],
    prepare(chat) {
      say(chat, at('06:00'), at('08:30'));
      chat.state.answers = every(0.5, 201, at('06:10')).map((time, i) => given(String(i), time));
    },
  });
  const full = 'Cette page montre 200 réponses au plus, les plus récentes.';
  await expect(told(page)).toHaveCount(200);
  expect((await past(page)).slice(0, 2)).toEqual(['Tour 0', 'Question 1 ?']);
  await expect(page.getByText(full)).toHaveCount(1);
  await expect(told(page).first()).toContainText(full);
  chat.state.answers!.splice(0, 2);
  await poll(page);
  await expect(told(page)).toHaveCount(199);
  await expect(page.getByText(full)).toHaveCount(0);
});

test('An exchange names its agent and opens it, or says « Un agent » once Fleet has deleted it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  await day(page, {
    subjects: [portal, search],
    prepare(chat) {
      chat.state.answers = [
        given('vivant', at('08:10')),
        given('disparu', at('08:20'), { thread: 'gone', asker: null }),
        given('dehors', at('08:30'), { thread: null, asker: 'revue-du-soir' }),
        given('ticket', at('08:40'), { thread: portal.id, asker: 'prd-1234-export-csv' }),
      ];
    },
  });
  await expect(asking(page)).toHaveText([
    'Filtres de recherche te demande\u00a0: Question vivant ?',
    'Un agent te demande\u00a0: Question disparu ?',
    'Revue du soir te demande\u00a0: Question dehors ?',
    'Export csv te demande\u00a0: Question ticket ?',
  ]);
  await expect(told(page).nth(1)).toContainText('C’est transmis à l’agent.');
  for (const n of [1, 2]) await expect(told(page).nth(n).getByRole('button')).toHaveCount(0);
  await expect(name(page)).toContainText(portal.agent);
  await expect(asking(page).nth(3).getByText('Export csv', { exact: true })).toHaveAttribute('title', 'Export csv · PRD-1234');
  await told(page).nth(0).getByRole('button', { name: 'Filtres de recherche' }).click();
  await expect(name(page)).toContainText(search.agent);
  await expect(beside(page).getByRole('button', { name: /^Fermer / })).toBeVisible();
});

test('Two agents of one name are told apart in the exchanges, and each name opens its own agent', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const twin = { ...search, id: 't9', agent: 'Zoé', project: 'clients', pr: undefined };
  const together = { decision: 'ensemble' };
  await day(page, {
    subjects: [portal, search, twin],
    prepare(chat) {
      chat.state.answers = [
        given('premier', at('08:10'), together),
        given('second', at('08:10'), { ...together, thread: twin.id, state: 'pending' }),
      ];
    },
  });
  await expect(asking(page)).toHaveText([
    'portail/filtres-de-recherche te demande\u00a0: Question premier ?',
    'clients/filtres-de-recherche te demande\u00a0: Question second ?',
  ]);
  await expect(told(page).nth(1).locator(':scope > :last-child > p')).toHaveText([
    'C’est transmis à portail/filtres-de-recherche.',
    'clients/filtres-de-recherche aura ta réponse à son réveil.',
  ]);
  await told(page).nth(1).getByRole('button', { name: 'clients/filtres-de-recherche' }).click();
  await expect(name(page)).toHaveAttribute('title', 'Zoé · clients');
});

test('An answer that the daemon tells says that its agent sleeps, then that the agent has it', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await day(page, {
    subjects: [portal, search],
    prepare(chat) {
      chat.state.answers = [
        given('endormi', at('08:10'), { state: 'pending' }),
        given('fini', at('08:20'), { state: 'unreachable' }),
        given('sans agent', at('08:30'), { thread: null, state: null }),
      ];
    },
  });
  const ends = (n: number) => told(page).nth(n).locator(':scope > :last-child > p');
  await expect(ends(0)).toHaveText('L’agent aura ta réponse à son réveil.');
  await expect(ends(1)).toHaveText('Son agent n’est plus joignable, ta réponse est gardée.');
  await expect(ends(2)).toHaveText('Ta réponse est enregistrée.');
  chat.state.answers![0].state = 'delivered';
  await poll(page);
  await expect(ends(0)).toHaveText('C’est transmis à l’agent.');
});

for (const colorScheme of ['light', 'dark'] as const)
  test(`A long question that the daemon cut unfolds in place, and keeps the shapes of the app, ${colorScheme}`, { tag: '@flow' }, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const question = (rule.text + ' ').repeat(9).slice(0, 1999) + '…';
    const answer = 'unTrèsLongMotQuiNeSeCoupeNullePart'.repeat(20);
    await day(page, {
      subjects: [portal, guests],
      prepare(chat) {
        say(chat, at('08:00'));
        chat.state.answers = [given('longue', at('08:10'), { thread: guests.id, asker: guests.slug, question, answer })];
      },
    });
    for (const [width, height] of [[390, 844], [1512, 944], [2560, 1440]]) {
      await page.setViewportSize({ width, height });
      await expect(asking(page)).toHaveText('Droits des invites attend ta décision.');
      const whole = told(page).locator('details p');
      await expect(whole).toBeHidden();
      await told(page).getByText('Lire la demande').click();
      await expect(whole).toHaveText(question);
      expect(await ink(whole), 'a text to read is in full ink').toBe(await ink(page.locator('body')));
      const wide = await told(page).evaluate((el) =>
        [el, ...el.querySelectorAll('*')].filter((x) => x.scrollWidth > x.clientWidth + 1 && x.clientWidth).map((x) => x.tagName),
      );
      expect(wide, `${width}`).toEqual([]);
      for (const measure of [shapes, tinted, unmarked]) expect(await measure(page), `${width}`).toEqual([]);
      expect(await faint(page, 'texts'), `${width}`).toEqual([]);
      await told(page).getByText('Lire la demande').click();
    }
  });

test('Clearing the view hides the exchanges with the messages, also once the app opens again', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await day(page, {
    ...morning(),
    prepare(chat) {
      say(chat, at('08:00'), at('08:30'));
      chat.state.answers!.push(given('avant', at('07:50')), given('entre', at('08:10')), given('ensuite', at('08:40')));
    },
  });
  await answers(page);
  await expect(told(page)).toHaveCount(4);
  await clear(page);
  await expect(turns(page)).toHaveCount(0);
  await expect(told(page)).toHaveCount(0);
  await page.reload();
  await expect(page.getByText('Historique masqué sur ce poste.')).toBeVisible();
  await expect(told(page)).toHaveCount(0);

  /** Given in a terminal at the very time of the last one that was hidden. */
  const last = Math.max(...chat.state.answers!.map((one) => Date.parse(one.at)));
  chat.state.answers!.push(given('même', last));
  await poll(page);
  await expect(told(page)).toHaveCount(1);
  expect(await past(page)).toEqual(['Question même ?']);
  await clear(page);
  await expect(told(page)).toHaveCount(0);
  await page.reload();
  await expect(page.getByText('Historique masqué sur ce poste.')).toBeVisible();
  await expect(told(page)).toHaveCount(0);

  chat.state.answers!.push(given('neuve', at('08:46')));
  await poll(page);
  await expect(told(page)).toHaveCount(1);
  expect(await past(page)).toEqual(['Question neuve ?']);
  say(chat, at('08:50'));
  await poll(page);
  await expect(turns(page)).toHaveCount(1);
  expect(await past(page)).toEqual(['Question neuve ?', 'Tour 2']);
  await page.reload();
  await expect(turns(page)).toHaveCount(1);
  expect(await past(page)).toEqual(['Question neuve ?', 'Tour 2']);

  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(told(page)).toHaveCount(6);
  await page.reload();
  await expect(turns(page)).toHaveCount(3);
  await expect(told(page)).toHaveCount(6);
});

test('A view cleared before the daemon told the answers hides those given before its last message', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await day(page, {
    subjects: [portal, search],
    prepare(chat) {
      say(chat, at('08:00'), at('08:30'));
      chat.state.answers = undefined;
    },
  });
  await expect(turns(page)).toHaveCount(2);
  await clear(page);
  await expect(turns(page)).toHaveCount(0);
  const mark = () =>
    page.evaluate(() => localStorage.getItem(Object.keys(localStorage).find((key) => key.endsWith(':cleared'))!));
  expect(await mark()).toBe('2');
  chat.state.answers = [given('avant', at('07:50')), given('entre', at('08:10')), given('ensuite', at('08:40'))];
  say(chat, at('08:50'));
  await page.reload();
  await expect(turns(page)).toHaveCount(1);
  expect(await past(page)).toEqual(['Question ensuite ?', 'Tour 2']);
});

test('Clearing the view keeps a message that waits for its reply, alone', { tag: '@flow' }, async ({ page }) => {
  await day(page, {
    subjects: [portal, search],
    prepare(chat) {
      say(chat, at('08:00'), at('08:30'));
      Object.assign(chat.turns[1], { state: 'pending', reply: null, finished: null });
      chat.state.answers = [given('entre', at('08:10')), given('ensuite', at('08:40'))];
    },
  });
  await expect(told(page)).toHaveCount(2);
  await clear(page);
  await expect(told(page)).toHaveCount(0);
  await expect(turns(page)).toHaveCount(1);
  await page.reload();
  await expect(turns(page)).toHaveCount(1);
  await expect(told(page)).toHaveCount(0);
});

test('On one page an answer given in a terminal comes under what waits, and joins the past at the next opening', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { chat } = await day(page, {
    ...morning(),
    prepare(chat) {
      say(chat, ...every(5, 6, at('08:00')));
      chat.state.answers!.push(given('tôt', at('08:12')));
    },
  });
  await expect(turns(page)).toHaveCount(6);
  expect(await lived(page)).toEqual([
    ...['Tour 0', 'Tour 1', 'Tour 2', 'Question tôt ?', 'Tour 3', 'Tour 4', 'Tour 5', 'opening'],
  ]);
  const words = request(page).getByRole('heading', { level: 2 });
  await expect(words).toBeInViewport({ ratio: 1 });
  const y = await top(words);
  chat.state.answers!.push(given('neuve', at('08:46')), given('entretemps', at('08:22')));
  await poll(page);
  await expect(told(page)).toHaveCount(3);
  const before = ['Tour 0', 'Tour 1', 'Tour 2', 'Question tôt ?', 'Tour 3', 'Tour 4', 'Question entretemps ?', 'Tour 5'];
  expect(await lived(page)).toEqual([...before, 'opening', 'Question neuve ?']);
  expect(await top(words)).toBeCloseTo(y, 0);
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward('30:00');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect.poll(() => lived(page)).toEqual([...before, 'Question neuve ?', 'opening']);
  await expect(headline(page)).toBeInViewport({ ratio: 1 });
});

for (const lost of [false, true])
  test(`The app opens again beside the agent that was answered last, and beside nobody until it knows${lost ? ', without the words of the answer' : ''}`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 1512, height: 944 });
    const { chat, calls, holdRequest } = await day(page, { ...morning(), asks: [place] });
    chat.decisions.flags.lost = lost;
    await answers(page);
    if (lost) await forget(page);
    else await expect(told(page)).toHaveCount(1);
    const held = holdRequest('conversation');
    const count = calls.length;
    await page.reload();
    await expect.poll(held.waiting).toBe(true);
    const found = () => calls.slice(count).some(({ decision }) => !!decision && 'operation' in decision);
    await expect.poll(found).toBe(lost);
    await expect(beside(page)).toHaveText('DiscussionChargement…');
    held.release(chat.handle({ conversation: { epoch: 'demo', conversation: 'global' } }));
    await expect(told(page)).toContainText(askedNext);
    await expect(name(page)).toHaveText('Nora');
  });

test('The second column does not wait for an answer that nobody tells', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const { chat } = await day(page, { ...morning(), asks: [place] });
  await answers(page);
  await expect(told(page)).toHaveCount(1);
  const { handle } = chat;
  chat.handle = (q) => (q.conversation ? 'rejected' : handle(q));
  await page.reload();
  await expect(name(page)).toHaveText('Iris');
  chat.handle = handle;
  chat.state.answers = undefined;
  await page.reload();
  await expect(name(page)).toHaveText('Iris');
});

test('After an absence the second column holds the last one answered, here or in a terminal', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const terminal = (id: string, time: string, { id: thread, slug: asker } = guests, more?: Partial<Answered>) =>
    given(id, at(time), { thread, asker, ...more });
  const together = { decision: 'ensemble' };
  const { chat, holdRequest } = await day(page, {
    ...morning(),
    asks: [place],
    prepare(chat) {
      say(chat, ...every(1, 21, at('08:00')));
      chat.state.answers!.push(terminal('ancienne', '07:50', portal), terminal('tôt', '08:10'));
    },
  });
  const away = async () => {
    await page.evaluate(() => window.dispatchEvent(new Event('blur')));
    await page.clock.fastForward('30:00');
    await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  };
  await answers(page);
  await expect(told(page)).toHaveCount(2);
  const held = holdRequest('conversation');
  await away();
  /** The first reading of the visit chooses the page: what comes later is news. */
  await expect.poll(held.waiting).toBe(true);
  held.release(chat.handle({ conversation: { epoch: 'demo', conversation: 'global' } }));
  await expect(name(page)).toHaveText('Filtres de recherche');
  /** Given at once: the first one counts, as in this window. One given alone is not of them, even at the same time. */
  chat.state.answers!.push(
    terminal('seule', '08:50', portal),
    terminal('ensemble 1', '08:50', guests, together),
    terminal('ensemble 2', '08:50', portal, together),
  );
  await poll(page);
  await expect(told(page)).toHaveCount(5);
  await expect(name(page), 'news turn no page').toHaveText('Filtres de recherche');
  await older(page).click();
  /** A list waits for the older page. One line alone is refused at once while the five of the newest page still show. */
  await expect(asking(page)).toHaveText([/Question ancienne \?/]);
  await away();
  await expect(name(page), 'an older page takes nothing back').toHaveText('Oscar');
});

test('After an absence the second column waits for the conversation, unless the window stayed in view', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const { chat, holdRequest } = await day(page, {
    ...morning(),
    asks: [],
    prepare: (chat) => { chat.state.answers = [given('avant', at('08:10'))]; },
  });
  await expect(name(page)).toContainText('Nora');
  await hide(page, true);
  chat.state.answers!.push(given('pendant', at('08:50'), { thread: guests.id, asker: guests.slug }));
  await page.clock.fastForward('30:00');
  const held = holdRequest('conversation');
  await hide(page, false);
  await expect.poll(held.waiting).toBe(true);
  await expect(name(page), 'until then').toContainText('Nora');
  held.release(chat.handle({ conversation: { epoch: 'demo', conversation: 'global' } }));
  await expect(name(page)).toContainText('Oscar');
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  chat.state.answers!.push(given('ensuite', at('09:20')));
  await page.clock.fastForward('30:00');
  await expect(told(page)).toHaveCount(3);
  holdRequest('conversation');
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(name(page), 'at once').toContainText('Nora');
});

test('After an absence in view, an older page does not say who was answered last', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const { chat } = await day(page, {
    ...morning(),
    asks: [],
    prepare(chat) {
      say(chat, ...every(1, 21, at('08:00')));
      chat.state.answers = [given('ancienne', at('07:50'))];
    },
  });
  await expect(told(page), 'the newest page has none').toHaveCount(0);
  await older(page).click();
  await expect(asking(page)).toHaveText([/Question ancienne \?/]);
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  chat.state.answers!.push(given('voisine', at('07:55')), given('pendant', at('08:50'), { thread: guests.id, asker: guests.slug }));
  await page.clock.fastForward('30:00');
  await expect(asking(page), 'the older page was read since').toHaveText([/Question ancienne \?/, /Question voisine \?/]);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(asking(page)).toHaveText([/Question pendant \?/]);
  await expect(name(page)).toContainText('Oscar');
});

test('After an absence the page of an agent stays when it was answered at once with another one', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const { chat } = await day(page, {
    ...morning(),
    asks: [],
    prepare: (chat) => { chat.state.answers = [given('avant', at('08:10'))]; },
  });
  await expect(name(page)).toContainText('Nora');
  await headline(page).blur();
  await page.evaluate(() => window.dispatchEvent(new Event('blur')));
  const together = { decision: 'ensemble' };
  chat.state.answers!.push(
    given('ensemble 1', at('08:50'), { ...together, thread: guests.id, asker: guests.slug }),
    given('ensemble 2', at('08:50'), together),
  );
  await page.clock.fastForward('30:00');
  await expect(told(page)).toHaveCount(3);
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(headline(page), 'the visit starts').toBeFocused();
  await expect(name(page)).toContainText('Nora');
});

/** Three linked questions, answered at 08:45 by the clock of the daemon, in a window where they show whole when read again. */
async function linked(page: Page) {
  await page.setViewportSize({ width: 1280, height: 820 });
  return open(page, undefined, true, true, { now, prepare: (chat) => { chat.decisions.flags.committed = now; } });
}

test('Answers sent together are told together, in the order of their decision, and once what became of them', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await linked(page);
  await (await reviewChoices(page)).getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await expect(told(page)).toHaveCount(3);
  await expect(page.getByText(/^C’est transmis/)).toHaveText('C’est transmis aux agents.');
  const drawn = await told(page).allInnerTexts();
  expect(chat.state.answers!.map(({ id, answer }) => [id, answer])).toEqual([
    ['q0', 'Griser le bouton Exporter\nMême présentation'],
    ['hint', 'Infobulle'],
    ['screens', 'Contacts\nDossiers'],
  ]);
  for (const [i, words] of ['Même présentation', 'Infobulle', 'Dossiers'].entries()) expect(drawn[i]).toContain(words);
  await page.reload();
  await expect(told(page)).toHaveCount(3);
  expect(await told(page).allInnerTexts()).toEqual(drawn);
});

test('An answer found again without its words gets them from the daemon', { tag: '@flow' }, async ({ page }) => {
  const { chat } = await linked(page);
  const kept = chat.state.answers;
  const review = await reviewChoices(page);
  chat.decisions.flags.lost = true;
  await review.getByRole('button', { name: 'Envoyer les 3 réponses' }).click();
  await forget(page);
  chat.state.answers = undefined;
  await page.reload();
  await expect(told(page)).toHaveText(/^f_Chief08:45C’est transmis à Interface et API\.$/);
  chat.state.answers = kept;
  await poll(page);
  await expect(told(page)).toHaveCount(3);
  await expect(told(page).first()).toContainText('Griser le bouton Exporter');
  await expect(page.getByText(/^C’est transmis/)).toHaveCount(1);
  await expect(told(page).last()).toContainText('C’est transmis aux agents.');
});

for (const [width, height] of [[390, 844], [1512, 944]])
  test(`An answer is kept when Fleet deletes the agent asleep that waited for it, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    const failures: string[] = [];
    page.on('pageerror', (error) => failures.push(error.message));
    await page.setViewportSize({ width, height });
    let recipient: Receipt['recipients'][number] = { thread: guests.id, label: guests.slug, state: 'pending' };
    const { subjects } = await day(page, {
      ...morning(),
      asks: [cause, rule],
      prepare({ decisions }) {
        const { handle } = decisions;
        decisions.handle = (q) => {
          const reply = handle(q);
          return typeof reply === 'object' && 'recipients' in reply ? { ...reply, recipients: [recipient] } : reply;
        };
      },
    });
    // The oldest question comes first.
    await expect(request(page)).toContainText('Droits des invites attend ta décision.');
    await answers(page);
    const became = (words: string) => page.getByText(words, { exact: true }).filter({ visible: true });
    await expect(told(page)).toContainText('L’agent aura ta réponse à son réveil.');
    // One page says it above what waits next too.
    await expect(became('Droits des invites aura ta réponse à son réveil.')).toHaveCount(width === 390 ? 1 : 0);
    // The receipt keeps the id of the thread, and has no name to join.
    recipient = { ...recipient, label: null, state: 'unreachable' };
    subjects.splice(subjects.findIndex(({ id }) => id === guests.id), 1);
    await poll(page);
    await expect(told(page)).toContainText('Son agent n’est plus joignable, ta réponse est gardée.');
    await expect(became('Son agent n’est plus joignable, ta réponse est gardée.')).toHaveCount(width === 390 ? 2 : 1);
    await expect(request(page)).toContainText(asked);
    expect(failures).toEqual([]);
  });

const lists: [string, Answered[] | undefined][] = [
  ['an older daemon', undefined],
  ['a malformed list', [given('bonne', at('08:10')), given('fausse', at('08:20'), { at: 'hier' })]],
];
for (const [what, list] of lists)
  test(`AC-13 · with ${what} the messages show, and the exchanges of this window with them`, { tag: '@flow' }, async ({ page }) => {
    const { chat, calls } = await day(page, { ...morning(), prepare: (chat) => say(chat, at('08:00'), at('08:30')) });
    const { handle } = chat;
    chat.handle = (q) => {
      const reply = handle(q);
      return q.conversation && typeof reply === 'object' ? { ...reply, answers: list } : reply;
    };
    await page.reload();
    await expect(turns(page)).toHaveCount(2);
    await expect(told(page)).toHaveCount(0);
    await answers(page);
    await expect(told(page)).toHaveCount(1);
    const count = calls.length;
    await poll(page);
    await expect.poll(() => calls.slice(count).filter((call) => call.conversation).length).toBeGreaterThan(0);
    await page.clock.runFor(200);
    await expect(told(page)).toHaveCount(1);
    await expect(told(page)).toContainText('Corriger la cause');
    await expect(turns(page)).toHaveCount(2);
  });
