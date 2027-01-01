import { expect, test, type Page } from '@playwright/test';
import {
  afternoon,
  beside,
  cause,
  day,
  every,
  fold,
  guests,
  morning,
  name,
  now,
  place,
  portal,
  renders,
  says,
  search,
  subjects,
  texts,
} from './beside';
import { afterWorkspaceResize, faint, inSight, poll, request, seedMessages, shapes, tinted, unmarked } from './rig';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

type Day = Awaited<ReturnType<typeof day>>;

const chief = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' }).and(page.locator(':not([inert], [inert] *)'));
const live = (page: Page) => page.getByRole('textbox', { name: /^Message direct à / });
const back = (page: Page) => beside(page).getByRole('button', { name: 'Retour', exact: true });
const choice = (page: Page, n: number) => request(page).getByRole('radio').nth(n - 1);

/** Opens an agent by its name, from the search. */
async function opens(page: Page, agent: string, title = agent) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(agent);
  await expect(page.getByRole('option')).toHaveCount(1);
  await page.keyboard.press('Enter');
  await expect(name(page)).toContainText(title);
  await expect(name(page)).toBeFocused();
}

/** The threads whose session was read, in order. */
const reads = ({ calls }: Day) => calls.flatMap((call) => call['agent-stream']?.target.thread ?? []);

test('An agent replaced while the owner writes to it keeps the text, and the new one has a page of its own', { tag: '@flow' }, async ({ page }) => {
  let generation: string | undefined;
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust({ desktop }) {
      const [first] = desktop.missions[0].members;
      first.generation = generation ?? first.generation;
    },
  });
  await opens(page, 'Iris');
  await live(page).fill('Corrige la cause.');
  generation = 'f'.repeat(64);
  await poll(page);
  await expect(beside(page)).toContainText('Cette activité a changé');
  await expect(beside(page)).toContainText('Ton brouillon est gardé.');
  await expect(live(page)).toHaveCount(0);
  await back(page).click();
  await opens(page, 'Iris');
  await expect(live(page)).toHaveValue('');
  expect(rig.chat.direct).toEqual([]);
});

test('A message leaves before the thread of its agent is read, and stays in the field when it is refused', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, morning());
  const history = rig.holdRequest('agent-history');
  const message = rig.holdRequest('agent-message');
  await opens(page, 'Iris');
  await expect.poll(history.waiting).toBe(true);
  await live(page).fill('Corrige la cause.');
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
  await opens(page, 'Iris');
  await live(page).fill('Corrige la cause.');
  await expect(beside(page).getByText('Brouillon en mémoire uniquement.')).toBeVisible();
  await opens(page, 'Nora');
  await expect(live(page), 'each agent has its own').toHaveValue('');
  await opens(page, 'Iris');
  await expect(live(page)).toHaveValue('Corrige la cause.');
  await expect(beside(page).getByText('Brouillon en mémoire uniquement.')).toBeVisible();
});

test('A discussion that another space hides is not read, and is read again once back', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Les filtres sont faits.');
  await page.clock.pauseAt(now + 60_000);
  const read = () => rig.calls.filter((call) => call['agent-stream'] ?? call['agent-history']).length;
  for (const [key, space] of [['f', 'Le Chief'], ['0', 'Aujourd’hui']]) {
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
    await page.locator('[data-tab]').filter({ hasText: 'Filtres de recherche' }).click();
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
    await live(page).focus();
    await expect.poll(followed).toContain(true);
    await back(page).click();
    await expect(live(page)).toHaveCount(0);
    await expect.poll(followed, 'the field of its page is let go').not.toContain(false);
  }
});

test('A late answer never shows under the name of another agent', { tag: '@flow' }, async ({ page }) => {
  // The words of Nora are the newest: under those of another agent they would show.
  const subjects = morning().subjects.map((one) => (one.id === 't2' ? { ...one, saidAgo: 1 } : one));
  const rig = await day(page, { ...morning(), subjects, asks: [] });
  const { handle } = rig.chat;
  const late: (() => void)[] = [];
  rig.chat.handle = (q) =>
    q['agent-stream']?.target.thread === 't2' ? (new Promise((done) => late.push(() => done(handle(q)))) as never) : handle(q);
  await opens(page, 'Nora');
  await expect.poll(() => late.length).toBe(1);
  await expect(beside(page)).toContainText('Chargement…');
  await opens(page, 'Oscar');
  await expect(beside(page)).toContainText('Je compare la page des membres');
  late[0]();
  await page.clock.runFor(2000);
  await expect.poll(() => reads(rig).slice(-2)).toEqual(['t2', 't1']);
  await afterWorkspaceResize(page);
  await expect(beside(page)).toContainText('Je compare la page des membres');
  await expect(beside(page)).not.toContainText('Les filtres sont faits');
});

test('A session that cannot be read says so and can be read again, and an outage is said over the field', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await opens(page, 'Iris');
  await expect(beside(page)).toContainText('La CI casse au même endroit');
  await live(page).fill('Je finis ma phrase');

  const held = rig.holdRequest('agent-stream');
  await page.clock.runFor(2000);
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
  await expect(page.locator('.notice')).toHaveCount(0);
  await expect(foot).toContainText(/Hors connexion depuis \d{2}:\d{2}\. Ton brouillon est gardé\./);
  await expect(foot.getByRole('button', { name: 'Réessayer' })).toBeVisible();
  await expect(foot).not.toContainText('Discussion suspendue');
  rig.state.offline = false;
  rig.options.failure = 'timeout';
  await poll(page);
  await expect(foot).toContainText(/Fleet ne répond pas depuis \d{2}:\d{2}\. Ton brouillon est gardé\./);
  await expect(beside(page)).toContainText('Lu au second essai.');
  await live(page).focus();
  await page.keyboard.type(' sans attendre.');
  await page.keyboard.press('Enter');
  await expect(live(page), 'nothing leaves').toHaveValue('Je finis ma phrase sans attendre.');
  await expect(foot).toContainText(/Fleet ne répond pas depuis \d{2}:\d{2}\./);

  says(rig, 't0', 'La connexion est revenue.', now - 500);
  rig.options.failure = '';
  await page.clock.runFor(12_000);
  await expect(beside(page)).toContainText('La connexion est revenue.');
  await expect(foot).not.toContainText('Hors connexion');
  await expect(foot).not.toContainText('Fleet ne répond pas');
});

test('« Réessayer » reads the messages before when they are what could not be read', { tag: '@flow' }, async ({ page }) => {
  const start = { thread: 't0', id: 'start', source: 'agent' as const, at: now - 3_600_000, text: 'Je commence par les journaux.' };
  const typed = Array.from({ length: 65 }, (_, i) => ({ thread: 't0', id: 'typed-' + i, source: 'terminal' as const, at: now - 3_000_000 + i, text: 'Continue.' }));
  const rig = await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.unshift(start, ...typed) });
  await opens(page, 'Iris');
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

test('A session that goes further back than what was read does not say that its agent said nothing', { tag: '@flow' }, async ({ page }) => {
  const typed = Array.from({ length: 60 }, (_, i) => ({ thread: 't0', id: 'typed-' + i, source: 'terminal' as const, at: now - 60_000 + i, text: 'Continue.' }));
  await day(page, {
    subjects: [portal, guests, { ...search, said: undefined }],
    prepare: (chat) => chat.stream.push(...typed),
  });
  await opens(page, 'Iris');
  await expect(beside(page)).toContainText('Aucun message récent de l’agent.');
  await opens(page, 'Nora');
  await expect(beside(page)).toContainText('Aucun message de l’agent pour le moment.');
});

test('Work that came after the only words of an agent folds too, and opens under them', { tag: '@flow' }, async ({ page }) => {
  const typed = { thread: 't0', id: 'typed', source: 'terminal' as const, at: now - 300_000, text: 'Relance le job.' };
  await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.push(typed) });
  await opens(page, 'Iris');
  await expect(texts(page)).toHaveText([portal.said!]);
  await expect(fold(page)).toHaveText('Travail depuis 08:33');
  await expect(beside(page)).not.toContainText(typed.text);
  await fold(page).click();
  await expect(beside(page).getByText(typed.text)).toBeVisible();
});

test('A host that does not give the sessions says so, not that the agent said nothing', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [], adjust: ({ desktop }) => (desktop.agentStream = false) });
  await opens(page, 'Iris');
  await expect(beside(page)).toContainText('Seuls les messages directs sont disponibles sur cet hôte.');
  await opens(page, 'Nora');
  await page.clock.runFor(4000);
  await expect(beside(page)).toContainText('Seuls les messages directs sont disponibles sur cet hôte.');
  expect(reads(rig)).toEqual([]);
});

test('An agent put to sleep shows its state in its page and details', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), subjects: [{ ...portal, state: 'sleeping' }, guests, search] });
  await every(page);
  await expect(subjects(page).getByRole('button', { name: /^Oscar/ })).toBeVisible();
  await expect(subjects(page).getByRole('list', { name: 'À toi' }).getByRole('button').first()).toHaveText(/^Iris/);
  await subjects(page).getByRole('button', { name: /^Iris/ }).click();
  await expect(name(page)).toHaveText('Iris');
  await expect(name(page)).toHaveAttribute('title', 'Iris · portail');
  await beside(page).getByRole('button', { name: 'Détails' }).click();
  await expect(page.getByRole('dialog', { name: 'État et liens' })).toContainText('En veille');
  await page.keyboard.press('Escape');
  await expect(live(page)).toBeVisible();
});

for (const width of [1512, 900])
  test(`An outage leaves the field at ${width} px to go on, and says why nothing leaves`, { tag: '@flow' }, async ({ page }) => {
    await page.setViewportSize({ width, height: 944 });
    const rig = await day(page, morning());
    await opens(page, 'Nora');
    await live(page).fill('Montre-moi ');
    rig.state.offline = true;
    await poll(page);
    await expect(page.locator('.notice')).toHaveCount(0);
    await expect(beside(page)).toContainText(/Hors connexion depuis \d{2}:\d{2}\./);
    await expect(beside(page).getByRole('button', { name: 'Réessayer' })).toBeVisible();
    await expect(beside(page)).not.toContainText('Discussion suspendue');
    await expect(live(page)).toBeFocused();
    await expect(beside(page).getByRole('button', { name: /^Envoyer à/ })).toBeDisabled();
    await page.keyboard.type('les ');
    rig.state.offline = false;
    await poll(page);
    await expect(beside(page)).not.toContainText('Hors connexion');
    await page.keyboard.type('filtres.');
    await expect(live(page)).toHaveValue('Montre-moi les filtres.');
  });

test('Both images show over their choices on the day, and a damaged image leaves the other and choices usable', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 1512, height: 944 });
  const images = await renders(page);
  const text = 'On met les filtres au-dessus de la liste, ou à gauche ?';
  const damaged = images.map((one, i) => (i ? one : { ...one, digest: '0'.repeat(64) }));
  const rig = await day(page, { ...morning(), asks: [{ ...place, text, renders: images, recommended: 'k1' }, { ...cause, minutes: 1, renders: damaged }] });
  await expect(request(page).locator('img')).toHaveCount(2);
  await expect(request(page)).toContainText('Tous les filtres restent visibles.');
  await request(page).getByRole('button', { name: 'Agrandir · Au-dessus de la liste' }).click();
  await expect(page.getByRole('dialog', { name: 'Au-dessus de la liste' }).getByRole('img')).toBeVisible();
  await page.keyboard.press('Escape');

  await page.locator('[data-part=day]').getByRole('button', { name: /Reparer la ci/ }).click();
  await expect(choice(page, 2)).toBeVisible();
  // An unreadable image never hides the other image or the choices.
  await expect(request(page).locator('img').filter({ visible: true })).toHaveCount(1);
  await expect(request(page).locator('[data-part=broken-image]').filter({ visible: true })).toHaveText('Image illisible. Sa réponse reste possible.');
  void rig;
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

test('An open agent page waits to be opened again after Fleet restarts, keeping its draft', { tag: '@flow' }, async ({ page }) => {
  let pid = 1;
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust: (board) => void (board.daemon = { pid, startedAt: new Date(now).toISOString() }),
  });
  await opens(page, 'Iris');
  await live(page).fill('Et pour un lien partagé ?');
  pid++;
  rig.subjects[0].note = 'Je relis le tout.';
  says(rig, 't0', 'Je relis le tout.');
  await poll(page);
  await expect(beside(page)).toContainText('Cette activité a changé ou ne figure plus');
  await expect(live(page)).toHaveCount(0);
  await back(page).click();
  await expect(chief(page)).toBeVisible();
});
