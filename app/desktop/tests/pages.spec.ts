import { expect, test, type Locator, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import type { AgentMessage } from '../src/dialogue';
import { afternoon as busy, beside, cause, day, every, fold, guests, list, morning as quiet, name, night, now, place, portal, put, renders, rule, says, search, subjects, type Subject } from './beside';
import { many, pulls } from './pull';
import { choose, headline, menu, places, poll, request, scrolls, seedMessages, source, unmarked, visit } from './rig';
import { halts, order } from './factory';
import { enlarge, pocket, small } from './phone';

test.use({ timezoneId: 'Europe/Paris', viewport: { width: 1512, height: 944 } });
test.beforeEach(({ page }) => page.clock.install({ time: now }));

const sizes = { phone: [390, 844], one: [900, 800], two: [1512, 944], three: [2560, 1440] } as const;
type Size = keyof typeof sizes;
const resize = (page: Page, size: Size) => page.setViewportSize({ width: sizes[size][0], height: sizes[size][1] });
const columns = (size: Size) => size === 'two' || size === 'three';
const ago = (minutes: number) => now - minutes * 60_000;

/** Fleet names the terminal of a thread after it: a subject has one name everywhere. */
const named = <T extends { subjects: Subject[] }>(day: T) => ({ ...day, subjects: day.subjects.map((one) => ({ ...one, agent: one.slug })) });
const morning = () => named(quiet());
const afternoon = () => named(busy());

type Day = Awaited<ReturnType<typeof day>>;
type Chat = Day['chat'];

const chief = (page: Page) => page.getByRole('textbox', { name: 'Message au Chief' });
const live = (page: Page) => page.getByRole('textbox', { name: /^Message direct à / });
const atRest = (page: Page) => beside(page).getByRole('button', { name: /^Écrire à l’agent/ });
const back = (page: Page) => page.getByRole('button', { name: 'Retour', exact: true });
const cross = (page: Page) => beside(page).getByRole('button', { name: /^Fermer / });
const row = (list: Locator, subject: string) => list.getByRole('button', { name: new RegExp('^' + subject) });
/** The threads whose session was read, in order. */
const reads = ({ calls }: Day) => calls.flatMap((call) => call['agent-stream']?.target.thread ?? []);
const words = (el: Locator, text: string) =>
  el.evaluate((node, text) => (node as HTMLElement).innerText.split(text).length - 1, text);
const spot = (el: Locator) => el.evaluate((node) => [node.scrollTop, node.getBoundingClientRect().top]);
const transcript = (page: Page) => page.getByRole('main');

/** Opens a subject by its name, as the owner does from anywhere. */
async function opens(page: Page, title: string) {
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill(title);
  await page.getByRole('group', { name: 'Agents' }).getByRole('option', { name: new RegExp(title) }).first().click();
  await expect(name(page)).toHaveText(title);
  await expect(name(page)).toBeFocused();
}

/** On macOS, WebKit gives the focus of a click on a button or a link to what is around it, or to nothing. */
const clicksOnMac = (control: Locator) =>
  control.evaluate((el: HTMLElement) => {
    (document.activeElement as HTMLElement).blur();
    el.parentElement!.closest<HTMLElement>('[tabindex]')?.focus({ preventScroll: true });
    el.click();
  });

const decided = {
  proposals: 0,
  items: [
    { id: 'd1', at: new Date(ago(90)).toISOString(), thread: 't2', asker: 'filtres-de-recherche', question: 'On garde le tri par date ?', answer: 'Oui.', by: 'chief' as const, why: null },
  ],
};

/** The session of the filters: a mission, what it said on its way, its steps, its last words, then a turn without a word. */
const session = (chat: Chat) => {
  chat.stream.push({ thread: 't2', id: 'mute', source: 'agent', at: ago(11), text: '\n' });
  chat.stream.unshift(
    { thread: 't2', id: 'brief', source: 'task', at: ago(40), text: 'Ajoute des filtres à la page de recherche.' },
    { thread: 't2', id: 'begin', source: 'agent', at: ago(30), text: 'Je commence par la liste.' },
    { thread: 't2', id: 'step', source: 'terminal', at: ago(28), text: 'npm test\n12 passed' },
    { thread: 't2', id: 'half', source: 'agent', at: ago(20), text: 'La liste est prête, je passe aux filtres.' },
  );
};

for (const size of ['phone', 'one', 'two', 'three'] as const)
  test(`The page of a subject says its name and its state once, folds its work, and has one field, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    await day(page, { ...morning(), asks: [], prepare: session });
    await opens(page, 'Filtres de recherche');
    const pane = beside(page);
    await expect(pane).toHaveCount(1);
    await expect(fold(page)).toHaveText('28 min de travail, jusqu’à 08:33');
    await expect(fold(page)).toHaveAttribute('aria-expanded', 'false');
    await expect(pane.getByText('Les filtres sont faits.')).toBeVisible();
    for (const past of ['Ajoute des filtres', 'Je commence par la liste.', 'je passe aux filtres.'])
      await expect(pane.getByText(past)).toBeHidden();
    expect(await words(pane, 'Filtres de recherche')).toBe(1);
    expect(await words(pane.locator('[data-part=head]'), 'Attend une relecture')).toBe(1);
    await expect(pane.getByRole('heading', { name: 'PR 240' })).toBeVisible();
    await expect(page.getByRole('textbox').and(page.locator(':visible'))).toHaveCount(1);
    await expect(live(page)).toHaveCount(1);

    const bar = (await page.getByRole('banner').boundingBox())!;
    const title = (await name(page).boundingBox())!;
    expect(title.y >= bar.y + bar.height || title.y + title.height <= bar.y, 'its title is in its page, not in the bar').toBe(true);
    await expect(places(page)).toBeVisible();
    await expect(back(page)).toHaveCount(1);
    await expect(cross(page)).toHaveCount(0);

    await fold(page).click();
    await expect(fold(page)).toHaveAttribute('aria-expanded', 'true');
    for (const past of ['Ajoute des filtres', 'Je commence par la liste.', 'je passe aux filtres.'])
      await expect(pane.getByText(past)).toBeVisible();
    await expect(pane.getByText('Les filtres sont faits.')).toBeVisible();
  });

test('Two paragraphs are 12 px apart, in the words of an agent and in those of the Chief', { tag: '@flow' }, async ({ page }) => {
  const text = 'Le premier paragraphe.\n\nLe second paragraphe.';
  await day(page, {
    ...morning(),
    asks: [],
    prepare(chat) {
      seedMessages(chat, 1);
      chat.turns[0].reply = text;
      chat.stream.push({ thread: 't1', id: 'two', source: 'agent', at: ago(1), text });
    },
  });
  const gap = async (column: Locator) => {
    const [first, second] = await Promise.all(['premier', 'second'].map((one) => column.getByText(`Le ${one} paragraphe.`).boundingBox()));
    return second!.y - first!.y - first!.height;
  };
  expect(await gap(transcript(page))).toBe(12);
  await opens(page, 'Droits des invites');
  expect(await gap(beside(page))).toBe(12);
});

/** The first line that a column says. */
const firstLine = (column: Locator) =>
  column.evaluate((el) => {
    const texts = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, (text) =>
      text.textContent!.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP,
    );
    const words = document.createRange();
    words.selectNodeContents(texts.nextNode()!);
    const [{ left, top, height }] = words.getClientRects();
    const middle = top + height / 2;
    return { left, middle, top: middle - parseFloat(getComputedStyle(texts.currentNode.parentElement!).lineHeight) / 2 };
  });

for (const size of ['phone', 'two'] as const)
  test(`Every page starts 24 px under its head, and so does a late one, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    const rig = await day(page, {
      ...afternoon(),
      asks: [cause, rule, place, { ...place, id: 'colour', of: 't5' }],
      prepare(chat) {
        Object.assign(chat.state, { decided });
        /** With one more space, the bar takes two lines on a phone. */
        chat.factory.enabled = true;
      },
    });
    const starts = async (label: string) => {
      const pane = page.getByRole('complementary', { name: label });
      await expect(pane).toBeVisible();
      /** The box of a letter is a whole number of pixels, its line is not. On a phone it gets there as the frame ends. */
      const under = async () => {
        const head = (await pane.locator('[data-part=head]').boundingBox())!;
        const { top } = await firstLine(pane.locator('.scroller'));
        return Math.round(top - head.y - head.height);
      };
      await expect.poll(under, label).toBe(24);
    };
    await opens(page, 'Filtres de recherche');
    await starts('Discussion · Filtres de recherche');
    await page.keyboard.press('Escape');
    if (size === 'phone') await page.locator('[data-part=open-exchange]').click();
    await page.locator('#decided').click();
    await starts('Tranché pour toi');
    await page.keyboard.press('Escape');
    if (size === 'phone') await page.keyboard.press('Escape');
    await every(page);
    await starts('Tous les sujets');
    rig.state.offline = true;
    await poll(page);
    await expect(subjects(page).getByText(/^Dernier relevé/)).toBeVisible();
    await starts('Tous les sujets');
  });

test.describe('on a phone', () => {
  test.use(small);
  for (const text of [1, 2])
    test(`A page starts under its head, and the conversation keeps its place under it, text × ${text}`, { tag: '@flow' }, async ({ page }) => {
      await pocket(page);
      await day(page, {
        ...morning(),
        prepare(chat) {
          seedMessages(chat, 12);
          chat.factory.enabled = true;
        },
      });
      await page.locator('[data-part=open-exchange]').click();
      if (text > 1) await enlarge(page, text);
      const place = () => page.locator('main').evaluate((el) => [el.scrollTop, el.getBoundingClientRect().top, el.clientHeight]);
      const gap = () => beside(page).evaluate((el) => el.querySelector('.scroller')!.getBoundingClientRect().top - el.querySelector('[data-part=head]')!.getBoundingClientRect().bottom);
      for (const up of [600, 0]) {
        await transcript(page).evaluate((el, up) => (el.scrollTop = el.scrollHeight - el.clientHeight - up), up);
        const before = await place();
        await opens(page, 'Filtres de recherche');
        await expect.poll(gap).toBeCloseTo(0, 0);
        await back(page).tap();
        await expect(beside(page)).toHaveCount(0);
        await expect.poll(place).toEqual(before);
      }
    });

  test('Nothing of the covered bar is over a line that comes above the page', { tag: '@flow' }, async ({ page }) => {
    await pocket(page);
    await day(page, {
      ...morning(),
      prepare: ({ factory }) => void Object.assign(factory, { enabled: true, orders: [order('droits', 'building', now, halts())] }),
    });
    await opens(page, 'Filtres de recherche');
    const line = page.locator('#notices').getByText('La commande de Fleet ne se lance plus');
    await line.tap({ position: { x: 4, y: 2 } });
    await line.getByRole('button', { name: 'Voir ce qui bloque' }).tap();
    await expect(page.getByRole('region', { name: 'Usine', exact: true })).toContainText('1 ordre attend la commande de Fleet');
  });
});

test('No sign ends a line of a list alone', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'three');
  await day(page, { ...afternoon(), asks: [cause] });
  await every(page);
  const end = await row(subjects(page), 'Reparer la ci').evaluate((el) => {
    const words = document.createRange();
    words.selectNodeContents([...el.querySelectorAll('span')].at(-1)!.firstChild!);
    return [...words.getClientRects()].at(-1)!.width;
  });
  expect(end).toBeGreaterThan(40);
});

const long = (what: string) => Array.from({ length: 60 }, (_, i) => `${what} ${i + 1}.`).join('\n\n');

test('A window made narrower leaves the keyboard to the search that is open over its page', { tag: '@flow' }, async ({ page }) => {
  await day(page, morning());
  await opens(page, 'Filtres de recherche');
  await page.keyboard.press('Control+k');
  await expect(page.getByRole('searchbox')).toBeFocused();
  await resize(page, 'one');
  await page.waitForTimeout(300);
  await expect(page.getByRole('searchbox')).toBeFocused();
});

test('A page that shows again has the last text on top, unless the owner was reading further down', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  const top = beside(page).locator('[data-target=top]');
  const box = beside(page).locator('.scroller');
  await opens(page, 'Filtres de recherche');
  await expect(top).toHaveText(/^Les filtres sont faits\./);
  await page.keyboard.press('Escape');
  says(rig, 't2', long('Essai'), now - 60_000);
  await opens(page, 'Filtres de recherche');
  await expect(top).toContainText('Essai 60.');
  await expect(beside(page).getByText('Les filtres sont faits.')).toHaveCount(0);

  await scrolls(box, 600);
  const at = await spot(box);
  await page.keyboard.press('Escape');
  says(rig, 't2', 'Tout est vert.');
  await opens(page, 'Filtres de recherche');
  await expect(beside(page).getByText('Tout est vert.')).toBeAttached();
  await expect(top).toContainText('Essai 60.');
  expect(await spot(box)).toEqual(at);
});

test('An agent that has another session while nobody reads its page is read from its last words, not from where the owner was', { tag: '@flow' }, async ({ page }) => {
  let session = 'session-t2';
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust: ({ desktop }) => void (desktop.missions[2].members[0].session = session),
  });
  const top = beside(page).locator('[data-target=top]');
  const box = beside(page).locator('.scroller');
  says(rig, 't2', long('Essai'), now - 60_000);
  await opens(page, 'Filtres de recherche');
  await expect(top).toContainText('Essai 60.');
  await scrolls(box, 600);
  await page.keyboard.press('Escape');

  session = 'session-new';
  rig.asks.push(cause);
  await poll(page);
  await expect(headline(page), 'this reading is in').toContainText('dont une question');
  says(rig, 't2', 'Je reprends les filtres.');
  await opens(page, 'Filtres de recherche');
  await expect(top).toHaveText('Je reprends les filtres.');
  expect((await spot(box))[0]).toBe(0);
});

for (const size of ['phone', 'one'] as const)
  test(`A name opens its subject, ↓ goes to the next ones, and Escape gives the conversation back, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    await day(page, { ...morning(), prepare: (chat) => seedMessages(chat, 12) });
    if (size === 'phone') await page.locator('[data-part=open-exchange]').click();
    await chief(page).fill('Je termine ma phrase');
    await transcript(page).evaluate((el) => (el.scrollTop = 300));
    await page.keyboard.press('Escape');
    const before = await spot(transcript(page));
    await opens(page, 'Filtres de recherche');
    await expect(chief(page)).toBeHidden();
    const seen: string[] = [];
    for (let i = 0; i < 3; i++) {
      if (i) await page.keyboard.press('ArrowDown');
      const title = await name(page).innerText();
      await expect(name(page)).toBeFocused();
      expect(await words(beside(page), title), title).toBe(1);
      seen.push(title);
    }
    expect(new Set(seen).size).toBe(3);
    await page.keyboard.press('Escape');
    await expect(beside(page)).toHaveCount(0);
    expect(await spot(transcript(page))).toEqual(before);
    await expect(chief(page)).toHaveValue('Je termine ma phrase');
  });

test('↓ and ↑ wait 150 ms before reading each agent session', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [cause, rule, place] });
  await opens(page, 'Droits des invites');
  await expect.poll(() => reads(rig)).toEqual(['t1']);
  await page.clock.pauseAt(now + 60_000);
  const press = async (key: string, subject: string) => {
    await page.keyboard.press(key);
    await expect(name(page)).toHaveText(subject);
  };
  await press('ArrowDown', 'Reparer la ci');
  rig.calls.length = 0;
  await press('ArrowUp', 'Droits des invites');
  await page.clock.runFor(149);
  expect(reads(rig)).toEqual([]);
  await page.clock.runFor(1);
  await expect.poll(() => reads(rig)).toEqual(['t1']);
});

test('A name clicked on a Mac, which gives it no focus, has it once its page closes', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'three');
  await day(page, {
    ...named(night()),
    prepare(chat) {
      seedMessages(chat, 12);
      chat.turns.at(-1)!.reply = 'J’ai relancé `export-csv`.';
    },
  });
  const link = transcript(page).getByRole('link', { name: 'Ouvrir le fil export-csv' });
  await clicksOnMac(link);
  await expect(name(page)).toHaveText('Export csv');
  await expect(name(page)).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(link).toBeFocused();
});

test('From its title, the keys that read on move the page under it, and nothing else', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...afternoon(), asks: [], adjust: undefined, prepare: (chat) => seedMessages(chat, 12) });
  // One long latest message: renders unfolded inside [data-target=top], not in [data-part=past].
  says(rig, 't2', Array.from({ length: 60 }, (_, i) => `Étape ${i + 1}, les filtres marchent.`).join('\n\n'), now - 30_000);
  await expect(transcript(page)).toContainText('Tour 11');
  const conversation = await spot(transcript(page));
  await opens(page, 'Filtres de recherche');
  const subject = beside(page);
  await expect(subject.getByText('Étape 60')).toBeAttached();
  for (const [pane, title] of [[subject, name(page)], [subjects(page), subjects(page).getByRole('heading', { level: 2 })]] as const) {
    if (pane !== subject) await every(page);
    const box = pane.locator('.scroller');
    const top = async () => (await spot(box))[0];
    const end = await box.evaluate((el) => el.scrollHeight - el.clientHeight);
    expect(end).toBeGreaterThan(100);
    await expect(title).toBeFocused();
    await page.keyboard.press('PageDown');
    expect(await top()).toBeGreaterThan(50);
    await page.keyboard.press('PageUp');
    expect(await top()).toBe(0);
    await page.keyboard.press('End');
    expect(await top()).toBeCloseTo(end, 0);
    await page.keyboard.press('Home');
    expect(await top()).toBe(0);
    await expect(title).toBeFocused();
  }
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  expect(await spot(transcript(page))).toEqual(conversation);
});

for (const size of ['phone', 'two', 'three'] as const)
  test(`« Tous les sujets » takes its page, and a row gives its place back, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    /** Low enough for the list to scroll. */
    if (size === 'three') await page.setViewportSize({ width: 2560, height: 900 });
    await day(page, afternoon());
    await every(page);
    const list = subjects(page);
    await expect(list.getByRole('heading', { level: 3 })).toHaveText(['À toi', 'Au travail']);
    await expect(list.getByRole('listitem')).toHaveCount(26);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    const box = list.locator('.scroller');
    await row(list, 'Theme sombre').scrollIntoViewIfNeeded();
    const at = await spot(box);
    expect(at[0]).toBeGreaterThan(100);
    for (const subject of ['Theme sombre', 'Webhooks en retard', 'Theme sombre']) {
      const y = (await row(list, subject).boundingBox())!.y;
      await row(list, subject).click();
      await expect(name(page)).toHaveText(subject);
      await expect(list).toBeHidden();
      await page.keyboard.press('Escape');
      expect(await spot(box)).toEqual(at);
      expect((await row(list, subject).boundingBox())!.y).toBe(y);
      await expect(row(list, subject)).toBeFocused();
    }
    await page.keyboard.press('Escape');
    await expect(list).toBeHidden();
  });

/** The one of this name fails: its row goes to a group above. */
const fails = ({ subjects }: Day, slug: string) => void (subjects.find((one) => one.slug === slug)!.state = 'failed');

test('The page of a subject has the dot of its title in « Tous les sujets »', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'three');
  const today = named(night());
  const [, guest, , , , , , mail, contacts] = today.subjects;
  Object.assign(guest, { state: 'blocked', pane: { agent: guest.slug, state: 'idle', harness: 'Codex' } });
  Object.assign(mail, { state: 'sleeping', pane: { agent: mail.slug, state: 'gone', harness: 'Codex' } });
  put('silent', contacts);
  await day(page, today);
  const pane = await every(page);
  const seen: string[] = [];
  for (const [title, tone, count] of [
    ['À toi', /bg-attention/, 1],
    ['En échec', /bg-destructive/, 1],
    ['Sans activité', /bg-warning/, 1],
    ['Au travail', /border-input/, 4],
    ['Fini', /bg-success/, 2],
    ['En pause', /border-input/, 2],
  ] as const) {
    await expect(pane.getByRole('heading', { name: title }).locator('[data-part=dot]')).toHaveClass(tone);
    const rows = pane.getByRole('list', { name: title }).getByRole('button');
    await expect(rows).toHaveCount(count);
    for (let i = 0; i < count; i++) {
      const r = rows.nth(i);
      await r.click();
      seen.push((await name(page).textContent())!);
      await expect(beside(page).locator('[data-part=head] [data-part=dot]'), seen.at(-1)).toHaveClass(tone);
      await page.keyboard.press('Escape');
      await expect(pane).toBeVisible();
    }
  }
  expect(new Set(seen).size, seen.join(', ')).toBe(today.subjects.length);
});

test('News moves nothing that is read in a list, and the focus follows its row, unless the owner has left', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 500 });
  const rig = await day(page, afternoon());
  const list = await every(page);
  const theme = row(list, 'Theme sombre');
  await theme.evaluate((el) => el.scrollIntoView({ block: 'center' }));
  await theme.focus();
  const y = (await theme.boundingBox())!.y;
  fails(rig, 'sauvegarde-de-nuit');
  await poll(page);
  await expect(list.getByRole('heading', { level: 3 })).toHaveText(['À toi', 'En échec', 'Au travail']);
  expect(Math.abs((await theme.boundingBox())!.y - y), 'a scroll ends on a pixel of the screen').toBeLessThan(1);
  await expect(theme).toBeFocused();

  fails(rig, 'theme-sombre');
  await poll(page);
  await expect(list.getByRole('list', { name: 'En échec' }).getByRole('listitem')).toHaveCount(2);
  await expect(theme).toBeFocused();
  await expect(theme, 'a scroll ends on a pixel of the screen').toBeInViewport({ ratio: 0.97 });

  await page.getByRole('button', { name: 'Chercher' }).focus();
  const at = await spot(list.locator('.scroller'));
  const stayed = list.getByRole('list', { name: 'Au travail' }).getByRole('button').first();
  const stayedY = (await stayed.boundingBox())!.y;
  rig.subjects.find((one) => one.slug === 'theme-sombre')!.state = 'working';
  await poll(page);
  await expect(list.getByRole('list', { name: 'En échec' }).getByRole('listitem')).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Chercher' })).toBeFocused();
  expect(Math.abs((await stayed.boundingBox())!.y - stayedY), 'a scroll ends on a pixel of the screen').toBeLessThan(1);
  expect((await spot(list.locator('.scroller')))[0]).toBeLessThanOrEqual(at[0]);
});

test('A subject that leaves above the end of a list moves nothing that is read there', { tag: '@flow' }, async ({ page }) => {
  await page.setViewportSize({ width: 2560, height: 480 });
  const rig = await day(page, afternoon());
  const list = await every(page);
  const rows = list.getByRole('listitem');
  const before = await rows.count();
  await list.locator('.scroller').evaluate((el) => (el.scrollTop = el.scrollHeight));
  await expect(rows.first()).not.toBeInViewport();
  const { y } = (await rows.last().boundingBox())!;
  await expect(row(list, 'Export csv')).not.toBeInViewport();
  rig.subjects.splice(rig.subjects.findIndex(({ slug }) => slug === 'export-csv'), 1);
  await poll(page);
  await expect(rows).toHaveCount(before - 1);
  expect(Math.abs((await rows.last().boundingBox())!.y - y), 'a scroll ends on a pixel of the screen').toBeLessThan(1);
});

test('A row that had the focus never takes it from where the owner is since', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'two');
  const rig = await day(page, afternoon());
  const list = await every(page);
  const nowhere = () => page.evaluate(() => document.activeElement === document.body);
  await row(list, 'Theme sombre').focus();
  await page.getByRole('banner').click({ position: { x: 900, y: 4 } });
  expect(await nowhere()).toBe(true);
  fails(rig, 'theme-sombre');
  await poll(page);
  await expect(list.getByRole('list', { name: 'En échec' })).toContainText('Theme sombre');
  expect(await nowhere()).toBe(true);
});

test('A row that moved while its page was open comes back in view, with the focus', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, afternoon());
  const list = await every(page);
  await clicksOnMac(row(list, 'Invitations par lien'));
  await expect(name(page)).toHaveText('Invitations par lien');
  fails(rig, 'invitations-par-lien');
  await poll(page);
  await expect(page.getByRole('list', { name: 'En échec', includeHidden: true })).toContainText('Invitations par lien');
  await page.keyboard.press('Escape');
  await expect(row(list, 'Invitations par lien')).toBeFocused();
  await expect(row(list, 'Invitations par lien')).toBeInViewport({ ratio: 1 });
});

for (const size of ['phone', 'two'] as const)
  test(`A subject comes back with the files that were open, on the same line, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    const pull = pulls({ ...quiet(), asks: [] });
    pull.first.files = many(6, 'day');
    /** Another one is at rest: nothing but its place in the last ones read keeps this page. */
    await day(page, { ...pull, asks: [rule] });
    await opens(page, 'Iris');
    const files = beside(page).getByRole('list', { name: 'Fichiers changés' }).getByRole('listitem');
    const open = () => files.locator('details').evaluateAll((all) => all.map((el) => (el as HTMLDetailsElement).open));
    await files.nth(1).locator('summary').click();
    await files.nth(4).locator('summary').click();
    expect(await open()).toEqual([size === 'two', true, false, false, true, false]);
    const box = beside(page).locator('.scroller');
    await scrolls(box, 180);
    const at = await spot(box);
    await name(page).focus();
    const seen = ['Iris'];
    for (const key of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowUp']) {
      await page.keyboard.press(key);
      await expect(name(page)).not.toHaveText(seen.at(-1)!);
      seen.push(await name(page).innerText());
    }
    expect(seen).toEqual(['Iris', seen[1], seen[2], seen[1], 'Iris']);
    await expect.poll(open).toEqual([size === 'two', true, false, false, true, false]);
    expect(await spot(box)).toEqual(at);
  });

test('An agent chosen in a search that is late is not replaced by the session that it has now', { tag: '@flow' }, async ({ page }) => {
  let session = 'session-t2';
  const rig = await day(page, {
    ...morning(),
    asks: [],
    adjust: ({ desktop }) => void (desktop.missions[2].members[0].session = session),
  });
  const gone = beside(page).getByText('Aucune autre session n’a été substituée.');
  await opens(page, 'Filtres de recherche');
  await expect(live(page)).toBeVisible();
  await page.keyboard.press('Escape');
  await page.keyboard.press('Control+k');
  await page.getByRole('searchbox').fill('Filtres de recherche');
  const line = page.getByRole('option', { name: /Filtres de recherche/ }).first();
  await expect(line).toBeVisible();
  session = 'session-new';
  rig.asks.push(cause);
  await poll(page);
  await expect(headline(page), 'this reading is in').toContainText('dont une question');
  await line.click();
  await expect(gone).toBeVisible();
  await expect(beside(page).getByRole('button', { name: 'Détails' })).toHaveCount(0);
  await expect(live(page)).toHaveCount(0);
  session = 'session-t2';
  rig.asks.pop();
  await poll(page);
  await expect(gone).toBeVisible();
  const opensIt = async () => {
    await opens(page, 'Filtres de recherche');
    await expect(gone).toHaveCount(0);
    await expect(live(page)).toBeVisible();
    await page.keyboard.press('Escape');
  };
  await page.keyboard.press('Escape');
  await opensIt();
  session = 'session-new';
  rig.asks.push(cause);
  await poll(page);
  await expect(page.locator('[data-part=ask-decision]')).toBeVisible();
  await opensIt();
});

test('A number opens exactly what it counts, and a row never opens a neighbour of an agent that left', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, {
    ...morning(),
    subjects: afternoon().subjects.slice(1, 7),
    asks: [],
    prepare: ({ factory }) => { factory.enabled = true; },
  });
  Object.assign(rig.subjects[0], { state: 'working', stage: 'progress' });
  await poll(page);
  await visit(page, 'Usine');
  await page.getByRole('button', { name: 'Six agents' }).click();
  const list = page.getByRole('complementary', { name: 'Au travail' });
  await expect(list.getByRole('listitem')).toHaveCount(6);
  rig.subjects.splice(2, 1);
  await poll(page);
  await expect(list.getByRole('listitem')).toHaveCount(6);
  await expect(list.getByText('Export csv')).toBeVisible();
  await expect(list.getByRole('listitem').filter({ hasText: 'Export csv' })).toContainText('ne figure plus dans le relevé');
  await expect(row(list, 'Export csv')).toHaveCount(0);
  await list.getByRole('button', { name: 'Tous les sujets' }).click();
  await expect(subjects(page).getByRole('listitem')).toHaveCount(5);
  await page.keyboard.press('Escape');
  await expect(subjects(page)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Cinq agents' }), 'what opened the first list').toBeFocused();
});

test('A subject that waits and is not first shows the words of what it asks now, not of what it asked before', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [cause, rule] });
  await opens(page, 'Reparer la ci');
  const top = beside(page).locator('[data-target=top]');
  await expect(top).toHaveText(cause.text);
  const other = { ...cause, id: 'other', text: 'On relance toute la suite, ou le seul test qui échoue ?', minutes: 0 };
  rig.asks.splice(rig.asks.indexOf(cause), 1, other);
  await poll(page);
  await expect(top).toHaveText(other.text);
  await expect(beside(page)).not.toContainText(cause.text);
  await expect(name(page)).toHaveText('Reparer la ci');
});

test('A subject that waits and is not first shows its question, and « Y répondre » puts it first', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [cause, rule] });
  const answer = beside(page).getByRole('button', { name: 'Y répondre' });
  await opens(page, 'Reparer la ci');
  await expect(beside(page)).toContainText('On corrige la cause de la panne, ou on retire le test ?');
  await expect(beside(page).getByRole('radio')).toHaveCount(0);
  await answer.click();
  await expect(headline(page)).toBeFocused();
  await expect(request(page)).toContainText('On corrige la cause de la panne, ou on retire le test ?');
  await expect(beside(page)).toHaveCount(0);
});

for (const size of ['one', 'two'] as const)
  test(`A question that comes goes under what the owner reads of its agent, and on top the next time, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    const rig = await day(page, { ...morning(), asks: [rule] });
    const top = beside(page).locator('[data-target=top]');
    const asked = beside(page).locator('[data-target="request:place"]');
    await opens(page, 'Filtres de recherche');
    await expect(top).toHaveText(search.said!);
    const at = await top.boundingBox();
    rig.asks.push({ ...place, minutes: 0 });
    await poll(page);
    await expect(asked).toContainText(place.text);
    await expect(top).toHaveText(search.said!);
    expect(await top.boundingBox()).toEqual(at);
    const [question, answer] = [await asked.boundingBox(), await beside(page).getByRole('button', { name: 'Y répondre' }).boundingBox()];
    expect(question!.y).toBeGreaterThan(at!.y + at!.height);
    expect(answer!.y).toBeGreaterThan(question!.y + question!.height);
    await page.keyboard.press('Escape');
    await opens(page, 'Filtres de recherche');
    await expect(top).toHaveText(place.text);
    await expect(asked).toHaveCount(0);
  });

test('On one page the subject that asks brings its answers back, and has none of its own', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'phone');
  await day(page, { ...morning(), asks: [{ ...place, renders: await renders(page) }] });
  await opens(page, 'Filtres de recherche');
  await expect(beside(page)).toContainText(place.text);
  await expect(page.getByRole('radio').and(page.locator(':visible'))).toHaveCount(0);
  await expect(beside(page).locator('img')).toHaveCount(0);
  await beside(page).getByRole('button', { name: 'Y répondre' }).click();
  await expect(beside(page)).toHaveCount(0);
  await expect(headline(page)).toBeFocused();
  await expect(request(page).getByRole('radio').first()).toBeVisible();
  await expect(request(page).locator('img'), 'each one is over its answer').toHaveCount(2);
});

for (const size of ['phone', 'two', 'three'] as const)
  test(`A finished agent opens, and its field writes to the Chief, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    const { subjects: all, asks } = morning();
    Object.assign(all[2], { state: 'resolved', stage: 'done' });
    const rig = await day(page, {
      subjects: all,
      asks,
      adjust: (board) => {
        const { members } = board.desktop.missions[2];
        Object.assign(members[0], { base: '#240 · Merged', fact: '#240 · Merged', session: null, pane: null, pr: { ...members[0].pr, state: 'MERGED' } });
      },
    });
    await every(page);
    await row(subjects(page), 'Filtres de recherche').click();
    await expect(name(page)).toHaveText('Filtres de recherche');
    const pane = page.getByRole('complementary', { name: /Filtres de recherche$/ });
    await expect(pane.locator('[data-part=head]')).toContainText('PR fusionnée');
    await expect(pane.getByText('Les filtres sont faits.')).toBeVisible();
    await expect(pane.getByRole('textbox')).toHaveCount(0);
    await expect(pane.getByRole('button', { name: /^Écrire à l’agent/ })).toHaveCount(0);
    await pane.getByRole('button', { name: 'Demander une suite au Chief…' }).click();
    await expect(chief(page)).toBeFocused();
    await expect(page.locator('[data-part=composer]')).toContainText('À propos de');
    await expect(page.locator('[data-part=composer]')).toContainText('Filtres de recherche');
    expect(rig.calls.some((call) => call['agent-message'])).toBe(false);
    await page.clock.runFor(6000);
    expect(reads(rig).filter((thread) => thread === 't2'), 'its session has ended').toEqual(['t2']);
  });

test('↑ and ↓ change the subject from an empty field, and stay in the one that has words', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [] });
  await opens(page, 'Filtres de recherche');
  await live(page).fill('On garde');
  await page.keyboard.press('ArrowDown');
  await expect(name(page)).toHaveText('Filtres de recherche');
  await expect(live(page)).toBeFocused();
  await live(page).fill('');
  await page.keyboard.press('ArrowDown');
  await expect(name(page)).not.toHaveText('Filtres de recherche');
  await page.keyboard.press('ArrowUp');
  await expect(name(page)).toHaveText('Filtres de recherche');
});

test('F and R go to Ce qu’il fait pour toi and Reviews, while P does nothing', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [] });
  const here = (space: string) => expect(page.locator('nav [aria-current]')).toHaveAccessibleName(new RegExp('^' + space));
  await page.keyboard.press('r');
  await here('Reviews');
  await page.keyboard.press('p');
  await here('Reviews');
  await page.keyboard.press('f');
  await expect(page.getByRole('heading', { level: 1, name: 'Ce qu’il fait pour toi' })).toBeVisible();
});

test('Each recipient keeps its draft, and none of them reaches the other', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  await chief(page).fill('Pour le Chief');
  await opens(page, 'Filtres de recherche');
  await live(page).fill('Pour les filtres');
  await expect(page.locator('textarea:not([inert])').filter({ visible: true })).toHaveCount(1);
  await opens(page, 'Export csv');
  await expect(live(page)).toHaveValue('');
  await opens(page, 'Filtres de recherche');
  await expect(live(page)).toHaveValue('Pour les filtres');
  await live(page).focus();
  await page.keyboard.press('Enter');
  await expect.poll(() => rig.calls.flatMap((call) => call['agent-message'] ?? [])).toMatchObject([{ message: 'Pour les filtres', target: { thread: 't2' } }]);
  expect(rig.calls.some((call) => call.message)).toBe(false);
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(chief(page)).toHaveValue('Pour le Chief');
});

for (const size of ['phone', 'two'] as const)
  test(`A message to an agent goes under its last words, with what became of it, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    const rig = await day(page, { ...morning(), asks: [], prepare: session });
    await opens(page, 'Filtres de recherche');
    await live(page).fill('Ajoute un filtre par date.');
    const held = rig.holdRequest('agent-message');
    await page.keyboard.press('Enter');
    const mine = beside(page).getByRole('article').filter({ hasText: 'Ajoute un filtre par date.' });
    await expect(mine).toContainText('Envoi…');
    const operation = await page.evaluate(() => Object.entries(localStorage).find(([key]) => key.endsWith(':pending'))![1]);
    const message: AgentMessage = {
      ...{ seq: 1, operation, mission: 'parent', thread: 't2', generation: createHash('sha256').update('t2').digest('hex') },
      ...{ message: 'Ajoute un filtre par date.', sent: now, received: null, answered: null, reply: null },
    };
    rig.chat.direct.push(message);
    held.release({ version: 1, message });
    await expect(mine).toContainText('En file');
    message.received = now + 1000;
    await page.clock.runFor(2000);
    await expect(mine).toContainText('Remis à l’agent');
    Object.assign(message, { answered: now + 2000, reply: 'C’est ajouté.' });
    await page.clock.runFor(2000);
    await expect(beside(page).getByText('C’est ajouté.')).toBeVisible();
    await expect(beside(page).getByText('Les filtres sont faits.')).toBeVisible();
    const order = await beside(page).evaluate((el) => {
      const text = (el as HTMLElement).innerText;
      return ['Les filtres sont faits.', 'Ajoute un filtre par date.', 'C’est ajouté.'].map((part) => text.indexOf(part));
    });
    expect(order).toEqual([...order].sort((a, b) => a - b));
  });

test('What Tab reaches shows above the field', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  says(rig, 't2', Array.from({ length: 60 }, (_, i) => `[Étape ${i + 1}](https://example.com/${i + 1}).`).join('\n\n'), now - 30_000);
  await opens(page, 'Filtres de recherche');
  await beside(page).getByRole('link', { name: /^Étape 1 / }).focus();
  const under: string[] = [];
  for (let i = 0; i < 40; i++) {
    await page.keyboard.press('Tab');
    under.push(...(await beside(page).locator('.foot').evaluate((foot) => {
      const link = document.activeElement!;
      return link.getBoundingClientRect().bottom > foot.getBoundingClientRect().top ? [link.textContent!] : [];
    })));
  }
  await expect(beside(page).getByRole('link', { name: /^Étape 41 / })).toBeFocused();
  expect(under).toEqual([]);
});

test('What the owner writes moves no word above it, and shows when it leaves', { tag: '@flow' }, async ({ page }) => {
  const rig = await day(page, { ...morning(), asks: [] });
  says(rig, 't2', Array.from({ length: 60 }, (_, i) => `Étape ${i + 1}, les filtres marchent.`).join('\n\n'), now - 30_000);
  await opens(page, 'Filtres de recherche');
  await live(page).focus();
  await page.keyboard.type('Ajoute un filtre par date.');
  await expect(live(page)).toHaveValue('Ajoute un filtre par date.');
  await expect(beside(page).getByText('Étape 1,')).toBeInViewport({ ratio: 1 });
  const held = rig.holdRequest('agent-message');
  await page.keyboard.press('Enter');
  await expect(beside(page).getByRole('article').filter({ hasText: 'Ajoute un filtre par date.' })).toBeInViewport({ ratio: 1 });
  held.release('internal');
});

for (const size of ['two', 'three'] as const)
  test(`« Tranché pour toi » is a full-window page, and gives the place back, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    await day(page, { ...morning(), asks: [], prepare: (chat) => { chat.state.decided = decided; } });
    await page.locator('#decided').click();
    const page2 = page.getByRole('complementary', { name: 'Tranché pour toi' });
    await expect(page2.getByRole('heading', { level: 2 })).toBeFocused();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(page2).toBeHidden();
    await expect(page.locator('#decided')).toBeFocused();
  });

for (const size of ['phone', 'two', 'three'] as const)
  test(`« Ouvrir son terminal » asks Fleet for it, and says what came of it, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    let jump = true;
    const rig = await day(page, { ...morning(), asks: [], adjust: (board) => Object.assign(board.desktop, { jump }) });
    await opens(page, 'Filtres de recherche');
    const details = beside(page).getByRole('button', { name: 'Détails' });
    if (size === 'phone') {
      await details.click();
      await expect(page.getByRole('dialog', { name: 'État et liens' })).toBeVisible();
      return;
    }
    const open = async () => {
      await details.click();
      await expect(page.getByRole('menuitem')).toHaveText(['Ouvrir son terminal', 'État et liens']);
      await page.getByRole('menuitem', { name: 'Ouvrir son terminal' }).click();
    };
    await open();
    await expect.poll(() => rig.calls.flatMap((call) => call.jump ?? [])).toEqual([{ session: 'session-t2' }]);
    await expect(beside(page).locator('[data-part=line]')).toHaveText('Son terminal est affiché dans herdr.');
    await page.keyboard.press('Escape');
    await opens(page, 'Filtres de recherche');
    await expect(beside(page).locator('[data-part=line]'), 'said once').toBeEmpty();
    rig.chat.state.jump = 'rejected';
    await open();
    await expect(beside(page).locator('[data-part=line]')).toHaveText('Cet agent n’a pas de terminal ouvert.');
    rig.chat.state.jump = 'internal';
    await open();
    await expect(beside(page).locator('[data-part=line]')).toHaveText('Son terminal n’a pas pu être affiché.');
    rig.chat.state.jump = undefined;
    await choose(page, 'macbook-work');
    await expect(source(page)).toHaveAccessibleName(/macbook-work, tout est à jour/);
    await opens(page, 'Filtres de recherche');
    await open();
    await expect(beside(page).locator('[data-part=line]')).toHaveText('Son terminal est affiché dans herdr, sur macbook-work.');
    const facts = page.getByRole('dialog', { name: 'État et liens' });
    jump = false;
    await poll(page);
    await expect(details).toHaveAttribute('aria-haspopup', 'dialog');
    await details.click();
    await expect(facts).toBeVisible();
    await page.keyboard.press('Escape');
    jump = true;
    await poll(page);
    await expect(details).toHaveAttribute('aria-haspopup', 'menu');
    rig.state.offline = true;
    await poll(page);
    await expect(source(page)).toHaveAccessibleName(/hors connexion/);
    await details.click();
    await expect(facts).toBeVisible();
  });

for (const size of ['one', 'two'] as const)
  test(`One Escape closes the menu of a page, the next one its page, ${size}`, { tag: '@flow' }, async ({ page }) => {
    await resize(page, size);
    await day(page, { ...morning(), asks: [], adjust: ({ desktop }) => void Object.assign(desktop, { jump: true }) });
    await opens(page, 'Filtres de recherche');
    const details = beside(page).getByRole('button', { name: 'Détails' });
    await details.click();
    const tool = page.getByRole('menuitem', { name: 'Ouvrir son terminal' });
    await expect(tool).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(tool).toHaveCount(0);
    await expect(details).toBeFocused();
    await expect(name(page)).toHaveText('Filtres de recherche');
    await page.keyboard.press('Escape');
    await expect(beside(page)).toHaveCount(0);
  });

test('What came of « Ouvrir son terminal » shows with what stops the field', { tag: '@flow' }, async ({ page }) => {
  await day(page, { ...morning(), asks: [], adjust: ({ desktop }) => void Object.assign(desktop, { jump: true, agentSend: false }) });
  await opens(page, 'Filtres de recherche');
  const line = beside(page).locator('[data-part=line]');
  await expect(line).toHaveText('Envoi indisponible · Lecture seule.');
  await beside(page).getByRole('button', { name: 'Détails' }).click();
  await page.getByRole('menuitem', { name: 'Ouvrir son terminal' }).click();
  await expect(line).toContainText('Son terminal est affiché dans herdr.');
  await expect(line).toContainText('Envoi indisponible · Lecture seule.');
});

test('A window that changes size keeps what is open, both drafts, the files and the place', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'three');
  await day(page, { ...afternoon(), asks: [], adjust: undefined, prepare: (chat) => seedMessages(chat, 12) });
  await chief(page).fill('Pour le Chief');
  await every(page);
  const list = subjects(page);
  await row(list, 'Theme sombre').scrollIntoViewIfNeeded();
  const at = await spot(list.locator('.scroller'));
  await row(list, 'Theme sombre').click();
  await live(page).fill('Pour le thème');
  for (const size of ['one', 'two', 'phone', 'three'] as const) {
    await resize(page, size);
    await expect(page.getByRole('heading', { name: 'Theme sombre', level: 2 })).toBeVisible();
    await expect(live(page)).toHaveValue('Pour le thème');
    await expect(live(page)).toBeFocused();
  }
  await page.keyboard.press('Escape');
  await page.keyboard.press('Escape');
  await expect(list).toBeVisible();
  expect(await spot(list.locator('.scroller'))).toEqual(at);
  await expect(row(list, 'Theme sombre')).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(chief(page)).toHaveValue('Pour le Chief');
});

test('A mission that a narrower window cuts can still be read whole', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'three');
  const task = { thread: 't3', id: 'task', source: 'task' as const, at: ago(40), text: 'Exporte les contacts avec les colonnes de la liste. '.repeat(4).trim() };
  await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.unshift(task) });
  await opens(page, 'Export csv');
  await fold(page).click();
  const whole = beside(page).getByRole('button', { name: 'Voir la consigne complète' });
  await expect(beside(page).getByText(task.text)).toBeVisible();
  await expect(whole).toHaveCount(0);
  await resize(page, 'phone');
  await whole.click();
  await expect(beside(page).getByRole('button', { name: 'Réduire' })).toBeVisible();
});

test('A link that starts a shortened mission shows its whole ring', { tag: '@flow' }, async ({ page }) => {
  await resize(page, 'two');
  const task = { thread: 't3', id: 'task', source: 'task' as const, at: ago(40), text: '[Le format](https://example.org/csv) est fixé. ' + 'Exporte les contacts avec les colonnes de la liste. '.repeat(12).trim() };
  await day(page, { ...morning(), asks: [], prepare: (chat) => void chat.stream.unshift(task) });
  await opens(page, 'Export csv');
  await fold(page).click();
  await expect(beside(page).getByRole('button', { name: 'Voir la consigne complète' })).toBeVisible();
  await expect(beside(page).getByRole('link', { name: 'Le format' })).toBeVisible();
  expect(await unmarked(page)).toEqual([]);
});

test('The menu holds « Tous les sujets » first', { tag: '@flow' }, async ({ page }) => {
  await day(page, { subjects: [portal, guests, search] });
  await menu(page);
  await expect(page.getByRole('menuitem').first()).toHaveText('Tous les sujets');
});
