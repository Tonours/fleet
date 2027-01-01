import { expect, test, type Locator, type Page } from '@playwright/test';
import { beside, cause, day, guests, list, name, news, night, now, put, rule, rush, search, subjects, type Subject } from './beside';
import { awake, faint, filled, headline, here, inSight, poll, request, seedMessages, sends, shapes, tinted, tool, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

const sizes = { 390: 844, 1280: 820, 1512: 944, 2560: 1440 };
const wide = { width: 2560, height: 1440 };
/** What the Chief told when the app opened, then what ended or failed since. */
const opening = (page: Page) => page.getByRole('main').locator('[data-part=return]');
const since = (page: Page) => page.locator('[data-part=news]');
/** The same words where they are read at this width: with three columns the third one has them. */
const words = (page: Page, width: number) => (width > 2200 ? list(page) : opening(page));
/** Its sentences, without its signature. */
const said = async (page: Page, part = opening(page)) => (await part.locator('p').allInnerTexts()).map((text) => text.trim());
/** The lines of the third column. It has none before its first reading. */
async function rows(page: Page) {
  const lines = list(page).getByRole('listitem');
  await lines.first().waitFor();
  return (await lines.allInnerTexts()).map((text) => text.split('\n').filter((line) => line.trim()));
}
const chief = (page: Page) => page.getByRole('textbox', { name: 'Message à Fleet' });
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
    await page.locator('[data-part=split]').getByRole('button', { name: /^Factures en double/ }).click();
    await expect(name(page)).toContainText('Maud');
  },
  async 'A direct message'(page: Page) {
    /** On one page its agent is opened first, which marks already. */
    if (await beside(page).count()) await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
    else await acts['An agent opened'](page);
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
  test(`AC-4 · one message tells what moved, in view under the question, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const { chat } = await day(page, night());
    await expect(headline(page)).toHaveText('Bonjour. Une décision t’attend.');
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

test('AC-1 · a text that no question tells shows three lines, and two in the column that tells what moved', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    subjects: [{ ...guests }],
    asks: [rule],
    moved: news([guests]),
    prepare: (chat) => seedMessages(chat, 30),
  });
  const text = request(page).locator('[data-part=request-text]');
  const lines = () => text.evaluate((el) => Math.round(el.clientHeight / parseFloat(getComputedStyle(el).lineHeight)));
  await expect.poll(() => reads(rig).length).toBe(1);
  await page.clock.runFor(1000);
  await expect(opening(page)).toHaveCount(0);
  expect(await lines(), 'nothing is told').toBe(3);

  rig.subjects.push({ ...search });
  moves(rig, 1201, subject(rig, 'filtres-de-recherche'));
  const held = rig.holdRequest('read');
  await page.reload();
  const answer = request(page).getByRole('radio').first();
  await expect(answer).toBeVisible();
  await expect.poll(held.waiting).toBe(true);
  const before = await answer.boundingBox();
  held.release(rig.chat.handle({ read: { cursor: point(1201), space: 'feed', mark: false } }));
  await expect(opening(page)).toBeInViewport({ ratio: 1 });
  expect(await lines(), 'what moved is told').toBe(2);
  expect(await answer.boundingBox(), 'it comes without moving the answers').toEqual(before);
  await expect(beside(page).getByText(rule.text, { exact: true }), 'the whole text is beside').toBeVisible();
  await page.getByRole('button', { name: 'Messages précédents' }).press('Enter');
  await expect(opening(page)).toHaveCount(0);
  expect(await lines(), 'an older page moves nothing above it').toBe(2);

  await page.setViewportSize(wide);
  await expect(list(page)).toContainText('Filtres de recherche');
  await expect.poll(lines, 'the third column tells it').toBe(3);
  await page.setViewportSize({ width: 1512, height: 944 });
  await expect.poll(lines).toBe(2);
});

for (const [title, today, sentence] of [
  ['usual morning', night, 'Factures en double est en échec, son agent s’en occupe.'],
  ['busy afternoon', rush, 'Trois PR ont aussi bougé.'],
  ['busy afternoon with a question that no sentence tells', () => rush(rule), 'Trois PR ont aussi bougé.'],
] as const)
  test(`AC-1 · on one page the ${title} is calm down to the last sentence`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: sizes[390] });
    await day(page, { ...today(), prepare: (chat) => seedMessages(chat, 4) });
    await expect(opening(page)).toHaveCount(1);
    await page.mouse.move(150, 400);
    await page.mouse.wheel(0, 4000);
    await expect(opening(page)).toBeInViewport({ ratio: 1 });
    const { columns, clicks, sizes: texts } = await inSight(page);
    expect(columns[0], 'the message is counted').toContain(sentence);
    expect(columns[0].split(' ').length, columns[0]).toBeLessThanOrEqual(125);
    expect(clicks.length, clicks.join(' | ')).toBeLessThanOrEqual(26);
    expect(texts.length).toBeLessThanOrEqual(4);
    for (const check of [shapes, tinted, faint, unmarked, filled]) expect(await check(page), check.name).toEqual([]);
  });

test('AC-4 · with three columns the third one names them, failures first, and the conversation does not repeat them', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  await day(page, night());
  await expect(list(page).getByRole('heading')).toHaveText(['Depuis hier soir', 'J’ai tranché deux questions pour toi']);
  expect(await rows(page)).toEqual([
    ['Factures en double', '08:10', 'CI en échec, son agent s’en occupe'],
    ['Navigation au clavier', '08:00', 'PR fusionnée'],
    ['Photo de profil', '07:50', 'PR fusionnée'],
    ['Export csv', '08:40', 'En cours'],
    ['Filtres de recherche', '08:30', 'Attend une relecture'],
    ['Droits des invites', '08:20', 'En cours'],
    ['Quatre n’ont pas bougé'],
    [
      'Échap ferme le panneau, ou vide d’abord la recherche ?',
      'Il ferme le panneau, comme dans le reste de l’app.',
      'Navigation au clavier, hier, 21:05. Revenir dessus',
    ],
    [
      'Je garde les filtres dans l’adresse de la page ?',
      'Oui, pour pouvoir partager un lien.',
      'Filtres de recherche, hier, 22:05. Revenir dessus',
    ],
  ]);
  await expect(page.getByRole('main').locator('[data-part=return]')).toHaveCount(0);
  await expect(page.getByRole('main')).not.toContainText('Navigation au clavier');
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
  await door('deux questions').click();
  await expect(opened(page, 'Tranché pour toi').getByRole('listitem')).toHaveCount(2);
  await page.keyboard.press('Escape');
  await expect(door('deux questions')).toBeFocused();
  await door('Une PR').click();
  await expect(here(page)).toHaveText(/^Mes PR/);
});

test('Above ten subjects a kind is one line, which opens all of it', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  await day(page, rush());
  const shown = await rows(page);
  expect(shown.map(([title]) => title).slice(0, 7)).toEqual([
    ...['Export csv', 'Factures en double', 'Navigation au clavier', 'Douze ont fini', 'Quatre avancent'],
    ...['Trois PR ont bougé', 'Trois n’ont pas bougé'],
  ]);
  expect(shown[3][1]).toBe('Photo de profil, Notifications par mail et dix autres');
  expect(shown.slice(7)).toHaveLength(2);
  const dot = (el: Locator) => el.locator('[data-part=dot]').evaluate((dot) => getComputedStyle(dot).backgroundColor);
  /** A list of subjects takes the place of the column, and gives it back. */
  for (const [line, title, count] of [
    ['Douze ont fini', 'Fini', 12],
    ['Trois n’ont pas bougé', 'N’ont pas bougé', 3],
  ] as const) {
    const from = list(page).getByRole('button', { name: new RegExp('^' + line) });
    const tone = await dot(from);
    await from.click();
    await expect(opened(page, title).getByRole('listitem')).toHaveCount(count);
    expect(await dot(opened(page, title).locator('[data-part=head]')), 'the dot of its line').toBe(tone);
    await expect(from).toBeHidden();
    const [over, column] = [await opened(page, title).boundingBox(), await list(page).boundingBox()];
    expect([over?.x, over?.width]).toEqual([column?.x, column?.width]);
    await page.keyboard.press('Escape');
    await expect(from).toBeFocused();
  }
  const decided = opened(page, 'Tranché pour toi');
  const asked = decided.getByRole('listitem').locator('time');
  const times = () => asked.evaluateAll((all) => all.map((el) => (el as HTMLTimeElement).dateTime));
  await list(page).getByRole('button', { name: 'dix questions' }).click();
  await expect(decided.getByRole('listitem')).toHaveCount(5);
  await decided.getByRole('button', { name: 'Voir les cinq autres' }).click();
  const all = await times();
  expect(all).toHaveLength(10);
  await page.keyboard.press('Escape');
  await list(page).getByRole('button', { name: 'Voir les huit autres' }).click();
  await decided.getByRole('button', { name: 'Voir les trois autres' }).click();
  expect(await times(), 'the two that show are not in it').toEqual(all.slice(2));
});

test('AC-3 · the third column says who asked and when as « Tranché pour toi » does', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const today = night();
  const [first, second] = today.decided.items;
  /** No agent of the board has them: they go by the name that was recorded. */
  Object.assign(first, { thread: 'gone', asker: 'prd-1234-partage-de-dossier' });
  Object.assign(second, { thread: 'gone', asker: null, at: new Date(now - 12 * 86_400_000).toISOString() });
  await day(page, today);
  const lines = ['Partage de dossier, hier, 21:05. Revenir dessus', 'Un agent, 4 déc. Revenir dessus'];
  const asked = list(page).getByRole('region').getByRole('listitem').locator('p:last-child');
  await expect(asked).toHaveText(lines);
  await expect(asked.getByText('Partage de dossier', { exact: true })).toHaveAttribute('title', 'Partage de dossier · PRD-1234');
  await list(page).getByRole('button', { name: 'deux questions' }).click();
  await expect(opened(page, 'Tranché pour toi').getByRole('listitem').locator('p:last-child')).toHaveText(lines);
});

for (const width of [390, 1512, 2560] as const)
  test(`AC-6 · reading, moving and typing mark nothing, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 12) });
    await expect(words(page, width)).toContainText('Factures en double');
    await page.mouse.move(150, 600);
    for (const distance of [-2000, 4000, -500]) await page.mouse.wheel(0, distance);
    await chief(page).fill('Un message que je garde');
    await chief(page).blur();
    await page.getByRole('main').focus();
    for (const key of ['j', 'j', 'k', 'p', '1']) await page.keyboard.press(key);
    await page.getByRole('button', { name: 'deux questions' }).click();
    await page.keyboard.press('Escape');
    await tool(page, /^Lire à nouveau/);
    await away(page, 5);
    await page.clock.runFor(20_000);
    expect(marks(rig)).toEqual([]);
    expect(rig.chat.reads.get('feed')).toBe(1153);
    await expect(chief(page)).toHaveValue('Un message que je garde');
  });

for (const width of [390, 1512, 2560] as const)
  for (const [what, act] of Object.entries(acts))
    test(`AC-6 · ${what} marks what this opening told, once and no further, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: sizes[width] });
      const today = night();
      const rig = await day(page, { ...today, moved: { ...today.moved, until: 1198 } });
      const next = width > 2200 ? 'D’autres nouvelles suivent' : 'Il y a d’autres nouvelles, je te les donne ensuite.';
      await expect(words(page, width)).toContainText(next);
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
    await expect.poll(async () => (await poll(page), headline(page).innerText())).toBe('Une décision t’attend.');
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
  expect(await said(page)).toEqual(told);
  await page.keyboard.press('Escape');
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
  await expect(headline(page)).toHaveText('Une décision t’attend.');
  await page.clock.runFor(6000);
  await expect(opening(page)).toHaveCount(0);
  expect(marks(rig)).toEqual([]);
  await back.click();
  await expect(opening(page)).toHaveCount(1);
  await acts['An answer'](page);
  await expect.poll(() => marks(rig).length).toBe(1);
});

for (const width of [1512, 2560] as const)
  test(`AC-13 · once a later reading loses a list, only « Lu » marks, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const rig = await day(page, night());
    await expect(words(page, width)).toContainText('Factures en double');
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
  const line = beside(page).locator('[data-part=line]:not([hidden] *)');
  await beside(page).getByRole('button', { name: /^Écrire à l’agent/ }).click();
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
  expect(marks(rig)).toEqual([]);

  rig.chat.state.failAck = false;
  await direct(page).fill('Merci.');
  await direct(page).press('Enter');
  await expect.poll(() => marks(rig).length).toBe(1);
});

test('AC-6 · in pause an agent opens and nothing is marked', { tag: '@flow' }, async ({ page }) => {
  let paused = true;
  const rig = await day(page, { ...night(), adjust: (board) => Object.assign(board, { paused }) });
  await acts['An agent opened'](page);
  await page.clock.runFor(6000);
  expect(marks(rig)).toEqual([]);
  paused = false;
  await poll(page);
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

test('The third column is the present: a line follows at once, and nothing moves under the pointer', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const rig = await day(page, night());
  const titles = async () => (await rows(page)).map(([title]) => title).slice(0, 7);
  const [bills, keys, photo, clients, filters, access, calm] = await titles();
  const line = (title: string) => list(page).getByRole('listitem').filter({ hasText: title }).first();
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  await expect.poll(titles).toEqual([bills, filters, keys, photo, clients, access, calm]);
  await expect(line(filters)).toContainText('PR prête à fusionner');
  await expect(since(page).locator('p')).toHaveText(['Filtres de recherche a fini, sa PR est prête à fusionner.']);

  await line(clients).hover();
  put('left', subject(rig, 'export-csv'));
  await poll(page);
  await expect(line(clients)).toContainText('CI en échec, son agent est arrêté');
  expect(await titles(), 'its words follow, its place does not').toEqual([bills, filters, keys, photo, clients, access, calm]);
  /** Out of the window, where no element takes it. */
  await page.mouse.move(wide.width + 40, 600);
  await expect.poll(titles).toEqual([clients, bills, filters, keys, photo, access, calm]);
});

for (const [what, act] of Object.entries(acts))
  test(`AC-6 · ${what} marks a new opening whose lines show under the pointer`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize(wide);
    const rig = await day(page, night());
    const titles = async (count = 3) => (await rows(page)).map(([title]) => title).slice(0, count);
    await acts['An agent opened'](page);
    await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
    await page.keyboard.press('Escape');
    const [contacts, bills] = ['import-des-contacts', 'factures-en-double'].map((slug) => subject(rig, slug));
    await list(page).getByRole('listitem').filter({ hasText: 'Export csv' }).hover();
    const before = await titles(6);
    put('left', contacts);
    moves(rig, 1210, contacts, bills);
    await poll(page);
    await expect.poll(() => reads(rig).at(-1)!.cursor.seq).toBe(1210);
    expect(await titles(6), 'in one opening nothing moves under the pointer').toEqual(before);

    await away(page);
    const lines = ['Import des contacts', 'Factures en double', 'Six n’ont pas bougé'];
    await expect.poll(titles).toEqual(lines);
    expect(marks(rig), 'its lines show before any mark').toHaveLength(1);
    const filters = subject(rig, 'filtres-de-recherche');
    put('left', filters);
    moves(rig, 1211, filters);
    await poll(page);
    await expect.poll(() => reads(rig).at(-1)!.cursor.seq).toBe(1211);
    expect(await titles(2), 'nor in the one that came back').toEqual(lines.slice(0, 2));
    await act(page);
    await expect.poll(() => marks(rig).slice(1)).toEqual([
      { cursor: point(1210), space: 'feed', mark: true, from: 1200, through: point(1210) },
    ]);
  });

test('Under the pointer a column that was empty or still read shows its first lines', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const { subjects } = night();
  const [filters, bills] = ['filtres-de-recherche', 'factures-en-double'].map((slug) => subjects.find((one) => one.slug === slug)!);
  put('merged', filters, bills);
  const rig = await day(page, { subjects: [{ ...guests }], asks: [rule], moved: news([guests]) });
  const lines = list(page).getByRole('listitem');
  await list(page).getByText('Rien d’autre à te dire.').hover();
  rig.subjects.push(filters);
  moves(rig, 1201, filters);
  await poll(page);
  await expect(lines).toHaveText([/^Filtres de recherche/]);

  const held = rig.holdRequest('read');
  await page.mouse.move(600, 600);
  await page.reload();
  await list(page).getByText('Chargement…').hover();
  held.release(rig.chat.handle({ read: { cursor: point(1201), space: 'feed', mark: false } }));
  await expect(lines).toHaveText([/^Filtres de recherche/]);
  rig.subjects.push(bills);
  moves(rig, 1202, bills);
  again(rig, filters);
  await poll(page);
  await expect(lines, 'then they keep their place').toHaveText([/^Filtres de recherche08:44/]);
  await page.mouse.move(600, 600);
  await expect(lines).toHaveText([/^Factures en double/, /^Filtres de recherche/]);
});

test('The column knows where the pointer is, though what it was on is gone', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const rig = await day(page, night());
  const titles = async () => (await rows(page)).map(([title]) => title).slice(0, 6);
  const line = (title: string) => list(page).getByRole('listitem').filter({ hasText: title }).first();
  const before = await titles();
  const [contacts, filters] = ['import-des-contacts', 'filtres-de-recherche'].map((slug) => subject(rig, slug));
  await line('Export csv').hover();
  /** No browser sends a `pointerout` from an element that was drawn away. From here none comes at all. */
  await page.evaluate(() => window.addEventListener('pointerout', (e) => e.stopImmediatePropagation(), true));
  await page.mouse.move(600, 600);
  put('left', contacts);
  moves(rig, 1210, contacts);
  await poll(page);
  const after = ['Import des contacts', ...before.slice(0, 5)];
  await expect.poll(titles, 'it has left').toEqual(after);

  put('left', filters);
  for (const [seq, title, slug] of [
    [1211, 'Export csv', 'export-csv'],
    [1212, 'Photo de profil', 'photo-de-profil'],
  ] as const) {
    await line(title).hover();
    moves(rig, seq, filters);
    again(rig, subject(rig, slug));
    await poll(page);
    await expect(line(title)).toContainText('08:44');
    expect(await titles(), 'it is on ' + title).toEqual(after);
  }
});

test('After a mark the third column and « Tranché pour toi » say a count of two readings as the least there is', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const { moved, decided, ...today } = night();
  const rig = await day(page, { ...today, moved: { ...moved, prs: 3, deleted: 1 }, decided: { ...decided, proposals: 4 } });
  const lines = async () => (await rows(page)).map(([title]) => title);
  expect(await lines()).toEqual(expect.arrayContaining(['Trois PR ont bougé', 'Un a été rangé']));
  await acts['An agent opened'](page);
  await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
  await page.keyboard.press('Escape');
  await page.mouse.move(600, 600);
  Object.assign(rig.chat.state.moved!, { prs: 1, deleted: 2 });
  rig.chat.state.decided = { proposals: 2, items: [] };
  moves(rig, 1201, subject(rig, 'export-csv'));
  await poll(page);
  await expect.poll(lines).toEqual(expect.arrayContaining(['Au moins trois PR ont bougé', 'Au moins deux ont été rangés']));
  await list(page).getByRole('button', { name: 'deux questions' }).click();
  await expect(opened(page, 'Tranché pour toi')).toContainText('J’ai aussi trié au moins quatre propositions.');
});

test('A line that leaves with the focus gives it to the title of the column', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const rig = await day(page, night());
  const line = list(page).getByRole('button', { name: /^Filtres de recherche/ });
  await line.focus();
  rig.asks.push({ id: 'filters', of: 't2', text: 'On garde le dernier filtre ?' });
  await poll(page);
  await expect(line).toHaveCount(0);
  await expect(list(page).getByRole('heading', { name: 'Depuis hier soir' })).toBeFocused();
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
  await expect(headline(page)).toHaveText('Une décision t’attend.');
});

for (const width of [1512, 2560] as const)
  test(`AC-6 · after an opening that came back alone a message marks ${width > 2200 ? 'what the third column shows' : 'nothing'}, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: sizes[width] });
    const rig = await day(page, night());
    await acts['An agent opened'](page);
    await expect.poll(() => rig.chat.reads.get('feed')).toBe(1200);
    await page.keyboard.press('Escape');
    moves(rig, 1210, subject(rig, 'export-csv'));
    const count = reads(rig).length;
    await away(page);
    await expect.poll(() => reads(rig).length).toBeGreaterThan(count);
    await page.clock.runFor(6000);
    await expect(opening(page), 'nothing more is told').toHaveCount(width > 2200 ? 0 : 1);
    await acts['A message'](page);
    await page.clock.runFor(6000);
    expect(marks(rig).slice(1)).toEqual(
      width > 2200 ? [{ cursor: point(1210), space: 'feed', mark: true, from: 1200, through: point(1210) }] : [],
    );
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

test('The third column says where its facts end when a later reading fails, and nothing in it moves', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  let at = now;
  let boards = 0;
  const rig = await day(page, {
    ...night(),
    adjust: (board) => void (boards++, Object.assign(board, { at: new Date(at).toISOString() })),
  });
  const head = list(page).locator('[data-part=head]');
  const first = list(page).getByRole('listitem').first();
  await expect(first).toContainText('Factures en double');
  await first.hover();
  const place = await first.boundingBox();
  const { handle } = rig.chat;
  let failures = 0;
  rig.chat.handle = (q) => (q.read ? (failures++, 'timeout') : handle(q));
  /** Back at the window, with nothing new in the journal. */
  await away(page, 1);
  await expect.poll(() => failures).toBe(1);
  await expect(head, 'they still are the present').toHaveText('Depuis hier soirTous les sujets');
  at += 20 * 60_000;
  moves(rig, 1201, subject(rig, 'filtres-de-recherche'));
  await goesOn(page, () => boards);
  await expect(head).toHaveText('Depuis hier soirjusqu’à 08:45Tous les sujets');
  expect(failures, 'asked again at each reading of the board').toBeGreaterThan(2);
  expect(await first.boundingBox()).toEqual(place);
  for (const measure of [shapes, tinted, unmarked]) expect(await measure(page), measure.name).toEqual([]);
  expect(await faint(page, 'texts')).toEqual([]);
  rig.chat.handle = handle;
  await goesOn(page, () => boards);
  await expect(head).toHaveText('Depuis hier soirTous les sujets');
  await expect(page.locator('[data-part=return-error], [data-part=agent-overview]')).toHaveCount(0);
});

test('On one page the way back to what waits brings the same words back, once', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const rig = await day(page, { ...night(), prepare: (chat) => seedMessages(chat, 12) });
  const parts = page.getByRole('main').locator('[data-part=priority], [data-part=return], [data-part=news]');
  const order = () => parts.evaluateAll((all) => all.map((el) => (el as HTMLElement).dataset.part));
  await expect.poll(order).toEqual(['priority', 'return']);
  put('ready', subject(rig, 'filtres-de-recherche'));
  await poll(page);
  await expect.poll(order).toEqual(['priority', 'return', 'news']);
  await expect.poll(() => reads(rig).length).toBe(2);
  await page.locator('[data-part=message]').first().scrollIntoViewIfNeeded();
  await page.getByRole('main').focus();
  await page.keyboard.press('1');
  await expect(headline(page)).toBeFocused();
  await expect.poll(() => reads(rig).length).toBe(3);
  await page.clock.runFor(6000);
  expect(await order()).toEqual(['priority', 'return', 'news']);
  expect(await said(page)).toEqual(told);
});

test('The lists are read at the opening, when the journal moves and on the way back, without a mark', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  let boards = 0;
  const rig = await day(page, { ...night(), adjust: () => void boards++ });
  const first = list(page).getByRole('listitem').first();
  await expect(first).toContainText('Factures en double');
  await goesOn(page, () => boards);
  expect(reads(rig)).toHaveLength(1);

  const contacts = subject(rig, 'import-des-contacts');
  put('left', contacts);
  moves(rig, 1201, contacts);
  const slow = rig.holdRequest('read');
  await goesOn(page, () => boards);
  expect(slow.calls(), 'a slow reading ends before the next one starts').toBe(1);
  await expect(list(page).locator('[data-part=head]'), 'and it did not fail').toHaveText('Depuis hier soirTous les sujets');
  await expect(first).toContainText('Factures en double');
  slow.release('timeout');
  await goesOn(page, () => boards);
  await expect(first, 'the one that failed was asked again').toContainText('Import des contacts');
  expect(reads(rig)).toHaveLength(2);

  await away(page, 1);
  await expect.poll(() => reads(rig).length).toBe(3);
  expect(marks(rig)).toEqual([]);
  await acts['A message'](page);
  await expect.poll(() => marks(rig), 'what the opening told, not what moved since').toEqual([
    { cursor: point(1200), space: 'feed', mark: true, from: 1153, through: point(1200) },
  ]);
});

test('While the lists are read the third column says so, and nobody is chosen beside', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  const rig = await day(page, { ...night(), asks: [] });
  const held = rig.holdRequest('read');
  await page.reload();
  await expect.poll(held.waiting).toBe(true);
  await expect(list(page)).toHaveText('Ce qui a bougéTous les sujetsChargement…');
  await expect(beside(page)).toHaveText('DiscussionChargement…');
  held.release('refused');
  await expect(list(page).locator('[data-part=moved]')).toHaveCount(0);
  await expect(name(page)).toHaveText('Iris');
});

test('Nobody asks: the second column holds the first subject that moved, the failures first', { tag: '@flow' }, async ({ page }) => {
  const today = night();
  put('left', today.subjects.find(({ slug }) => slug === 'factures-en-double')!);
  const rig = await day(page, { ...today, asks: [] });
  await expect(name(page)).toHaveText('Factures en double');
  await expect(opening(page)).toContainText('Factures en double est en échec, son agent est arrêté.');
  await page.clock.runFor(6000);
  expect(marks(rig), 'nobody opened it').toEqual([]);
  rig.chat.state.moved = undefined;
  await page.reload();
  await expect(name(page)).toHaveText('Iris');
});

test('After 30 minutes the second column holds the first subject of the new opening', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...night(), asks: [] });
  await expect(name(page)).toHaveText('Maud');
  const [contacts, bills] = ['import-des-contacts', 'factures-en-double'].map((slug) => subject(rig, slug));
  put('left', contacts);
  put('merged', bills);
  moves(rig, 1210, contacts, bills);
  await away(page);
  await expect(name(page)).toHaveText('Import des contacts');
});

for (const [what, change] of [
  ['an older daemon', (chat: Day['chat']) => (chat.state.moved = undefined)],
  ['no list of decisions', (chat: Day['chat']) => (chat.state.decided = undefined)],
  ['a list out of its interval', (chat: Day['chat']) => (chat.state.moved!.until = 1300)],
] as const)
  for (const width of [390, 2560] as const)
    test(`AC-13 · with ${what} the card of before follows the request, « Lu » included, at ${width} px`, { tag: '@flow' }, async ({ page }) => {
      await page.setViewportSize({ width, height: sizes[width] });
      const rig = await day(page, { ...night(), prepare: change });
      const card = page.locator('[data-part=return]');
      await expect(card).toHaveCount(1);
      await expect(card).toContainText('Depuis ton retour');
      await expect(page.locator('[data-part=moved], [data-part=news]')).toHaveCount(0);
      if (width > 2200) await expect(list(page).locator('[data-part=return]')).toBeVisible();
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

test('What only the third column told shows in the conversation of a narrower window, though it was cleared', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize(wide);
  await day(page, night());
  await rows(page);
  await acts['An answer'](page);
  const answered = page.locator('[data-part=answered]');
  await expect(answered).toHaveCount(1);
  await clear(page);
  await expect(answered).toHaveCount(0);
  await page.setViewportSize({ width: 1512, height: sizes[1512] });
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
