import { expect, test, type Page } from '@playwright/test';
import { beside, cause, day, guests, name, news, night, now, put, rule, rush, search, subjects, type Subject } from './beside';
import { awake, faint, filled, headline, here, inSight, poll, request, seedMessages, sends, shapes, tinted, tool, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

const sizes = { 390: 844, 1280: 820, 1512: 944, 2560: 1440 };
/** What the Chief told when the app opened, then what ended or failed since. */
const opening = (page: Page) => page.getByRole('main').locator('[data-part=return]');
const since = (page: Page) => page.locator('[data-part=news]');
/** On a phone, opens Échange so the transcript is shown. */
async function showTalk(page: Page, width: number) {
  if (width >= 900) return;
  const open = page.locator('[data-part=open-exchange]');
  if (await open.isVisible()) await open.click();
}
/** Its sentences, without its signature. */
const said = async (page: Page, part = opening(page)) => (await part.locator('p').allInnerTexts()).map((text) => text.trim());
const chief = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const direct = (page: Page) => page.getByRole('textbox', { name: /^Message direct à / });
/** A page that a number or a name opens. */
const opened = (page: Page, title: string) => page.getByRole('complementary', { name: title });
async function clear(page: Page) {
  await page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' }).click();
  await page.getByRole('menuitem', { name: 'Effacer l’affichage' }).click();
}

const failure = 'Factures en double est en échec, son agent s’en occupe.';
const told = [
  `${failure} Depuis hier soir, Navigation au clavier et Photo de profil ont fini. Trois autres avancent, quatre n’ont pas bougé.`,
  'J’ai tranché deux questions pour toi.',
];

const reads = ({ calls }: Day) => calls.flatMap(({ read }) => (read?.space === 'feed' ? [read] : []));
const marks = (rig: Day) => reads(rig).filter(({ mark }) => mark);
const point = (seq: number) => ({ epoch: 'demo', seq, witness: 'demo' + seq });

/** The owner answers, writes to the Chief or to an agent, or opens one. */
const acts = {
  async 'An answer'(page: Page) {
    const close = page.locator('[data-part=close-exchange]');
    if (await close.isVisible()) await close.click();
    await request(page).getByRole('radio').first().check();
    await awake(page);
    await request(page).getByRole('button', { name: sends }).click();
  },
  async 'A message'(page: Page) {
    await chief(page).fill('Où en est la recherche ?');
    await chief(page).press('Enter');
    await expect(chief(page)).toHaveValue('');
    /** Until Fleet has it, it is the last thing on the page: what is told meanwhile stays above it. */
    await expect(page.locator('[data-part=message]').last()).not.toContainText('Envoi…');
  },
  async 'An agent opened'(page: Page) {
    await opening(page).getByRole('button', { name: /^Factures en double/ }).click();
    await expect(name(page)).toContainText('Maud');
  },
  async 'A direct message'(page: Page) {
    await acts['An agent opened'](page);
    await direct(page).fill('Quel test échoue ?');
    await direct(page).press('Enter');
    await expect(direct(page)).toHaveValue('');
    /** Leaves its field. The next one closes its page. */
    await page.keyboard.press('Escape');
  },
};

/** The owner leaves the window for this long. */
async function away(page: Page, minutes = 30) {
  await page.evaluate(() => void window.dispatchEvent(new Event('blur')));
  await page.clock.fastForward(minutes * 60_000);
  await page.evaluate(() => void window.dispatchEvent(new Event('focus')));
}

/** The app reads the board by itself, three times more. */
async function goesOn(page: Page, boards: () => number) {
  const then = boards() + 3;
  await expect.poll(async () => (await page.clock.runFor(5000), boards())).toBeGreaterThanOrEqual(then);
}

/** A subject moves after what was read: it stands elsewhere, and the journal says so. */
function moves(rig: Day, seq: number, ...subjects: Subject[]) {
  rig.state.latest = seq;
  const { threads } = news(subjects, {}, seq);
  const others = rig.chat.state.moved!.threads.filter(({ thread }) => !threads.some((row) => row.thread === thread));
  rig.chat.state.moved!.threads = [...threads, ...others];
}
const subject = ({ subjects }: Day, slug: string) => subjects.find((one) => one.slug === slug)!;
/** Its line says 08:44 once this reading of the lists is drawn. The board alone does not change its time. */
function again(rig: Day, { id }: Subject) {
  rig.chat.state.moved!.threads.find(({ thread }) => thread === id)!.at = new Date(now - 60_000).toISOString();
}

for (const width of [1280, 1512] as const)
  test(`AC-4 · one message tells what moved, in view beside the question, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const { chat } = await day(page, night());
    await expect(opening(page)).toHaveCount(1);
    expect(await said(page)).toEqual(told);
    await expect(opening(page).getByRole('heading')).toHaveText(/^f_Chief08:45$/);
    const { options } = cause;
    for (const seen of [
      request(page).getByRole('heading', { level: 2 }),
      ...options!.map((_, i) => request(page).getByRole('radio').nth(i)),
      request(page).getByRole('button', { name: 'Choisis une réponse' }),
      opening(page),
    ])
      await expect(seen).toBeInViewport({ ratio: 1 });
    await expect(page.getByRole('button', { name: 'Lu', exact: true })).toHaveCount(0);
    expect(chat.state.dispatches, 'no provider runs to write it').toBe(0);
    for (const check of [shapes, tinted, faint, unmarked, filled]) expect(await check(page), check.name).toEqual([]);
  });

test('What the Chief says starts 4 px under its signature, by itself or in a reply', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 1) });
  await expect(opening(page)).toHaveCount(1);
  const signed = page.locator('[data-part=transcript]').getByRole('heading', { name: /^Chief/ });
  await expect(signed).toHaveCount(2);
  const gaps = await signed.evaluateAll((all) =>
    all.map((el) => el.nextElementSibling!.getBoundingClientRect().top - el.getBoundingClientRect().bottom),
  );
  for (const gap of gaps) expect(gap).toBeCloseTo(4, 1);
});

for (const [title, today, sentence] of [
  ['usual morning', night, 'Factures en double est en échec, son agent s’en occupe.'],
  ['busy afternoon', rush, 'Trois PR ont aussi bougé.'],
  ['busy afternoon with a question that no sentence tells', () => rush(rule), 'Trois PR ont aussi bougé.'],
] as const)
  test(`AC-1 · on a phone Échange in the ${title} is calm down to the last sentence`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: sizes[390] });
    await day(page, { ...today(), prepare: (chat) => seedMessages(chat, 4) });
    await showTalk(page, 390);
    await expect(opening(page)).toHaveCount(1);
    await expect(opening(page)).toBeInViewport({ ratio: 1 });
    const { columns, clicks, sizes: texts } = await inSight(page);
    expect(columns.join(' '), 'the message is counted').toContain(sentence);
    expect(clicks.length, clicks.join(' | ')).toBeLessThanOrEqual(26);
    expect(texts.length).toBeLessThanOrEqual(4);
    for (const check of [shapes, tinted, faint, unmarked, filled]) expect(await check(page), check.name).toEqual([]);
  });

test('A name opens its subject, one that has finished too, and a number opens exactly what it counts', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...night(), moved: { ...night().moved, prs: 1 } });
  const door = (words: string) => opening(page).getByRole('button', { name: words, exact: true });
  await door('Photo de profil').click();
  await expect(name(page)).toHaveText('Photo de profil');
  await expect(name(page)).toBeFocused();
  await expect(beside(page).locator('[data-part=head]')).toContainText('PR fusionnée');
  await page.keyboard.press('Escape');
  await expect(door('Photo de profil')).toBeFocused();

  await door('quatre').click();
  await expect(opened(page, 'N’ont pas bougé').getByRole('listitem')).toHaveText([
    ...[/^Notifications par mail/, /^Import des contacts/, /^Calendrier partage/, /^Prix avec taxe/],
  ]);
  await page.keyboard.press('Escape');
  await expect(door('quatre')).toBeFocused();

  const working = opened(page, 'Au travail');
  await door('Trois autres').click();
  await expect(working.getByRole('heading')).toHaveText('Au travail');
  await expect(working.getByRole('listitem')).toHaveText([/^Export csv/, /^Filtres de recherche/, /^Droits des invites/]);
  await working.getByRole('button', { name: 'Tous les sujets' }).click();
  await expect(subjects(page)).toBeVisible();
  await expect(working).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(door('Trois autres')).toBeFocused();
  await door('Trois autres').click();
  await working.getByRole('button', { name: /^Filtres de recherche/ }).click();
  await expect(name(page)).toContainText('Nora');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(working).toBeVisible();
  await page.keyboard.press('Escape');
  await door('deux questions').click();
  await expect(opened(page, 'Tranché pour toi').getByRole('listitem')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(door('deux questions')).toBeFocused();
  await door('Une PR').click();
  await expect(here(page)).toHaveText(/^Aujourd’hui/);
});

test('AC-3 · « Tranché pour toi » says who asked and when from the recorded name', { tag: '@flow' }, async ({ page }) => {
  const today = night();
  const [first, second] = today.decided.items;
  /** No agent of the board has them: they go by the name that was recorded. */
  Object.assign(first, { thread: 'gone', asker: 'prd-1234-partage-de-dossier' });
  Object.assign(second, { thread: 'gone', asker: null, at: new Date(now - 12 * 86_400_000).toISOString() });
  await day(page, today);
  const lines = ['Partage de dossier, hier, 21:05. Revenir dessus', 'Un agent, 4 déc. Revenir dessus'];
  await opening(page).getByRole('button', { name: 'deux questions' }).click();
  const decided = opened(page, 'Tranché pour toi');
  await expect(decided.getByRole('listitem').locator('p:last-child')).toHaveText(lines);
  await expect(decided.getByText('Partage de dossier', { exact: true })).toHaveAttribute('title', 'Partage de dossier · PRD-1234');
});

for (const width of [390, 1512] as const)
  test(`AC-6 · reading, moving and typing mark nothing, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 12) });
    await showTalk(page, width);
    await expect(opening(page)).toContainText('Factures en double');
    await page.mouse.move(150, 600);
    for (const distance of [-2000, 4000, -500]) await page.mouse.wheel(0, distance);
    await chief(page).fill('Un message que je garde');
    await chief(page).blur();
    await page.getByRole('main').focus();
    for (const key of ['j', 'j', 'k', 'f', '0']) await page.keyboard.press(key);
    await showTalk(page, width);
    await opening(page).getByRole('button', { name: 'deux questions' }).click();
    await page.keyboard.press('Escape');
    if (width < 900) await page.locator('[data-part=close-exchange]').click();
    await tool(page, /^Lire à nouveau/);
    await away(page, 5);
    await page.clock.runFor(20_000);
    expect(marks(rig)).toEqual([]);
    expect(rig.chat.reads.get('feed')).toBe(1153);
    await expect(chief(page)).toHaveValue('Un message que je garde');
  });

for (const width of [390, 1512] as const)
  for (const [what, act] of Object.entries(acts))
    test(`AC-6 · ${what} marks what this opening told, once and no further, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: sizes[width] });
      const today = night();
      const rig = await day(page, { ...today, moved: { ...today.moved, until: 1198 } });
      await showTalk(page, width);
      await expect(opening(page)).toContainText('Il y a d’autres nouvelles, je te les donne ensuite.');
      await act(page);
      await expect.poll(() => marks(rig)).toEqual([
        { cursor: point(1200), space: 'feed', mark: true, from: 1153, through: point(1198) },
      ]);
      await expect.poll(() => reads(rig).at(-1)?.mark, 'what remains is read').toBe(false);
      await page.keyboard.press('Escape');
      if (what !== 'An answer') await acts['An answer'](page);
      if (what !== 'A message') await acts['A message'](page);
      await page.clock.runFor(12_000);
      expect(marks(rig)).toHaveLength(1);
      expect(rig.chat.reads.get('feed')).toBe(1198);
    });

for (const [what, again] of [
  ['with the next reading', poll],
  ['by « Vérifier l’envoi »', (page: Page) => page.getByRole('button', { name: 'Vérifier l’envoi' }).click()],
  [
    'after a reload',
    async (page: Page, rig: Day) => {
      const held = rig.holdRequest('decision');
      await page.reload();
      await expect.poll(held.waiting).toBe(true);
      await expect(opening(page)).toHaveCount(1);
      held.release('timeout');
    },
  ],
] as const)
  test(`AC-6 · a receipt found again ${what} marks nothing, the next answer does`, { tag: '@flow' }, async ({ page }) => {
    const rig = await day(page, { ...night(), asks: [cause, rule] });
    const { flags, calls } = rig.chat.decisions;
    await expect(opening(page)).toHaveCount(1);
    flags.lost = true;
    await acts['An answer'](page);
    await expect(page.getByRole('button', { name: 'Vérifier l’envoi' })).toBeVisible();
    flags.lost = false;
    await again(page, rig);
    await expect.poll(async () => (await poll(page), request(page).locator('h2').innerText())).toContain('On corrige la cause');
    await page.clock.runFor(6000);
    expect(calls, 'nothing is sent twice').toHaveLength(1);
    expect(marks(rig)).toEqual([]);
    await acts['An answer'](page);
    await expect.poll(() => marks(rig).length).toBe(1);
  });

test('AC-6 · a mark that fails says nothing, and the next opening covers the same interval', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  const { handle } = rig.chat;
  let refused = 0;
  rig.chat.handle = (q) => (q.read?.mark ? (refused++, 'timeout') : handle(q));
  await acts['An agent opened'](page);
  await expect.poll(() => refused).toBe(1);
  await page.clock.runFor(6000);
  await expect(page.locator('[role=alert], [data-part=return-error]')).toHaveCount(0);
  await page.keyboard.press('Escape');
  expect(await said(page)).toEqual(told);
  await away(page);
  await expect(opening(page)).toHaveCount(2);
  expect(await said(page, opening(page).last())).toEqual(told);
  expect(refused).toBe(1);
  rig.chat.handle = handle;
  await acts['A message'](page);
  await expect.poll(() => marks(rig)).toEqual([{ cursor: point(1200), space: 'feed', mark: true, from: 1153, through: point(1200) }]);
});

test('AC-6 · an answer marks nothing before the words of the opening are drawn', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...night(), asks: [cause, rule], prepare: (chat) => seedMessages(chat, 30) });
  await expect(opening(page)).toHaveCount(1);
  const held = rig.holdRequest('read');
  await page.reload();
  await page.getByRole('button', { name: 'Messages précédents' }).click();
  const back = page.getByRole('button', { name: 'Messages suivants' });
  await expect(back).toBeVisible();
  held.release(rig.chat.handle({ read: { cursor: point(1200), space: 'feed', mark: false } }));
  await page.clock.runFor(1000);
  await acts['An answer'](page);
  await expect(request(page).locator('h2')).toContainText('On corrige la cause');
  await page.clock.runFor(6000);
  await expect(opening(page)).toHaveCount(0);
  expect(marks(rig)).toEqual([]);
  await back.click();
  await expect(opening(page)).toHaveCount(1);
  await acts['An answer'](page);
  await expect.poll(() => marks(rig).length).toBe(1);
});

test('AC-13 · once a later reading loses a list, only « Lu » marks', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toContainText('Factures en double');
  rig.chat.state.decided = undefined;
  moves(rig, 1201, subject(rig, 'export-csv'));
  await poll(page);
  const card = page.locator('[data-part=return]').filter({ hasText: 'Depuis ton retour' });
  await expect(card).toHaveCount(1);
  await acts['A message'](page);
  await page.clock.runFor(6000);
  expect(marks(rig)).toEqual([]);
  await card.getByRole('button', { name: 'Lu', exact: true }).click();
  await expect.poll(() => marks(rig).length).toBe(1);
});

test('AC-6 · a direct message that Fleet refuses, or whose receipt is found later, marks nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Iris');
  await page.getByRole('group', { name: 'Agents' }).getByRole('option').first().click();
  await expect(name(page)).toContainText('Iris');
  // Opening an agent marks already; re-open a new interval while on the agent page or test directly from a fresh direct-message send.
  await page.keyboard.press('Escape');
  const filters = subject(rig, 'filtres-de-recherche');
  put('ready', filters);
  moves(rig, 1210, filters);
  await away(page);
  await expect(opening(page)).toHaveCount(2);
  const before = marks(rig).length;
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Iris');
  await page.getByRole('group', { name: 'Agents' }).getByRole('option').first().click();
  const line = beside(page).locator('[data-part=line]:not([hidden] *)');
  await direct(page).fill('Quel test échoue ?');
  const refused = rig.holdRequest('agent-message');
  await direct(page).press('Enter');
  await expect.poll(refused.waiting).toBe(true);
  refused.release('rejected');
  await expect(line).toContainText('Envoi refusé.');

  /** Fleet has it and its reply is lost: the discussion finds it, then the owner does for the next one. */
  rig.chat.state.failAck = true;
  for (const [seq, find] of [
    [1, () => page.clock.runFor(2000)],
    [2, () => line.getByRole('button', { name: 'Vérifier le reçu' }).click()],
  ] as const) {
    const held = rig.holdRequest('agent-history');
    await direct(page).fill(`Message ${seq}`);
    await direct(page).press('Enter');
    await expect(line).toContainText('Envoi à vérifier.');
    expect(rig.chat.direct).toHaveLength(seq);
    if (seq === 1) held.release('timeout');
    await find();
    await expect(line).toBeEmpty();
    await expect(direct(page)).toHaveValue('');
    held.release('timeout');
  }
  await page.clock.runFor(6000);
  await expect(line).toBeEmpty();
  expect(marks(rig).length).toBeGreaterThanOrEqual(before);

  rig.chat.state.failAck = false;
  await direct(page).fill('Merci.');
  await direct(page).press('Enter');
  await expect(direct(page)).toHaveValue('');
});

test('AC-6 · in pause an agent opens and nothing is marked', { tag: '@flow' }, async ({ page }) => {
  let paused = true;
  const rig = await day(page, { ...night(), adjust: (board) => Object.assign(board, { paused }) });
  await acts['An agent opened'](page);
  await page.clock.runFor(6000);
  expect(marks(rig)).toEqual([]);
  paused = false;
  await poll(page);
  await page.keyboard.press('Escape');
  await acts['A message'](page);
  await expect.poll(() => marks(rig).length).toBe(1);
});

test('AC-4 · what ends or fails while the window is open is a new message, and what was read keeps its words', { tag: '@flow' }, async ({ page }) => {
  let at = now;
  const rig = await day(page, { ...night(), adjust: (board) => Object.assign(board, { at: new Date(at).toISOString() }) });
  await expect(opening(page)).toHaveCount(1);
  put('ready', subject(rig, 'filtres-de-recherche'));
  at += 6 * 60_000;
  await poll(page);
  await expect(since(page).locator('p')).toHaveText(['Filtres de recherche a fini, sa PR est prête à fusionner.']);
  await expect(since(page).getByRole('heading')).toHaveText(/^f_Chief08:51$/);
  put('left', subject(rig, 'export-csv'));
  at += 9 * 60_000;
  await poll(page);
  await expect(since(page).locator('p')).toHaveText([
    'Filtres de recherche a fini, sa PR est prête à fusionner.',
    'Export csv est en échec, son agent est arrêté.09:00',
  ]);
  await expect(since(page)).toHaveCount(1);
  await expect(since(page)).toBeInViewport({ ratio: 1 });
  /** It recovers and its words stay: they were true when they were read. */
  put('merged', subject(rig, 'factures-en-double'));
  Object.assign(subject(rig, 'export-csv'), { state: 'working', stage: 'progress', base: 'Working', pane: undefined });
  at += 60_000;
  await poll(page);
  await expect(since(page).locator('p')).toHaveCount(3);
  await expect(since(page).locator('p').last()).toHaveText('Factures en double a fini, sa PR est fusionnée.09:01');
  expect(await said(page)).toEqual(told);
  await expect(page.locator('[data-part=transcript]').locator('[data-part=return], [data-part=news]')).toHaveCount(2);
});

for (const width of [390, 1512] as const)
  test(`News below what the owner reads move nothing, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 12) });
    await showTalk(page, width);
    await expect(opening(page)).toHaveCount(1);
    const read = page.locator('[data-part=message]').filter({ hasText: 'Tour 6' });
    await read.scrollIntoViewIfNeeded();
    const y = async () => (await read.boundingBox())!.y;
    const before = await y();
    put('ready', subject(rig, 'filtres-de-recherche'));
    await poll(page);
    await expect(since(page)).toHaveCount(1);
    expect(await y()).toBeCloseTo(before, 0);
  });

test('After 30 minutes the opening covers what moved since the mark, in the place of the news', { tag: '@flow' }, async ({ page }) => {
  let at = now;
  const rig = await day(page, { ...night(), adjust: (board) => Object.assign(board, { at: new Date(at).toISOString() }) });
  await acts['An agent opened'](page);
  await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
  await page.keyboard.press('Escape');
  const filters = subject(rig, 'filtres-de-recherche');
  put('ready', filters);
  at += 10 * 60_000;
  moves(rig, 1210, filters);
  await poll(page);
  await expect(since(page)).toHaveCount(1);
  at += 30 * 60_000;
  await away(page);
  await expect(since(page)).toHaveCount(0);
  await expect(opening(page)).toHaveCount(2);
  expect(await said(page, opening(page).first()), 'what the owner had read stays').toEqual(told);
  expect(await said(page, opening(page).last())).toEqual(['Depuis 08:45, Filtres de recherche a fini. Sept autres n’ont pas bougé.']);

  /** Read, then nothing ended: the request comes back alone. */
  await acts['An agent opened'](page);
  await expect.poll(() => rig.chat.reads.get('feed')).toBe(1210);
  await page.keyboard.press('Escape');
  moves(rig, 1215, subject(rig, 'export-csv'));
  at += 30 * 60_000;
  const count = reads(rig).length;
  await away(page);
  await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
  await page.clock.runFor(6000);
  await expect(opening(page)).toHaveCount(2);
  await expect(headline(page)).toBeVisible();
});

test('AC-6 · after an opening that came back alone a message marks nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await acts['An agent opened'](page);
  await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
  await page.keyboard.press('Escape');
  moves(rig, 1210, subject(rig, 'export-csv'));
  const count = reads(rig).length;
  await away(page);
  await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
  await page.clock.runFor(6000);
  await expect(opening(page), 'nothing more is told').toHaveCount(1);
  await acts['A message'](page);
  await page.clock.runFor(6000);
  expect(marks(rig).slice(1)).toEqual([]);
});

test('After 30 minutes what was not marked is told again, though nothing ended', { tag: '@flow' }, async ({ page }) => {
  const { subjects, asks } = night();
  const going = ['export-csv', 'filtres-de-recherche'].map((slug) => subjects.find((one) => one.slug === slug)!);
  const rig = await day(page, { subjects, asks, moved: news(going) });
  const words = ['Deux sujets avancent, six n’ont pas bougé.'];
  await expect(opening(page)).toHaveCount(1);
  expect(await said(page)).toEqual(words);
  const count = reads(rig).length;
  await away(page);
  await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
  await page.clock.runFor(6000);
  await expect(opening(page)).toHaveCount(1);
  expect(await said(page)).toEqual(words);
  await acts['A message'](page);
  await expect.poll(() => marks(rig).length).toBe(1);
});

test('After 30 minutes the news that the opening does not tell stay', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await acts['An agent opened'](page);
  await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
  await page.keyboard.press('Escape');
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  const ended = ['Filtres de recherche a fini, sa PR est prête à fusionner.'];
  await expect(since(page).locator('p')).toHaveText(ended);
  /** The journal does not say that the agent of a ready PR stops. */
  const count = reads(rig).length;
  await away(page);
  await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
  await page.clock.runFor(6000);
  await expect(since(page).locator('p')).toHaveText(ended);
  const contacts = subject(rig, 'import-des-contacts');
  put('merged', contacts);
  moves(rig, 1210, contacts);
  await away(page);
  await expect(opening(page)).toHaveCount(2);
  await expect(since(page).locator('p'), 'another subject is told').toHaveText(ended);
});

for (const width of [390, 1512] as const)
  test(`After 30 minutes a reading that fails is said where the words would be, and it is asked again, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    let boards = 0;
    const rig = await day(page, { ...night(), adjust: () => void boards++ });
    await showTalk(page, width);
    await expect(opening(page)).toHaveCount(1);
    const { handle } = rig.chat;
    rig.chat.handle = (q) => (q.read ? 'timeout' : handle(q));
    const failed = page.locator('[data-part=return-error]');
    const bills = subject(rig, 'factures-en-double');
    put('merged', bills);
    moves(rig, 1201, bills);
    await goesOn(page, () => boards);
    await expect(since(page), 'the board tells what ends while the window is open').toHaveCount(1);
    await expect(failed).toHaveCount(0);

    await away(page);
    await goesOn(page, () => boards);
    await expect(failed).toHaveCount(1);
    await expect(failed).toContainText('Depuis ton retour · Reprise à vérifier');
    await expect(failed.getByRole('button', { name: 'Recharger' })).toBeVisible();
    await expect(page.locator('[data-part=return-subject]'), 'the card of an older daemon stays away').toHaveCount(0);
    expect(await said(page)).toEqual(told);
    await expect(since(page)).toHaveCount(1);
    rig.chat.handle = handle;
    await goesOn(page, () => boards);
    await expect(failed).toHaveCount(0);
    await expect(since(page)).toHaveCount(0);
    expect((await said(page))[0]).toMatch(/^Depuis hier soir, Factures en double, .* ont fini\. Trois autres avancent/);
  });

test('The lists are read at the opening, when the journal moves and on the way back, without a mark', { tag: '@flow' }, async ({ page }) => {
  let boards = 0;
  const rig = await day(page, { ...night(), adjust: () => void boards++ });
  await expect(opening(page)).toContainText('Factures en double');
  await goesOn(page, () => boards);
  expect(reads(rig)).toHaveLength(1);

  const contacts = subject(rig, 'import-des-contacts');
  put('left', contacts);
  moves(rig, 1201, contacts);
  const slow = rig.holdRequest('read');
  await goesOn(page, () => boards);
  expect(slow.calls(), 'a slow reading ends before the next one starts').toBe(1);
  slow.release('timeout');
  await goesOn(page, () => boards);
  await expect.poll(() => reads(rig).length, 'the one that failed was asked again').toBe(2);

  await away(page, 1);
  await expect.poll(() => reads(rig).length).toBe(3);
  expect(marks(rig)).toEqual([]);
  await acts['A message'](page);
  await expect.poll(() => marks(rig), 'what the opening told, not what moved since').toEqual([
    { cursor: point(1200), space: 'feed', mark: true, from: 1153, through: point(1200) },
  ]);
});

for (const [what, change] of [
  ['an older daemon', (chat: Day['chat']) => (chat.state.moved = undefined)],
  ['no list of decisions', (chat: Day['chat']) => (chat.state.decided = undefined)],
  ['a list out of its interval', (chat: Day['chat']) => (chat.state.moved!.until = 1300)],
] as const)
  for (const width of [390, 1512] as const)
    test(`AC-13 · with ${what} the card of before follows in the conversation, « Lu » included, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: sizes[width] });
      const rig = await day(page, { ...night(), prepare: change });
      await showTalk(page, width);
      const card = page.locator('[data-part=return]');
      await expect(card).toHaveCount(1);
      await expect(card).toContainText('Depuis ton retour');
      await expect(page.locator('[data-part=moved], [data-part=news]')).toHaveCount(0);
      await acts['A message'](page);
      await page.clock.runFor(6000);
      expect(marks(rig)).toEqual([]);
      await card.getByRole('button', { name: 'Lu', exact: true }).click();
      await expect.poll(() => marks(rig).length).toBe(1);
    });

test('An answer given in a terminal takes its place above what the Chief told, which is drawn once', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  const parts = page.locator('[data-part=transcript]').locator('[data-part=answered], [data-part=return], [data-part=news]');
  const order = () => parts.evaluateAll((all) => all.map((el) => (el as HTMLElement).dataset.part));
  await expect.poll(order).toEqual(['return', 'news']);
  const { id: thread, slug: asker } = guests;
  const at = new Date(now - 20 * 60_000).toISOString();
  rig.chat.state.answers!.push({ id: 'elsewhere', decision: 'elsewhere', at, thread, asker, question: 'On garde le partage ?', answer: 'Oui.', state: 'delivered' });
  await poll(page);
  await expect.poll(order).toEqual(['answered', 'return', 'news']);
});

test('News from a board read before the last message go under it', { tag: '@flow' }, async ({ page }) => {
  let at = now - 60_000;
  const rig = await day(page, { ...night(), adjust: (board) => Object.assign(board, { at: new Date(at).toISOString() }) });
  await expect(opening(page)).toHaveCount(1);
  await acts['A message'](page);
  const parts = page.locator('[data-part=transcript]').locator('[data-part=message], [data-part=return], [data-part=news]');
  const order = () => parts.evaluateAll((all) => all.map((el) => (el as HTMLElement).dataset.part));
  await expect.poll(order).toEqual(['return', 'message']);
  at = now - 1000;
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  await expect(since(page)).toHaveCount(1);
  expect(await order()).toEqual(['return', 'message', 'news']);
});

test('« Effacer l’affichage » hides what the Chief told too, and « Afficher l’historique » brings it back', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 2) });
  await expect(opening(page)).toHaveCount(1);
  await clear(page);
  await expect(opening(page)).toHaveCount(0);
  await expect(page.locator('[data-part=message]')).toHaveCount(0);
  expect(marks(rig)).toEqual([]);
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  await expect(since(page), 'what comes later shows').toHaveCount(1);
  await expect(opening(page)).toHaveCount(0);
  await clear(page);
  await expect(opening(page).or(since(page)), 'the second time hides both').toHaveCount(0);
  const back = page.getByRole('button', { name: 'Afficher l’historique' });
  await back.click();
  await expect(opening(page)).toHaveCount(1);
  await expect(since(page)).toHaveCount(1);
  await expect(page.locator('[data-part=message]')).toHaveCount(2);
  await expect(back).toHaveCount(0);
});

test('On a page with nothing else, « /clear » hides what the Chief told, and it comes back', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  await chief(page).fill('/clear');
  await chief(page).press('Enter');
  await expect(opening(page)).toHaveCount(0);
  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(opening(page)).toHaveCount(1);
});

test('An older page has no field and nothing to clear with, and what came meanwhile shows on the last one', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 30) });
  const tools = page.getByRole('button', { name: 'Joindre un fichier, nouvelle conversation' });
  await expect(opening(page)).toHaveCount(1);
  await expect(chief(page).or(tools)).toHaveCount(2);
  await page.getByRole('button', { name: 'Messages précédents' }).click();
  const next = page.getByRole('button', { name: 'Messages suivants' });
  await expect(next).toBeVisible();
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  await page.clock.runFor(6000);
  await expect(opening(page).or(since(page))).toHaveCount(0);
  await expect(chief(page).or(tools)).toHaveCount(0);
  await next.click();
  await expect(opening(page)).toHaveCount(1);
  await expect(since(page).locator('p')).toHaveText(['Filtres de recherche a fini, sa PR est prête à fusionner.']);
});

test('What the Chief tells after the view was cleared shows, though its board is as old as the last answer', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  const held = rig.holdRequest('read');
  await page.reload();
  await acts['An answer'](page);
  const answered = page.locator('[data-part=answered]');
  await expect(answered).toHaveCount(1);
  await clear(page);
  await expect(answered).toHaveCount(0);
  held.release(rig.chat.handle({ read: { cursor: point(1200), space: 'feed', mark: false } }));
  await page.clock.runFor(1000);
  await expect(opening(page)).toHaveCount(1);
  await expect(answered).toHaveCount(0);
});

test('A subject that ends and leaves the board at once is told, then again by the next opening', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  const filters = subject(rig, 'filtres-de-recherche');
  put('merged', filters);
  moves(rig, 1201, filters);
  rig.subjects.splice(rig.subjects.indexOf(filters), 1);
  await poll(page);
  await expect(since(page).locator('p')).toHaveText(['Filtres de recherche a fini, sa PR est fusionnée.']);
  await away(page);
  await expect(since(page)).toHaveCount(0);
  expect((await said(page))[0]).toMatch(/Depuis hier soir, Filtres de recherche, .* ont fini\./);
});

test('A subject that waits for the owner is told by its request, then with the others once it is answered', { tag: '@flow' }, async ({ page }) => {
  let boards = 0;
  const rig = await day(page, {
    subjects: [{ ...guests }],
    asks: [{ ...cause, of: 't1' }],
    moved: news([guests]),
    adjust: () => void boards++,
  });
  await expect(request(page)).toBeVisible();
  await expect(opening(page)).toHaveCount(0);
  put('merged', subject(rig, 'droits-des-invites'));
  await goesOn(page, () => boards);
  await expect(since(page)).toHaveCount(0);
  await acts['An answer'](page);
  await poll(page);
  await expect(since(page).locator('p')).toHaveText(['Droits des invites a fini, sa PR est fusionnée.']);
});

test('A cleared opening stays hidden after a reload, and comes back with « Afficher l’historique »', { tag: '@flow' }, async ({ page }) => {
  await day(page, night());
  await expect(opening(page)).toHaveCount(1);
  await clear(page);
  await expect(opening(page)).toHaveCount(0);
  await page.reload();
  await expect(request(page)).toBeVisible();
  await expect(opening(page)).toHaveCount(0);
  await page.getByRole('button', { name: 'Afficher l’historique' }).click();
  await expect(opening(page)).toHaveCount(1);
});

test('A cursor witness change triggers a reread even when epoch and seq stay the same', { tag: '@flow' }, async ({ page }) => {
  let witness = 'demo1200';
  const rig = await day(page, {
    ...night(),
    adjust: (board) => {
      board.desktop.feed.cursor = { epoch: 'demo', seq: 1200, witness };
    },
  });
  await expect(opening(page)).toHaveCount(1);
  const count = reads(rig).length;
  witness = 'demo1200-pruned';
  // Drive an ordinary board poll without dispatching visibilitychange so visit stays unchanged.
  await page.clock.fastForward(6100);
  await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
});
